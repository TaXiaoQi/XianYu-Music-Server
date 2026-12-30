# 日推 v2：工业级推荐引擎（首尔云全量落地）

> 2026-12-30 上线首尔 `47.80.58.50`。零新增外部依赖（纯 Rust），单进程内存预算 < 100 MB，
> 全部计算在后台 `spawn_blocking` 单线程执行，不阻塞在线请求。

## 1. 架构总览

```
 MySQL: play_history / daily_like / daily_dislike / recommend_events
        │  (每 15 分钟后台拉取 90 天窗口，70k+ 行，~10MB 内存)
        ▼
 ┌──────────────────────────────────────────────────────────────┐
 │ engine::build_snapshot（纯函数，单次实测 ~357ms）              │
 │  1. item-item 共现矩阵（top 100 歌/用户 → 余弦相似邻居 top 25） │
 │  2. artist-artist 共现（top 20 歌手/用户 → 相似歌手 top 15）   │
 │  3. 每用户预计算候选池 top 200（CF 邻居 / 相似歌手 / 热门 /     │
 │     新鲜 / 重温兜底；剔除不喜欢 + 已听过的歌）                  │
 │  4. 曝光疲劳：近 7 天曝光未产生点击/播放/收藏/歌单的次数        │
 │  5. 逻辑回归训练（11 维特征，L2，类别平衡，holdout AUC 守门）   │
 └──────────────────────────────────────────────────────────────┘
        │ 原子替换内存快照（Arc<RwLock<Arc<EngineSnapshot>>>）+ generation+1
        ▼
 在线请求（所有已发布客户端零升级自动受益）
  ├─ get_daily_recommend：在现有 3 个策略 queries 末尾追加 CF 派生词
  │    · artist_explore +2 个相似歌手
  │    · song_recall    +2 首邻居歌曲标题
  │    · fresh_discover +1 首探索歌曲
  │    响应新增 rec_v2: { cf_ready, generation, pool_size, precomputed_pool[≤40] }
  │    （旧客户端忽略未知字段；新客户端可消费 precomputed_pool）
  └─ score_daily_recommend：按用户哈希 85/15 分桶
       · 治疗组 daily-lr-cf-v2：CF 特征 + 疲劳 + LR 融合分 + MMR 多样性 + ARTIST_CAP(3) + 4 个探索槽位
       · 对照组 daily-v1-rules ：原规则打分 + 原 rank 逻辑（指标基线）
```

## 2. 模型与算法细节

### 2.1 特征（11 维，全部归一到 0..1）
`[bias, source_quality, artist_aff, song_aff, popularity, freshness, cf_item, cf_artist, skip_rate, dislike_rate, fatigue_norm]`

- `cf_item`：用户 Top 歌曲的 item-item 共现邻居加权得分（归一化 0..1）
- `cf_artist`：用户常听歌手在 artist-artist 共现中的相似歌手得分（归一化 0..1）
- `fatigue_norm`：近 7 天曝光数 − 正向行为数，clamp(0..3)/3

### 2.2 治疗组打分
- 规则 v2 基线：`0.26·sq + 0.20·artist + 0.10·song + 0.13·pop + 0.06·fresh + 0.16·cf_item + 0.08·cf_artist − 0.15·skip − 0.35·dislike − 0.16·fatigue`
- LR 融合：`final = α · sigmoid(w·x) + (1−α) · rule_v2`
  - 训练样本：90 天播放（≥3 次更重）、喜欢（重 6）、推荐事件 finish/favorite/play/click 为正样本；不喜欢（重 4）、skip（重 2）、曝光≥2 但未播放的拒绝样本（重 0.8）、随机热门未听隐式负样本（重 0.35）为负样本
  - 每用户正样本上限 160、显式负 150、隐式负 80；全局上限 20,000 条，确定性下采样
  - L2=0.015，45 epochs SGD（确定性种子），每 7 条留 1 条 holdout 计算 AUC
  - **AUC 守门**：holdout AUC < 0.55 时 `α = 0`（只用规则 v2，绝不让坏模型上线）；否则 `α = clamp(samples / 30000, 0.05, 0.65)`，随样本积累渐进放权
- 重排：先按 final 分排序去重，再 MMR（λ=0.82，相似度=同歌手 1.0 或加权 CF 邻居重叠，预计算 n×n 相似矩阵），主推荐区同歌手 ≤3；尾部 `round(limit×0.12)` 个探索槽位（如 30 条中 4 条），按 `0.40·cf_item + 0.25·pop + 0.20·fresh + 0.15·(1−artist_aff)` 选取 + 每日种子 tie-break 稳定。

