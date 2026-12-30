use crate::recommend::domain::{self, BaseParts};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
mod build;
mod lr;
mod rank;
#[cfg(test)]
mod tests;

pub use build::build_snapshot;
pub(crate) use lr::lcg_next;
pub use lr::{train_logistic, TrainSample};
#[cfg(test)]
pub(crate) use rank::bucket_of;
pub use rank::{expand_algorithm_queries, in_treatment_bucket, rank_treatment};

fn song_key_of(title: &str, artist: &str) -> String {
    domain::song_key_from_normalized(
        &domain::normalize_text(title),
        &domain::normalize_text(artist),
    )
}

pub const MODEL_LR_CF: &str = "daily-lr-cf-v2";
pub const FEATURE_DIM: usize = 11;

const POOL_TOP_N: usize = 200;
const POOL_PREVIEW_N: usize = 40;
const COOC_TOP_NEIGHBORS: usize = 25;
const ARTIST_TOP_NEIGHBORS: usize = 15;
const COOC_USER_SONGS: usize = 100;
const TOP_SONGS_STORE: usize = 150;
const TOP_ARTISTS_STORE: usize = 30;
const LR_ACTIVATE_AUC: f64 = 0.55;
const MIN_TRAIN_POS: usize = 20;
const MIN_TRAIN_NEG: usize = 20;
const MAX_TRAIN_SAMPLES: usize = 20_000;
const EXPLORATION_RATIO: f64 = 0.12;
const MMR_LAMBDA: f64 = 0.82;

#[derive(Clone, Debug, Default)]
pub struct ItemStat {
    pub title: String,
    pub artist: String,
    pub listeners: u32,
    pub plays: u32,
    pub latest_ts: i64,
}

#[derive(Clone, Debug, Default)]
pub struct CooccurrenceModel {
    pub items: HashMap<String, ItemStat>,
    pub artist_display: HashMap<String, String>,
    pub item_neighbors: HashMap<String, Vec<(String, f32)>>,
    pub artist_neighbors: HashMap<String, Vec<(String, f32)>>,
    pub user_top_songs: HashMap<String, Vec<(String, f32)>>,
    pub user_top_artists: HashMap<String, Vec<(String, f32)>>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PoolItem {
    pub song_key: String,
    pub title: String,
    pub artist: String,
    pub score: f32,
    pub recall: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default)]
pub struct UserPrecompute {
    pub pool: Vec<PoolItem>,
    pub cf_song_scores: HashMap<String, f32>,
    pub cf_artist_scores: HashMap<String, f32>,
    pub fatigue: HashMap<String, i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LinearModel {
    pub weights: Vec<f64>,
    pub alpha: f64,
    pub auc: f64,
    pub samples: usize,
    pub trained_at: i64,
}

impl Default for LinearModel {
    fn default() -> Self {
        Self {
            weights: vec![0.0; FEATURE_DIM],
            alpha: 0.0,
            auc: 0.0,
            samples: 0,
            trained_at: 0,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SnapshotStats {
    pub users: usize,
    pub play_rows: usize,
    pub distinct_songs: usize,
    pub pool_items: usize,
    pub train_pos: usize,
    pub train_neg: usize,
    pub auc: f64,
    pub alpha: f64,
    pub build_ms: u64,
}

#[derive(Clone, Debug, Default)]
pub struct EngineSnapshot {
    pub generation: u64,
    pub built_at: i64,
    pub cooc: CooccurrenceModel,
    pub users: HashMap<String, UserPrecompute>,
    pub model: LinearModel,
    pub stats: SnapshotStats,
}

#[derive(Clone, Debug)]
pub struct RawPlayRow {
    pub user: String,
    pub title: String,
    pub artist: String,
    pub played_ts: i64,
}

#[derive(Clone, Debug)]
pub struct RawEventRow {
    pub user: String,
    pub song_key: String,
    pub event_type: String,
    pub created_ts: i64,
}

#[derive(Clone, Debug)]
pub struct RawUserSongRow {
    pub user: String,
    pub title: String,
    pub artist: String,
}

#[derive(Clone, Debug, Default)]
pub struct RawEngineInput {
    pub plays: Vec<RawPlayRow>,
    pub events: Vec<RawEventRow>,
    pub likes: Vec<RawUserSongRow>,
    pub dislikes: Vec<RawUserSongRow>,
    pub now_ts: i64,
}

fn feature_vec(
    bp: &BaseParts,
    cf_item: f64,
    cf_artist: f64,
    fatigue_norm: f64,
) -> [f64; FEATURE_DIM] {
    [
        1.0,
        bp.source_quality.clamp(0.0, 1.0),
        bp.artist_aff.clamp(0.0, 1.0),
        bp.song_aff.clamp(0.0, 1.0),
        bp.popularity.clamp(0.0, 1.0),
        bp.freshness.clamp(0.0, 1.0),
        cf_item.clamp(0.0, 1.0),
        cf_artist.clamp(0.0, 1.0),
        bp.skip_rate.clamp(0.0, 1.0),
        bp.dislike_rate.clamp(0.0, 1.0),
        fatigue_norm.clamp(0.0, 1.0),
    ]
}

fn rule_v2_score(x: &[f64; FEATURE_DIM]) -> f64 {
    (0.26 * x[1]
        + 0.20 * x[2]
        + 0.10 * x[3]
        + 0.13 * x[4]
        + 0.06 * x[5]
        + 0.16 * x[6]
        + 0.08 * x[7]
        - 0.15 * x[8]
        - 0.35 * x[9]
        - 0.16 * x[10])
        .clamp(0.0, 1.0)
}

fn sigmoid(z: f64) -> f64 {
    if z >= 0.0 {
        1.0 / (1.0 + (-z).exp())
    } else {
        let e = z.exp();
        e / (1.0 + e)
    }
}

fn dot(w: &[f64], x: &[f64; FEATURE_DIM]) -> f64 {
    w.iter().zip(x.iter()).map(|(a, b)| a * b).sum()
}

fn fnv_hash_u64(input: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in input {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn tie_hash(song_key: &str, seed: i64) -> u64 {
    fnv_hash_u64(format!("{song_key}|{seed}").as_bytes())
}
