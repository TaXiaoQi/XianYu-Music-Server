# Sync V3：记录级增量账号同步

## 1. 接口（USER_BOUND_ACTIONS）
- `sync_v3_manifest {user_id}` → `{domains:{dom:{seq,count}}, server_time_ms}`
- `sync_v3_pull {user_id, cursors:{dom:seq}, limit?<=500}` → `{records:[{domain, record_id, seq, rev, deleted, payload}], next_cursors, has_more, server_time_ms}`
- `sync_v3_push {user_id, device_id, mutations:[{mutation_id, domain, id, op:"upsert"|"delete", base_rev, payload}]}`（≤100 条）→ `{results:[...]}`
- `sync_v3_delete_missing {user_id, domain, keep_ids:[...]}`（keep_ids ≤20000 个、单个 ≤191）→ `{deleted_count}`（手动覆盖保底，详见下文）

## 2. 表与维护
- `sync_records` PK `(user_id, domain, record_id)`，索引 `(user_id, domain, seq)`；tombstone `deleted=1`。
- `sync_user_seq` 同账号事务行锁串行分配单调 seq。
- `sync_mutations` 幂等表（7 天清理）；tombstone 30 天清理（每 6 小时维护循环）。
- 限流：每用户 180 次/分钟；单条 payload ≤4MB。首次访问自动从旧 `user_sync_files` 迁移一次。
# Sync V3 协议文档

## 关键幂等语义（重要）
- `sync_mutations` 只缓存**已应用成功（applied）**的 `(mutation_id, result)`。
- **`conflict` 绝不写幂等表**：客户端 `rebaseConflict` 用同一 `mutation_id` + 新的 `base_rev` 重试时，必须重新执行比较与写入，否则会被幂等表永久重放旧冲突导致死循环。
- 同理 `invalid` 参数错误也不缓存。

## 冲突与重试契约
1. 客户端本地修改入 outbox，`base_rev = 本地记录当前 rev`（新记录为 0）。
2. 服务端 `base_rev != current.rev` 返回 `{mutation_id, status:'conflict', current:{rev, deleted, payload}}`，不改动业务记录，不递增 `sync_user_seq`（seq 仅用于成功落库记录）。
3. 客户端收到 conflict 后 `base_rev` 更新为 `current.rev`，若冲突域规则决定本地覆盖则下次 `syncOnce` 用原 `mutation_id` 重新推送；若需合并则替换 payload 后重推。
4. 若 `mutation_id` 已 applied 过，`SELECT result FROM sync_mutations ...` 命中直接返回上次结果并带 `idempotent_replay:true`（网络重试安全）。

## 双向桥与手动覆盖保底

### 模块与防循环
- `server/src/sync_v3_bridge.rs`：只直接做 SQL 与 `read_snapshot/write_snapshot`，不调用旧 handler、不回调 `sync_v3::push`，结构上单向无递归。
- 并发：进程内 per-user `tokio::sync::Mutex`（超过 1 万用户清理空闲项）+ 事务内 `INSERT IGNORE` / `SELECT ... FOR UPDATE` 锁 `sync_user_seq` 行，与 V3 push 同账号行锁互斥。

### A. V3 → 旧快照（物化）
`sync_v3::push` 与 `sync_v3_delete_missing` 事务提交后，按 touched domains 调用 `materialize_to_legacy(pool, user_id, domains)`：
- `favorites` → `favorites.json`：非删记录组装 `favorites` + `stats.song_count`；旧 `deleted` 账本与 V3 tombstone（payload 保留原记录，取其 `path`）合并去重；重新激活的 path 从账本移除。
- `playlists` / `playlist_songs` → `playlists.json`：playlists 元数据（去 songs，补 cloudId）+ 歌曲按 `pos` 升序组装；`deleted` 来自 playlists tombstone（cloudId = record_id）并保留旧账本。
- `plugins` / `subscriptions` → `plugins.json`：各自非删列表；`deleted` 来自 plugins tombstone（id = record_id）、`deleted_subscriptions` 来自 subscriptions tombstone payload.url。
- `settings` → `settings_common.json`：只把 V3 非删的 12 个公共 canonical 键（`volume, playMode, keepScreenOn, onlineQuality, libraryMinDurationSeconds, libraryMinFileSizeMb, showLyricsTranslation, lyricFontSize, lyricOffsetMs, streamCacheSizeMB, autoResumeAfterInterruption, showRealQualitySizes`）覆盖进 `settings`，保留其它键；平台专属设置仍走旧通道。
- `history` → `listen_history.json`：非删 payload 按 `updated_ms` 倒序取最多 5000 条。
- `cloud_creds` → `cloud_creds.json`：仅当 `default` 非删且 `sealed` 非空时写；否则不动旧文件。
- `write_snapshot` 自带内容对比 + >64KB gzip，相同内容不产生重写。

### B. 旧接口写入 → V3（导入）
`handlers/sync.rs` 在快照写成功后调用 `sync_v3_bridge::import_*`；失败仅记 `tracing::error!` 与 `SECURITY` 日志，不回滚旧写入、不改变旧客户端响应。
- `file_sync_upload_finish`（full_replace = !merge）、`file_sync_delete_playlist`（显式删除 cloudIds + 级联 tombstone 对应 playlist_songs）
- `favorites_sync_upload`（full_replace = !merge；`deleted` path 账本按现有记录 payload.path 匹配或兜底 md5(path) 转 V3 tombstone）
- `plugin_sync_upload_one`（不替换）、`plugin_sync_upload_batch`（全量替换）、`plugin_sync_delete`（显式删除 id/url）
- `settings_sync_upload`（仅从本次上传 body 的 settings 对象提取 12 公共键，record_id = 键名，payload = 键值本身）
- `history_sync_upload`（每项 `hist:`+md5 去重 id upsert）、`cloud_creds_upload`（`default` `{sealed}`）

导入算法：事务内锁 seq 行，一次拉全该域现有记录到内存 map，逐条比较 canonical payload JSON 与 deleted 状态；不存在 → `rev=1, seq=next_seq()`；存在但状态/内容不同 → `rev+1, seq=next_seq()`；完全相同 → 不动、不 bump seq（幂等）。`full_replace=true` 时对该域未出现在快照中的 active 记录写 tombstone（保留原 payload，供物化生成旧账本）。导入桥首次运行会先触发 `migrate_legacy_if_needed`（现按客户端一致的 `fav_` / `ps:` / `hist:` / `sub_` record_id 规则迁移），避免导入提前创建 seq 行导致其它旧快照域不再迁移。

### C. 手动覆盖保底
- 新增 `sync_v3_delete_missing {user_id, domain, keep_ids:[...]}`（USER_BOUND_ACTIONS，180/min 限流；domain 合法，keep_ids ≤20000 个、单个 ≤191）：事务内锁 seq 行，把该域 `deleted=0` 且 `record_id NOT IN keep_ids` 的记录分批 `CASE` 更新为 `deleted=1, rev=rev+1, seq=next_seq()`，保留原 payload；提交后物化旧快照；返回 `{deleted_count}`。
- 纯 V3 手动覆盖上传：分页拉全量当前 IDs 计算 base_rev → 分批 push upsert → `sync_v3_delete_missing` 清掉云端多余项 → 物化旧快照。
- 手动覆盖下载：cursors 置 0 全量 pull 替换本地。
- 旧 `merge=false` 手动覆盖走 B 的桥（full_replace 产生 tombstone），两端 UI 手动覆盖均可保底且不打架。
