//! `recommend::engine` 纯函数单元测试。

use super::*;
use std::collections::HashSet;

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
            favorites: vec![],
            catalog: vec![],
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

    #[test]
    fn favorites_and_catalog_drive_artist_release_pool_and_queries() {
        let now = 1_780_000_000_i64;
        let day = 86_400_i64;
        let input = RawEngineInput {
            plays: vec![],
            events: vec![],
            likes: vec![],
            dislikes: vec![RawUserSongRow {
                user: "uf".into(),
                title: "DislikeNew".into(),
                artist: "ArtistFav".into(),
            }],
            favorites: vec![RawUserSongRow {
                user: "uf".into(),
                title: "FavOld".into(),
                artist: "ArtistFav".into(),
            }],
            catalog: vec![
                RawCatalogItem {
                    song_key: song_key_of("FavOld", "ArtistFav"),
                    title: "FavOld".into(),
                    artist: "ArtistFav".into(),
                    release_at: now - 400 * day,
                    first_seen_ts: now - 400 * day,
                    hot_score: 60.0,
                },
                RawCatalogItem {
                    song_key: song_key_of("FreshSingle", "ArtistFav"),
                    title: "FreshSingle".into(),
                    artist: "ArtistFav".into(),
                    release_at: now - 5 * day,
                    first_seen_ts: now - 5 * day,
                    hot_score: 20.0,
                },
                RawCatalogItem {
                    song_key: song_key_of("DislikeNew", "ArtistFav"),
                    title: "DislikeNew".into(),
                    artist: "ArtistFav".into(),
                    release_at: now - 3 * day,
                    first_seen_ts: now - 3 * day,
                    hot_score: 10.0,
                },
            ],
            now_ts: now,
        };
        let snap = build_snapshot(input);
        let u = snap.users.get("uf").expect("收藏用户应在预计算快照中");
        assert!(u
            .pool
            .iter()
            .any(|p| p.title == "FreshSingle" && p.recall == "artist_release"));
        assert!(!u
            .pool
            .iter()
            .any(|p| p.recall == "artist_release" && p.title == "FavOld"));
        assert!(!u
            .pool
            .iter()
            .any(|p| p.recall == "artist_release" && p.title == "DislikeNew"));

        let mut algo = serde_json::json!({
            "daily_seed": 7,
            "strategies": [
                {"id":"artist_explore","type":"artist_search","weight":0.35,"queries":["Other"],"reason":"根据你常听的歌手"}
            ]
        });
        let prof = domain::DailyProfile {
            top_artists: vec![("ArtistFav".into(), 5)],
            ..Default::default()
        };
        expand_algorithm_queries(&mut algo, &snap, "uf", &prof);
        let strats = algo.get("strategies").unwrap().as_array().unwrap();
        let rel = strats
            .iter()
            .find(|s| s.get("id").and_then(|v| v.as_str()) == Some("artist_release"))
            .expect("应下发 artist_release 策略");
        let qs = rel.get("queries").unwrap().as_array().unwrap();
        assert!(
            !qs.is_empty()
                && qs
                    .iter()
                    .all(|q| q.as_str().unwrap_or("").ends_with("新歌"))
        );
        assert_eq!(prof.top_artists[0].0, "ArtistFav");
    }

    #[test]
    fn release_timestamp_parser_and_new_release_bonus_work() {
        let now = 1_780_000_000_i64;
        let day = 86_400_i64;
        let cmd = domain::parse_score_command(&serde_json::json!({
            "candidates": [
                {"song_name":"NewSong","singer":"FavSinger","source":"lx","source_id":"a","strategy_id":"artist_release","release_ts": (now - 3 * day) * 1000},
                {"song_name":"DateSong","singer":"Other","source":"lx","source_id":"b","strategy_id":"artist_release","release_date":"2026-12-01"}
            ]
        })).unwrap();
        assert_eq!(cmd.candidates[0].release_at, now - 3 * day);
        assert!(cmd.candidates[1].release_at > 0);

        let mut profile = domain::DailyProfile::default();
        profile.top_artists = vec![("FavSinger".into(), 50)];
        let algo = serde_json::json!({"daily_seed": 1, "strategies":[{"id":"artist_release","weight":0.22,"reason":"你喜欢的歌手发新歌了"}]});
        let ctx = domain::build_context(&profile, &algo, std::collections::HashMap::new(), now);
        let bp = ctx.base_parts(&cmd.candidates[0]).unwrap();
        assert!(
            bp.new_release_aff > 0.4,
            "新歌亲和度应高: {}",
            bp.new_release_aff
        );
        assert!(
            bp.reason.contains("有新歌"),
            "理由应指向歌手新歌: {}",
            bp.reason
        );

        // 老歌刚有人播放过（first_seen 年龄很小）：release_at 较旧时必须不被当成新歌
        let old_c = domain::parse_score_command(&serde_json::json!({
            "candidates": [{"song_name":"OldHit","singer":"FavSinger","release_ts": now - 2000 * day}]
        })).unwrap().candidates.remove(0);
        let mut cat = std::collections::HashMap::new();
        cat.insert(
            old_c.song_key.clone(),
            domain::CatalogStat {
                age_days: 1,
                ..Default::default()
            },
        );
        let ctx_old = domain::build_context(&profile, &algo, cat, now);
        let bp_old = ctx_old.base_parts(&old_c).unwrap();
        assert_eq!(bp_old.freshness_v2, 0.0);
        assert_eq!(bp_old.new_release_aff, 0.0);
    }
}

    #[test]
    fn guess_like_rotation_exclusion_and_stability() {
        let mk = |i: usize| PoolItem {
            song_key: format!("k{i:02}"),
            title: format!("歌{i}"),
            artist: "A".into(),
            score: 0.9 - i as f32 * 0.02,
            recall: "cf_item".into(),
            reason: "和你口味相近的听众也在听".into(),
        };
        let pool: Vec<PoolItem> = (0..10).map(mk).collect();
        let empty = HashSet::new();
        let b0 = pick_guess_like(&pool, "u1", "2026-12-30", 3, 0, &empty);
        let b0_again = pick_guess_like(&pool, "u1", "2026-12-30", 3, 0, &empty);
        let b1 = pick_guess_like(&pool, "u1", "2026-12-30", 3, 1, &empty);
        assert_eq!(b0.len(), 3);
        assert_eq!(b1.len(), 3);
        assert_eq!(b0.iter().map(|p| &p.song_key).collect::<Vec<_>>(), b0_again.iter().map(|p| &p.song_key).collect::<Vec<_>>(), "同批次结果必须稳定");
        let mut seen: HashSet<&str> = HashSet::new();
        for p in b0.iter().chain(b1.iter()) {
            assert!(seen.insert(p.song_key.as_str()), "相邻批次不应重复: {}", p.song_key);
        }
        let mut ex = HashSet::new();
        ex.insert("k00".to_string());
        let filtered = pick_guess_like(&pool, "u1", "2026-12-30", 10, 0, &ex);
        assert_eq!(filtered.len(), 9);
        assert!(filtered.iter().all(|p| p.song_key != "k00"));
        assert!(filtered.iter().all(|p| !p.reason.is_empty()));
        // 不同用户/日期产生不同顺序（个性化抖动）
        let other = pick_guess_like(&pool, "u2", "2026-12-30", 10, 0, &empty);
        let ordered_u1: Vec<_> = filtered.iter().map(|p| p.song_key.clone()).collect();
        let ordered_u2: Vec<_> = other.iter().map(|p| p.song_key.clone()).collect();
        assert_ne!(ordered_u1, ordered_u2);
    }