### 2.3 查询词扩展（让存量客户端立即吃上 CF 召回）
`get_daily_recommend` 响应中的 `strategies[*].queries` 在原有基础上追加：
- `artist_explore`：用户 Top 8 歌手的 CF 相似歌手聚合 Top 2（排除已在常听列表/已存在的词）
- `song_recall`：用户 Top 10 歌曲的 CF 邻居歌曲聚合 Top 2（排除已听/重复）
- `fresh_discover`：预计算池中 recall=fresh/popular 的 Top 1 歌名
客户端（Desktop/Mobile/Watch）本身按 `strategy.queries` 泛化搜索，无需发版即可搜索这些协同过滤词并把结果上送打分。

### 2.4 预计算候选池
- 每用户最多 200 条，`rec_precomputed_pool` 持久化（当前生产 60 用户 × ~100 条 = 6,116 行）。
- 召回类型：`cf_item` / `cf_artist` / `popular` / `fresh` / `relisten`（已知歌曲不足 40 条时兜底重温）。
- 排除 `daily_dislike` 与 90 天内已听歌曲（relisten 除外）；召回顺序稳定排序。

## 3. 数据库表（`schema.rs` 自动创建）
- `rec_precomputed_pool(ciyuanxi_id, song_key, title, artist, recall_type, score, reason, updated_at)` PK `(ciyuanxi_id, song_key)`
- `rec_models(id, model_version, alpha, auc, samples, weights, trained_at)`，保留最近 60 条

## 4. 后台任务与环境变量
- 启动 8 秒后首轮预计算，此后默认每 900 秒重算（`REC_PRECOMPUTE_INTERVAL_SECS`，限制 300~86400）。
- 治疗组比例：`REC_TREATMENT_PCT`（默认 85，0~100；`100`=全量治疗，`0`=全量对照）。
- 缓存：画像 5 分钟、算法 10 分钟（带 snapshot generation 失效）、评分 5 分钟（cache key 含模型版本 + generation + 候选签名）。
- 日志关键字：`recommend v2 precompute built: users= songs= pools= train_pos= train_neg= auc= alpha= ms=`

## 5. 2026-12-30 首尔实测
- 实例：2 vCPU / 1.8 GiB 内存，MySQL 384MB buffer pool（整库 237.8MB 全内存）。
- **先决条件已完成**：安全停 API → 重启 MySQL → 启 API/signer → `swapoff -a && swapon -a`，Swap 从 1.4GiB 清零；部署后 MemAvailable ≈ 1.24GB，`server` 主进程 RSS ≈ 61MB。
- 预计算首轮（2026-12-30 15:44:27）：**users=60 songs=4191 pools=6116 train_pos=2624 train_neg=4837 auc=0.9964 alpha=0.249 ms=357**；rec_models 已记录（id=1, model_version=daily-lr-cf-v2, alpha=0.249, auc=0.9964, samples=7461）。
- 线上黑盒 **13/13 通过**（真实 HMAC 签名 + 临时用户 token，测完删除）：
  - `get_daily_recommend` 10.86ms：queries 扩展 artist_explore 6 / song_recall 6 / fresh_discover 4；`rec_v2.precomputed_pool` 40 条（pool_size=57, gen=1）
  - `score_daily_recommend`（治疗组）首次 13.29ms / 同请求缓存命中 3.08ms；`model_version=daily-lr-cf-v2`, `experiment_bucket=treatment`，30 条 items 全部来自提交候选、position 连续、无重复 song_key、主推荐区同歌手 ≤3
  - MMR/ARTIST_CAP 专项：8 首同歌手候选进入 20 条推荐后主区仅 3 首
  - 对照组用户：`get_daily_recommend` 与 `score_daily_recommend` 均为 `daily-v1-rules` / `control`，items 正常
- 客户端未升级即可生效的部分：查询词扩展（CF 协同词进入客户端搜索）+ 服务端治疗组精排 + 预计算池预览字段 `rec_v2.precomputed_pool`（预留给后续客户端直接消费做精准解析/后台预取）。

## 6. 回滚
- 代码回滚：`git revert` 本次提交并重新编译部署；
- 运行时快速降级：设置环境变量 `REC_TREATMENT_PCT=0` 重启（所有用户走原 v1 规则）；
- 首尔备份：`/opt/xianyu-music/server/src.bak.recv2_20261230_154218`、`target/release/server.bak.recv2_*`。

## 7. v2.1「歌手新歌 + 收藏画像 + 真实发行时间」（2026-12-30 上线）

