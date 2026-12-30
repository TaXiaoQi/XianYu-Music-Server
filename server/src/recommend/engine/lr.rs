//! 逻辑回归模型与离线 AUC 评估（纯函数，无 I/O）。

use super::*;

#[derive(Clone, Debug)]
pub struct TrainSample {
    pub x: [f64; FEATURE_DIM],
    pub y: f64,
    pub w: f64,
}

pub(crate) fn compute_auc(pairs: &mut [(f64, f64)]) -> f64 {
    // (score, label)
    pairs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let n_pos: f64 = pairs.iter().map(|(_, y)| *y).sum();
    let total: f64 = pairs.len() as f64;
    let n_neg = total - n_pos;
    if n_pos <= 0.0 || n_neg <= 0.0 {
        return 0.5;
    }
    // Mann-Whitney 秩和（并列分数取平均秩）
    let mut rank_sum = 0.0;
    let mut i = 0;
    while i < pairs.len() {
        let mut j = i + 1;
        while j < pairs.len() && (pairs[j].0 - pairs[i].0).abs() < 1e-12 {
            j += 1;
        }
        let avg_rank = ((i + 1 + j) as f64) / 2.0;
        for pair in &pairs[i..j] {
            rank_sum += pair.1 * avg_rank;
        }
        i = j;
    }
    ((rank_sum - n_pos * (n_pos + 1.0) / 2.0) / (n_pos * n_neg)).clamp(0.0, 1.0)
}

pub fn train_logistic(samples: &[TrainSample], epochs: usize) -> (Vec<f64>, f64) {
    let mut w = vec![0.0_f64; FEATURE_DIM];
    if samples.is_empty() {
        return (w, 0.5);
    }
    // 固定种子确定性切分：每 7 条抽 1 条做 holdout
    let mut train_idx = Vec::with_capacity(samples.len());
    let mut hold_idx = Vec::new();
    for i in 0..samples.len() {
        if samples.len() >= 80 && i % 7 == 3 {
            hold_idx.push(i);
        } else {
            train_idx.push(i);
        }
    }
    let pos_mass: f64 = train_idx.iter().map(|&i| samples[i].y * samples[i].w).sum();
    let neg_mass: f64 = train_idx
        .iter()
        .map(|&i| (1.0 - samples[i].y) * samples[i].w)
        .sum();
    if pos_mass <= 0.0 || neg_mass <= 0.0 {
        return (w, 0.5);
    }
    let pos_w = (pos_mass + neg_mass) / (2.0 * pos_mass);
    let neg_w = (pos_mass + neg_mass) / (2.0 * neg_mass);

    let mut lcg: u64 = 0x9e3779b97f4a7c15;
    for ep in 0..epochs {
        let lr = 0.09 / (1.0 + ep as f64 * 0.06);
        let lambda = 0.015;
        let n_train = train_idx.len().max(1) as f64;
        // Fisher-Yates 确定性 shuffle
        for i in (1..train_idx.len()).rev() {
            lcg = lcg.wrapping_mul(6364136223846793005).wrapping_add(1);
            let j = (lcg % ((i + 1) as u64)) as usize;
            train_idx.swap(i, j);
        }
        for &idx in &train_idx {
            let s = &samples[idx];
            let weight = s.w * if s.y > 0.5 { pos_w } else { neg_w };
            let p = sigmoid(dot(&w, &s.x));
            let err = (p - s.y) * weight;
            for k in 0..FEATURE_DIM {
                let reg = if k == 0 { 0.0 } else { lambda * w[k] / n_train };
                w[k] -= lr * (err * s.x[k] + reg);
            }
        }
    }

    let eval_idx = if hold_idx.is_empty() {
        train_idx
    } else {
        hold_idx
    };
    let mut pairs: Vec<(f64, f64)> = eval_idx
        .iter()
        .map(|&i| (sigmoid(dot(&w, &samples[i].x)), samples[i].y))
        .collect();
    let auc = compute_auc(&mut pairs);
    (w, auc)
}

pub(crate) fn lcg_next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *state
}
