//! `recommend::engine` 纯函数单元测试。

use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logistic_regression_learns_linear_signal_and_auc() {
        let mut samples = Vec::new();
        for i in 0..400 {
            let pos = i % 2 == 0;
            let val = if pos { 0.85 } else { 0.15 };
            let mut x = [0.0; FEATURE_DIM];
            x[0] = 1.0;
            x[6] = val;
            samples.push(TrainSample {
                x,
                y: if pos { 1.0 } else { 0.0 },
                w: 1.0,
            });
        }
        let (w, auc) = train_logistic(&samples, 30);
        assert!(auc > 0.95, "expected high AUC, got {auc}");
        assert!(w[6] > 1.0, "weight should point to positive feature");
        let pos_x = [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.9, 0.0, 0.0, 0.0, 0.0];
        let neg_x = [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.1, 0.0, 0.0, 0.0, 0.0];
        assert!(sigmoid(dot(&w, &pos_x)) > sigmoid(dot(&w, &neg_x)));
    }

    #[test]
    fn cooccurrence_and_precomputed_pool_respect_dislike_and_exclusion() {
        let mut plays = Vec::new();
        // 三个用户共听 SongA+SongB，使 A->B 成为强邻居
        for u in ["u1", "u2", "u3"] {
            for t in ["SongA", "SongB", "SongD"] {
                plays.push(RawPlayRow {
                    user: u.into(),
                    title: t.into(),
                    artist: "SingerX".into(),
                    played_ts: 100,
                });
            }
            plays.push(RawPlayRow {
                user: u.into(),
                title: "SongC".into(),
                artist: "SingerY".into(),
                played_ts: 100,
            });
        }
        // u1 最近常听 SongA，排除了 SongB
        for _ in 0..5 {
            plays.push(RawPlayRow {
                user: "u1".into(),
                title: "SongA".into(),
                artist: "SingerX".into(),
                played_ts: 1_700_000_000,
            });
        }
        let now = 1_700_000_000 + 40 * 86_400;
        let input = RawEngineInput {
            plays,
            events: vec![],
            likes: vec![RawUserSongRow {
                user: "u1".into(),
                title: "SongA".into(),
                artist: "SingerX".into(),
            }],
            dislikes: vec![RawUserSongRow {
                user: "u1".into(),
                title: "SongB".into(),
                artist: "SingerX".into(),
            }],
            now_ts: now,
        };
        let snap = build_snapshot(input);
        assert!(snap.built_at > 0);
        let sk_a = song_key_of("SongA", "SingerX");
        let sk_b = song_key_of("SongB", "SingerX");
        let sk_c = song_key_of("SongC", "SingerY");
        assert!(snap
            .cooc
            .item_neighbors
            .get(&sk_a)
            .map(|v| !v.is_empty())
            .unwrap_or(false));
        let u = snap.users.get("u1").unwrap();
        assert!(u.cf_song_scores.len() >= 1);
        assert!(
            !u.pool.iter().any(|p| p.song_key == sk_b),
            "disliked song must be excluded from pool"
        );
        assert!(
            !u.pool
                .iter()
                .any(|p| (p.song_key == sk_a || p.song_key == sk_c) && p.recall != "relisten"),
            "known played song should not be in primary CF recall pool"
        );
    }

    #[test]
    fn bucket_distribution_and_determinism() {
        assert!(bucket_of("user-a", 100));
        assert!(!bucket_of("user-a", 0));
        assert_eq!(bucket_of("user-a", 50), bucket_of("user-a", 50));
        let n = (0..1000)
            .filter(|i| bucket_of(&format!("u{i}"), 85))
            .count();
        assert!(n > 780 && n < 910, "85% bucket approx, got {n}");
    }
}