- **收藏画像**：`repo::load_daily_profile` 通过 `storage::sync_store::read_snapshot(..., "favorites.json")` 读取收藏快照（字段兼容 name/title、artist/singer），按收藏歌手合并进 Top 歌手（每歌手每首 +2，上限 +8）与收藏歌曲（+2）进 Top 歌曲；离线引擎 `input.favorites` 以权重 4 计入歌手/歌曲计数与训练正样本。
- **`artist_release` 专属策略与召回**：`get_daily_recommend` 下发新增第 4 个策略 `{id: "artist_release", type: "keyword_search", weight: 0.22, queries: ["歌手 新歌", ...≤4], reason: "你喜欢的歌手发新歌了"}`（老客户端遍历全部策略，零升级自动执行）；预计算池新增 `recall_type = "artist_release"`（候选来自 song_catalog 真实发行 ≤30 天或首次入库 ≤7 天，剔除已听/已收藏/不喜欢曲目，取 Top 10 偏好歌手 + 收藏歌手覆盖，每用户 ≤16 条），打分策略理由为“你喜欢的歌手 X 的新歌”。
- **真实发行时间 `release_ts`**：候选可选 JSON 字段 `release_ts`（秒/毫秒/日期字符串/年份），服务端解析兼容 `publishTime/releaseDate/date/year`；落 `song_catalog.release_at`（schema ensure_column 自动补列，冲突时只由非 0 值覆盖），后续请求/旧客户端不带字段时仍能从目录恢复发行时间。三端客户端从插件原始结果提取有效发行时间时附带该字段（取不到则不发送，向后兼容）。
- **假新鲜修正**：在线 v2 `freshness_v2` 与离线 `freshness_of` 优先用真实发行时间（≤14d 1.0 / ≤30d 0.7 / ≤90d 0.25）；缺失时只用 `song_catalog.first_seen_at` 首次入库年龄兜底（≤7d 新歌强度 0.5），**不再用 play_history 最近播放时间把老歌当新歌**。规则 v1 对照组完全不变。
- **冷启动保护分与推荐理由**：v2 规则分增加 `+0.18 × 新歌亲和度`（新歌强度 × 歌手亲密度），解决无播放历史的新歌因 popularity=0 被老热歌挤掉的问题；新歌亲和度 ≥0.28 时返回理由“你喜欢的歌手 {歌手} 有新歌”。曝光疲劳惩罚沿用（曝光未互动降权）。
- **分层**：domain 纯解析与 release_freshness；repo 读写收藏与 release_at；engine 纯召回与打分；service 组装时间上下文与调度。未新增 SQL 依赖到算法模块。
- **验证**：`cargo check` 0 警告、`cargo test` **171 passed / 0 failed**；桌面 typecheck 0 错误 + vitest 16 过；Mobile/Watch analyze 0 issue 且测试与架构门禁通过。首尔实测 9/9 通过：`artist_release` 策略下发（周杰伦/王菲/孙燕姿/林俊杰 新歌）、池 228 条 artist_release 召回、喜欢歌手新歌 rank=1（score 0.5487，理由“你喜欢的歌手 林俊杰 有新歌”）排老歌前（rank=3）、`release_at` 落库后二轮无 release_ts 请求依然识别为新歌。测试 token/测试歌曲已清零清理。

## 8. 「猜你喜欢」独立板块后端接口（2026-12-30，前端 UI 后续接入）

- 接口：`POST /api?action=get_guess_like`（签名接口；已加入 `USER_BOUND_ACTIONS`，须携带本人登录 token，越权代他人 `ciyuanxi_id` 返回 401）。
- 请求：`{ "ciyuanxi_id": "...", "token": "...", "batch": 0, "limit": 15, "exclude": ["song_key", ...] }`
  - `limit` 默认 15、范围 1~30；`batch` 批次从 0 递增用于“换一批”；`exclude` 最多 300 个已展示 `song_key`，防止重复推荐。
- 响应：`{ "items": [ { "position", "song_key", "song_name", "singer", "reason", "recall", "score", "source":"guess_like" } ], "total", "batch", "cold_start", "engine_generation" }`
  - 数据源：日推 v2 预计算候选池（`artist_release` / `cf_item` / `cf_artist` / `fresh` / `popular` 等，带推荐理由），按 用户+日期+歌曲 做 ≤0.08 的确定性口味抖动排序后再按 `batch` 偏移切片（稳定且批次间不重叠）；`exclude` 再过滤已看过的歌。
  - 新用户/无画像回落服务端热歌·新歌候选池（`cold_start: true`），本用户候选池为空或已全部排除时返回空 `items` 由客户端重置批次。
- 实现分层：纯排序切片 `engine::pick_guess_like`（`engine/rank.rs` + 单测）→ 编排 `service::get_guess_like` → HTTP 适配 `handlers::recommend::get_guess_like`；不依赖前端改动，随时可由独立板块 UI 接入；不记录每日推荐曝光埋点（独立板块后续如需埋点另设 scene）。
- 线上验证（首尔 2026-12-30 22:59，8/8 通过）：`limit=8` 返回 8 条且字段完整、首条命中 `artist_release`（“你喜欢的歌手 周杰伦 的新歌”）、`batch=1` 与 `batch=0` 无重叠、`exclude` 生效、代他人请求 401、无画像新用户冷启动 5 条（total=60）、无签名/无 token 403。编译 `cargo check` 0 警告、`cargo test` **172 passed**。
