# 模块依赖与分层约定

## 仓库级依赖

```text
XianYu-Music-Core (共享纯逻辑：match_norm / recommend / playlist_link / quality ...)
   ├─ XianYu-Music-Server (Rust 账号/同步/管理 API + admin-web 后台前端)
   ├─ XianYu-Music-Desktop (Tauri 壳 + Vue 桌面端)
   ├─ XianYu-Music-Mobile (Flutter 移动端)
   └─ XianYu-Music-Watch (Flutter 腕上端)

admin-web  ──HTTP──▶  Server 管理 API(/admin/api)
Desktop/Mobile/Watch ──HTTP──▶ Server 账号 API(/api?action=...)
Server/Desktop/Mobile/Watch ──MySQL/本地存储（仅各端自己的存储边界）
```

## Server 目标分层

```text
main.rs（composition root：装配路由、后台任务、连接池）
  ├─ handlers/        HTTP 适配：解析请求/映射响应，禁止直接写 SQL
  ├─ admin/           管理后台 HTTP 适配 + 管理端只读/审计编排
  ├─ recommend/       推荐垂直切片示例（见下）
  ├─ shared/          跨层通用纯工具（JSON 字段、版本比较、随机串等）
  ├─ storage/         通用持久化/存储基础设施（如用户同步快照）
  ├─ feedback_media / image_compress / site_config_store / schema / db
  └─ response.rs / config.rs / sign*.rs / watch_relay.rs（协议与基础设施）
```

依赖规则：

1. `handlers` / `admin` 可以依赖 `shared`、`storage`、各领域 service，但不能互相直接依赖具体实现。
2. 领域层（如 `recommend::domain`）只做纯计算与模型校验，不依赖 `axum`、`sqlx`、`ReqCtx`。
3. 仓储层（如 `recommend::repo`）只做 MySQL 读写，不依赖 HTTP。
4. 服务层（`recommend::service`）负责用例编排、事务边界与缓存，不接触 `ReqCtx`。
5. 后台维护任务直接调用 service，不经过 handler。

## 本次已落地的解耦

### 1. 推荐系统垂直切片分层

```text
handlers/recommend.rs         HTTP 适配（请求 JSON → 命令；结果 → Response）
        │
        ▼
recommend/service.rs          用例编排 + 算法/打分两级缓存 + 维护循环
        ├──▶ recommend/domain.rs   纯规则：规范化、song_key、打分、重排、事件解析
        ├──▶ recommend/engine.rs（+ engine/{build,lr,rank}.rs）  纯算法：CF 共现/预计算池/LR/MMR（无状态、无 sqlx/HTTP）
        └──▶ recommend/repo.rs     MySQL：画像、目录、别名、事件、候选池、日指标
```

- 新增 `server/src/recommend/`，原 `handlers/recommend_rank.rs` 移除，`handlers/recommend.rs` 合并为全部日推 HTTP 入口。
- 消除了 `recommend ↔ recommend_rank` 的循环依赖：缓存失效由 `service::invalidate_user` 统一负责。
- handler 不再直接执行任何 SQL，也不再持有业务缓存。
- `DailyProfile`、打分/重排与事件解析进入 `domain`，可用单元测试覆盖；数据库访问全部收敛到 `repo`。
- 领域层测试覆盖：规范化、排除/去重、目录热度、歌手多样性、确定性排序、输入命令与事件校验、与 Core DSL 的逐项对照。

### 2. 通用能力移出 handler

- `handlers/helpers.rs` → `shared/helpers.rs`：跨 handler 与 admin 复用的 JSON 字段解析、版本比较、随机工具；admin 不再依赖 `handlers::helpers`。
- `handlers/sync_store.rs` → `storage/sync_store.rs`：同步快照存储、压缩与迁移；admin 不再依赖 `handlers::sync_store`。

## 后续可继续解耦的依赖（按优先级）

1. `admin` 仍直接引用部分 `handlers::*`（如 `handlers::system`、`handlers::upload`、`handlers::token`、`handlers::email_auth`、`handlers::plugin_service`）：后续把这些模块里的业务/模板能力下沉到 `domain`/`service`，handler 与 admin 都只调 service。
2. 各 `handlers::*` 中仍有内联 SQL：按领域逐个抽 `repo`（优先同步/设置/反馈/分享）。
3. `AdminLayout.vue` 之外的 admin-web 仍是「API 模块 → 页面直接调用」，后续可按领域加 composable/service 层统一错误与 loading 状态。

### 4. 日推执行链收口（桌面 / 移动端 / 手表端已统一）

- 三端均先调 `get_daily_recommend` 获取策略查询词等 DSL，仅在本机收集候选（插件搜索，桌面/移动端另含网盘与本地库候选），不再在客户端做权重竞争打分、去重选优、`mulberry32` 洗牌换批或本地兜底画像算法。
- 候选统一提交 `score_daily_recommend`（客户端传 `include_pool: false` 以保证每条结果都能映射回本端可播放的插件/网盘/本地载荷），由服务端完成排除、打分、`song_key` 去重、种子稳定排序与同歌手多样性重排。
- 客户端缓存直接保存服务端返回的有序 `items`，展示与缓存读取均保持服务端顺序；手动刷新重新走「策略 → 候选收集 → 服务端打分」链路。
