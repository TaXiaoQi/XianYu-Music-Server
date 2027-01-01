# Sync V3：记录级增量账号同步（后端已上线，客户端逐步接入）

> 2027-01-01 上线首尔 `47.80.58.50`；旧 `file_sync_* / *_sync_*` 接口保持可用。

## 1. 问题与目标
旧同步以整域 JSON 快照为单位：线上 `user_sync_files` 中单用户插件快照最大 9.3MB、歌单 10MB、收藏 4.5MB；`plugin_sync_upload_one` 也要重写整份插件快照；60s 心跳整包下载；后写覆盖且无版本号，导致 2C2G 首尔机负载高、移动网络超时、多端互相覆盖与删除复活。

Sync V3 改为：**每实体一条记录 + 账号内单调 seq + 每设备 cursor + 幂等 mutation + base_rev 乐观并发 + tombstone**。

## 2. 数据表（`sync_v3::ensure_schema` 启动自动创建）
- `sync_records(user_id, domain, record_id, seq, rev, deleted, payload LONGBLOB, updated_ms, writer_device)`
  PK `(user_id, domain, record_id)`，KEY `(user_id, domain, seq)`；`payload` 为 gzip 前的 JSON 文本（客户端可压缩/服务端可按需 zstd 扩展）。
- `sync_user_seq(user_id PK, seq, updated_ms)`：同账号写入事务内 `SELECT ... FOR UPDATE` 串行分配 seq。
- `sync_mutations(user_id, device_id, mutation_id, result, created_ms)`：幂等重放结果；7 天清理。

域名与键：
| domain | record_id | payload | 说明 |
|---|---|---|---|
| favorites | `fav_<song_hash>`（或 path/标题+歌手 md5 兼容旧数据） | 原收藏项 | 歌曲身份用规范化哈希，不再用设备本地 path |
| playlists | cloudId | 歌单元数据（去掉 songs） | |
| playlist_songs | `ps_<md5(cloudId)>_<song_diff_key>` | `{playlist, pos, song}` | 单曲成员记录，加删互不覆盖 |
| plugins | plugin.id | 单个插件 JSON | 一插件一行，不再整包 9MB |
| subscriptions | `sub_<md5(url)>` | 订阅项 | |
| settings | `<platform>:<section>` | 该分节值 | 分节级冲突合并 |
| history | `hist_<md5(item)>` | 历史条目 | append-only |
| cloud_creds | provider（旧迁移为 `default`） | `{sealed}` | 服务端只见密文 |

## 3. 接口（`USER_BOUND_ACTIONS`，本人 token，每用户 180 次/分钟）
- `sync_v3_manifest {user_id}` → `{domains:{<domain>:{seq,count}}, server_time_ms}`；客户端对比本地 cursors 决定是否跳过拉取。
- `sync_v3_pull {user_id, cursors:{domain:seq}, limit?<=500}` → `{records:[{domain, record_id, seq, rev, deleted, payload}], next_cursors, has_more}`；仅返回 `seq>cursor`，索引 `(user_id,domain,seq)`；空响应约百字节。
- `sync_v3_push {user_id, device_id, mutations:[{mutation_id, domain, id, op:'upsert'|'delete', base_rev, payload}]}`（≤100 条/请求）
  - 同 `(user_id,device_id,mutation_id)` 重复提交返回上次结果（`idempotent_replay:true`）；
  - `base_rev == 当前 rev` 才写入并 `rev+1`、分配新 seq；不等返回 `{status:'conflict', current:{rev,deleted,payload}}`，绝不覆盖；
  - 单条 payload 上限 4MB；`delete` 写 tombstone（不存在且 base_rev=0 为幂等 noop）。
- 旧数据迁移：首次访问 v3 且 `sync_user_seq` 不存在时，把旧 `user_sync_files` 各域一次性拆为 records（事务写入，`writer_device='legacy_migration'`，rev=1，seq 递增），旧快照保留不动。
- 维护：每 6 小时清理 30 天前 tombstone 与 7 天前幂等记录。

## 4. 客户端接入约定
- 本地 SQLite 存 `sync_records_cache` 与 `sync_outbox`；任何用户操作先写本地事务（业务表 + outbox，带 `mutation_id=uuid`、`base_rev`、`payload`），再批量 `sync_v3_push`；成功后删 outbox，冲突则用返回的 `current` 按域规则合并并带新 `base_rev` 重试。
- `sync_v3_manifest`→只拉有差异的域；`sync_v3_pull` 应用到本地后持久化 `next_cursors`；首次/游标 0 走全量分页拉取。
- 触发：保留现有变更防抖（可降到 1~2s）+ 60s 心跳（先 manifest 或空拉）+ 启动/登录立即一轮 + 指数退避。
- 预留扩展：客户端附带 `protocol_version`，后续可加客户端压缩、每域批量大小协商；服务端限流阈值、批量上限独立可调，无需改表结构即可按用户分片/加缓存。

## 5. 负载评估
- 空闲设备每 60s：manifest 或空 pull = 1 条索引查询 + 百字节响应；1000 在线设备约 17 QPS 轻查询。
- 写入：单插件单收藏单歌单曲目记录级 upsert，单行 KB 级；不再重写 4~10MB LONGTEXT；同账号写入仅在 `sync_user_seq` 单行串行。
- 存储：记录行分散，binlog/备份压力下降；tombstone 有界清理。
- 旧客户端仍写 `user_sync_files`，与 v3 records 在过渡期是两套存储，需要客户端升级后切换；后续可给旧接口补双写到 records 或下线旧接口。
