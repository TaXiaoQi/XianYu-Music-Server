<div align="center">
  <img src="logo.png" width="120" height="120" alt="XianYu Logo" style="border-radius: 24px; box-shadow: 0 8px 24px rgba(0,0,0,0.15);" />

# 弦予音乐 · 服务端
## (XianYu-Music-Server)

弦予音乐的服务端（Rust API + Vue 3 管理后台）：账号体系、邮箱验证码、多端云同步、壁纸 / 反馈 / 公告、版本管理与后台管理一体的纯 API 服务

 [](https://www.rust-lang.org/)
 [](https://vuejs.org/)
 [](https://www.typescriptlang.org/)

</div>

## ✨ 功能亮点

- 🔌 **纯 API 服务架构**

  - **多通道一体**：客户端 `/api`、后台 `/admin/api`、静态资源 `/uploads`、分享落地页 `/s/:id`、Apple 通用链接（`.well-known/apple-app-site-association`）统一分发，管理后台前端由服务端直接托管，单进程部署。
  - **统一响应格式**：所有接口返回 `{code, msg, data}`，客户端与后台一致，排障成本低。
- 🔐 **安全管线**

  - **签名 + 加密双保险**：客户端接口全量 HMAC-SHA256 签名（兼容旧版 MD5）+ 时间戳容差防重放，支持 AES 请求体加密。
  - **分级限流**：账号 + IP 双维度，按 action 独立阈值，预警 → 冷却 → 临时封禁逐级升级，登录失败单独冷却。
  - **后台 JWT 鉴权**：24 小时时效 + 20 分钟无操作自动登出，管理员活动留痕。
- 🔄 **云同步引擎**

  - **歌单云端同步**：多端歌单 upsert 合并、删除传播（`deletedSongPaths` / `delete_cloud_ids`），旧格式同步文件懒迁移，冲突不丢数据。
  - **设置云端化**：默认音质、流缓存、启动即播、蓝牙歌词、下载开关等用户设置随账号漫游。
  - **用户资料云管理**：头像/昵称/弦予号资料变更走审核流，改号全局唯一校验。
  - **腕上联动中继**：手表经云端 WebSocket 通道中继 XYW1 帧（蓝牙直连不可达兜底），设备在线状态实时维护，蓝牙 / 云端鉴权会话独立拆分。
- 🎵 **分享与热搜体系**

  - **歌曲分享链接**：生成唯一分享 ID 与 URL / Deep Link，`/s/:id` 服务端渲染落地页，iOS 走 Universal Link 直达 App。
  - **行为数据回流**：分享浏览计数、分享动作上报、搜索行为入库，热搜按歌名聚合实时出 Top 榜。
  - **音源调用统计**：按插件来源记录调用日志，仪表盘环形图直观展示今日占比。
  - **插件规范下发**：音质不支持 / 平台熔断 / 鉴权失效等插件错误识别正则由服务端集中下发（rulesVersion 内容哈希增量更新），三端插件行为一致。
- 🛡️ **内容安全审核**

  - **外部机审可插拔**：昵称 / 头像 / 壁纸三个场景独立开关，自定义审核服务商 endpoint + api_key，超时自动回退人工审核。
  - **壁纸 UGC 全流程**：用户上传 → 压缩缩略图 → 机审/人工审核状态机 → 上架下发，后台一键过审或驳回。
- 🗄️ **数据库韧性**

  - **无库降级**：MySQL 不可用时自动切本地缓存模式，后台照常可用，后续一键「迁移本地缓存」导入数据库（明文密码自动转 bcrypt）。
  - **平滑演进**：`ensure_column` 启动时自动补列，旧库升级不报错。
  - **后台备份恢复**：管理后台直接发起数据库备份与恢复，无需登录服务器。
- ✉️ **邮箱机与人机验证**

  - **内置邮箱机**：主备双邮件 API 通道，注册 / 找回密码验证码开箱即用，后台可视化配置。
  - **可插拔人机验证**：Turnstile / hCaptcha 后台一键开关。
- 🖥️ **全功能管理后台**

  - **数据仪表盘**：今日新增用户、分享、分享浏览、热搜统计卡片 + 音源调用占比环形图 + 快捷操作。
  - **用户与弦予号管理**：用户资料、设备管理，弦予号改号带唯一性校验，内置靓号池（`pretty_ids`）分配管理。
  - **版本发布控制**：APK 上传 / 下载链接双渠道，六态状态机（正常 / 可更新 / 强制更新 / 禁用 / 闪退标记 / 进群更新），商店链接误填「下载渠道」自动拦截。
  - **内容配置直管**：公告、关于页、站点 Logo、用户协议、兜底配置在线编辑，客户端即时生效。
  - **数据库运维台**：备份 / 恢复 / 缓存迁移 / 接口测试，日志四类分页（报错 / 登录 / 操作 / 数据）。
- 🤝 **反馈工单协作**

  - **完整工单状态机**：待处理 → 处理中 → 已解决 / 已拒绝全流转，仪表盘实时统计四态数量；用户侧反馈自带设备、平台、App 版本、分类与截图，每日限额防刷。
  - **认领与转交**：管理员认领工单自动置为处理中并记录认领时间，转交时自动通知原负责人；非认领人无法拒绝工单，杜绝误操作。
  - **多人协作**：支持添加协作者共同处理、完成人逐一留档，后台管理员之间可互发工单通知。
  - **处理留档**：解决时附处理说明与最多 6 张凭证截图（自动压缩入库），认领人、回复人、时间线全程可溯，误删可从回收站恢复。
- 📱 **移动端管理后台**

  - **整套移动 UI**：20+ 页面的独立移动端后台（仪表盘 / 用户 / 版本 / 反馈 / 审核 / 日志 / 数据库全都有），手机上处理工单、过审壁纸、发公告不打折。
  - **自动识别分流**：按 UA / 屏宽自动在桌面与移动路由间互跳，同一套 JWT 会话两端通用。
- 🔔 **多通道通知**

  - **Webhook 推送**：关键事件可推送至自定义 Webhook / 通信工具，服务器动态手机直达。
  - **模块级邮件通知**：各业务模块事件可外发邮件给指定管理员，通知策略后台可配。
- 📦 **多方式构建部署**

  - **交叉编译出包**：Windows / WSL / Linux / 宝塔 / Termux / Android 多平台脚本一键构建，附 systemd / Nginx 配置模板。

---

## 📸 界面截图

**桌面端（管理后台）**

| ![首页](应用截图-服务端/桌面端-首页.png)<br/>首页 | ![用户](应用截图-服务端/桌面端-用户.png)<br/>用户 | ![设备管理](应用截图-服务端/桌面端-设备管理.png)<br/>设备管理 |
|:---:|:---:|:---:|
| ![公告管理](应用截图-服务端/桌面端-公告管理.png)<br/>公告管理 | ![壁纸管理](应用截图-服务端/桌面端-壁纸管理.png)<br/>壁纸管理 | ![版本管理](应用截图-服务端/桌面端-版本管理.png)<br/>版本管理 |
| ![头像昵称审核](应用截图-服务端/桌面端-头像昵称审核.png)<br/>头像昵称审核 | ![用户协议管理](应用截图-服务端/桌面端-用户协议管理.png)<br/>用户协议管理 | ![反馈页](应用截图-服务端/桌面端-反馈页.png)<br/>反馈页 |
| ![后台账号管理](应用截图-服务端/桌面端-后台账号管理.png)<br/>后台账号管理 | ![服务器通知管理](应用截图-服务端/桌面端-服务器通知管理.png)<br/>服务器通知管理 | ![邮箱机管理](应用截图-服务端/桌面端-邮箱机管理.png)<br/>邮箱机管理 |
| ![外接审核](应用截图-服务端/桌面端-外接审核.png)<br/>外接审核 | ![配置管理](应用截图-服务端/桌面端-配置管理.png)<br/>配置管理 | ![数据日志](应用截图-服务端/桌面端-数据日志.png)<br/>数据日志 |
| ![关于页管理](应用截图-服务端/桌面端-关于页管理.png)<br/>关于页管理 | | |

**移动端（管理后台）**

| ![首页](应用截图-服务端/移动-首页.png)<br/>首页 | ![用户](应用截图-服务端/移动-用户.png)<br/>用户 | ![设备](应用截图-服务端/移动-设备.png)<br/>设备 |
|:---:|:---:|:---:|
| ![反馈](应用截图-服务端/移动-反馈.png)<br/>反馈 | ![版本](应用截图-服务端/移动-版本.png)<br/>版本 | ![公告](应用截图-服务端/移动-公告.png)<br/>公告 |
| ![壁纸](应用截图-服务端/移动-壁纸.png)<br/>壁纸 | ![头像昵称](应用截图-服务端/移动-头像昵称.png)<br/>头像昵称 | ![用户协议](应用截图-服务端/移动-用户协议.png)<br/>用户协议 |
| ![外部通知](应用截图-服务端/移动-外部通知.png)<br/>外部通知 | ![邮箱机](应用截图-服务端/移动-邮箱机.png)<br/>邮箱机 | ![外接审核](应用截图-服务端/移动-外接审核.png)<br/>外接审核 |
| ![更多](应用截图-服务端/移动-更多.png)<br/>更多 | | |

---

## 最简部署入口

只想快速上线时，优先看 [最简部署](QUICK_DEPLOY.md)：运行 `build-linux.cmd`，上传 `deploy-linux/`，在服务器执行 `./start-server-linux.sh`，即可通过 `http://服务器IP:8081/login` 访问后台。

## 项目组成

| 目录 | 说明 |
|---|---|
| `server/` | Rust 后端服务，基于 Axum、SQLx、MySQL |
| `admin-web/` | Vue 3 + TypeScript 管理后台 |
| `docs/` | 独立功能配置文档 |
| `nginx.conf` | 生产环境 Nginx 示例配置 |

## 技术栈

| 层级 | 技术 |
|---|---|
| 后端 | Rust、Axum、SQLx |
| 管理后台 | Vue 3、TypeScript、Vite、Pinia |
| 数据库 | MySQL 8.0+，`utf8mb4` 编码 |
| 部署 | Nginx 反向代理 + systemd 或 supervisor 守护进程 |

## 架构设计

服务端采用 **Rust + Axum 纯 API 服务** 架构，管理后台前端由服务端直接托管静态文件。整体分为客户端接口（`/api`）、后台接口（`/admin/api`）、静态资源（`/uploads`）三条通道，并附带分享落地页、主题编辑器、腕上联动中继与发布配置静态接口。

![弦予音乐服务端架构](docs/architecture.svg)

### 整体分层

```mermaid
flowchart TB
    subgraph CLIENTS[客户端与管理后台]
        clients["桌面端 / 移动端 / 腕上端<br/>HMAC-SHA256 签名 + 可选 AES 加密"]
        adminUi["admin-web（Vue 3 + Vite + Pinia）<br/>Bearer JWT 后台页面"]
    end

    subgraph ENTRY[Axum 组合根 · server/src/main.rs]
        router["路由与中间件<br/>/api · /admin/api · /uploads · /s/:id · /theme-editor · /watch-relay<br/>CORS 白名单 · Compression · 静态托管 / SPA fallback"]
    end

    subgraph ADAPTER[接入与协议层]
        api["handle_api<br/>读取请求体 → 签名校验 → AES 解密 → 限流 → action 分发"]
        adminApi["handle_admin_api<br/>Bearer JWT 鉴权 → action 分发"]
        extra["serve_site_config · share_landing · watch_relay · theme_editor<br/>netdisk 直链 · 封面与静态资源"]
    end

    subgraph BIZ[业务与用例层]
        handlers["handlers/<br/>auth · email_auth · settings · social · sync · reporting<br/>upload · wallpaper · playlist · trial · watch · thunder_login ..."]
        admin["admin/<br/>users · feedback · audit · wallpaper · dashboard · logs<br/>version · config_file · theme · source ..."]
        rec["recommend/ 垂直切片<br/>service.rs：用例编排 + 缓存<br/>domain.rs：纯规则/打分<br/>repo.rs：MySQL 读写"]
    end

    subgraph INFRA[共享与基础设施]
        shared["shared/<br/>JSON 字段解析 · 版本比较 · 随机串等纯工具"]
        storage["storage/<br/>同步快照存储 sync_store"]
        base["response · config · sign/signer · rate_limit<br/>db · schema · debug（无库本地缓存降级）<br/>audit_policy · site_config_store · feedback_media · platform_catalog"]
    end

    subgraph DATA[数据与外部依赖]
        mysql[("MySQL 8.0+")]
        local[("data/debug/state.json")]
        mail["SMTP / 邮件 API · Turnstile / hCaptcha"]
    end

    clients -->|/api| router
    adminUi -->|/admin/api| router
    router --> api
    router --> adminApi
    router --> extra
    api --> handlers
    adminApi --> admin
    handlers --> rec
    handlers --> shared
    handlers --> storage
    handlers --> base
    admin --> shared
    admin --> storage
    admin --> base
    extra --> base
    rec --> base
    base --> mysql
    base -. 数据库不可用降级 .-> local
    handlers -. 验证码/邮件发送 .-> mail
```

服务端是纯 API 服务，非 `/api`、`/admin/api`、`/uploads` 的路由统一返回 JSON 404（`{code:404,msg:"接口不存在",data:null}`）。

### 客户端请求处理链（/api）

`handle_api` 是客户端接口的统一入口，按 `?action=` 参数分发到具体 handler：

1. **读取请求体**（上限 128MB）
2. **签名验证**：除免签白名单操作（install/check/验证码/邮箱注册登录等）外，全部校验 `HMAC-SHA256`（兼容旧版 MD5）+ 时间戳容差
3. **AES 解密**：请求带 `x-encrypted-iv` 头时，用 `api_secret` 派生密钥解密请求体
4. **限流检查**：账号 + IP 维度限流
5. **分发**：`handlers::dispatch` 按 action 路由到对应业务模块

### 后台请求处理链（/admin/api）

- `admin_login` 免鉴权，其余接口全部要求 **Bearer JWT**（24 小时时效，20 分钟无操作自动登出）
- 后台请求体不加密，直接按 JSON 解析
- 分发到 `admin::dispatch`，覆盖用户、反馈、审核、壁纸、日志、数据库、配置等模块

### 模块组织

```text
server/src/
├── main.rs          # 组合根：入口 + 双入口路由 + 鉴权/解密/限流管线 + SPA 静态托管
├── handlers/        # 客户端业务：auth/email_auth/settings/social/reporting/sync/upload/wallpaper/playlist/system/trial/watch/netdisk/thunder_login 等
├── admin/           # 后台业务：users/feedback/audit/wallpaper/dashboard/logs/db/config_file/version/theme/source/site_config 等
├── recommend/       # 推荐垂直切片：service（用例/缓存）+ domain（纯规则）+ repo（MySQL 读写）
├── shared/          # 跨 handler/admin 复用的纯工具（JSON 字段解析、版本比较、随机串等）
├── storage/         # 通用持久化基础设施（同步快照 sync_store）
├── sign.rs          # 签名验证 + AES 加解密
├── signer.rs        # 服务端签名器
├── config.rs        # config.json + 环境变量双通道配置
├── db.rs            # MySQL 连接池（10 连接）
├── schema.rs        # 建表 + ensure_column 平滑补列（兼容旧库）
├── rate_limit.rs    # API 限流
├── response.rs      # 统一响应 {code,msg,data} + 加密响应
├── debug.rs         # 无数据库时的本地缓存降级模式
├── audit_policy.rs  # 审核策略
├── site_config_store.rs / platform_catalog.rs / feedback_media.rs / image_compress.rs
└── watch_relay.rs   # 腕上联动中继
```

### 分层依赖约束

- **组合根**：`main.rs` 负责路由挂载、AppState、连接池/建表、静态托管与中间件装配；业务分支不写在入口函数里。
- **接入层**：`handlers/` 与 `admin/` 负责 HTTP 参数解析、鉴权上下文与统一响应适配，业务规则与 SQL 不散落在路由层；`recommend/` 为垂直切片模板——`handlers/recommend.rs`（HTTP 适配）→ `recommend/service.rs`（用例编排/缓存）→ `recommend/domain.rs`（纯规则，不依赖 axum/sqlx/ReqCtx）+ `recommend/repo.rs`（仅 MySQL 读写）。
- **公共基础设施**：`shared/`、`storage/`、`response.rs`、`config.rs`、`sign*.rs`、`rate_limit.rs`、`db.rs`、`schema.rs` 等可被接入层与后台复用；不再让模块互相引用私有工具函数。
- **前后台边界**：`handlers` / `admin` 共享 `shared`、`storage` 与领域 service；当前仍有部分 `admin` 模块直接复用 `handlers::*` 的模板/服务函数，后续按 [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) 下沉到领域 service，新代码禁止新增互相直接依赖实现。
- **降级路径**：MySQL 不可用时由 `debug.rs` 切换到本地 `data/debug/state.json` 缓存模式，后台与客户端接口仍可启动。

### 关键设计决策

| 设计 | 说明 |
|---|---|
| 统一响应格式 | 所有接口返回 `{code, msg, data}`，客户端与后台一致 |
| 安全双保险 | 客户端接口签名 + 可选 AES 加密（防篡改/防重放），后台 JWT 鉴权 |
| 数据库降级 | `db_ready` 标志，MySQL 不可用时自动切到本地缓存模式（`data/debug/state.json`），后台仍可用 |
| Schema 平滑演进 | `ensure_column` 启动时自动 `ALTER TABLE` 补列，旧库升级不报错 |
| 后台会话管理 | JWT 24 小时时效 + 20 分钟无操作自动登出 |
| 限流与冷却 | 登录失败触发账号 + IP 冷却，反馈提交每日限额等 |

## 运行要求

- Rust stable
- Node.js 18+
- MySQL 8.0+
- Nginx
- 可访问的 SMTP 服务或邮件 API，用于注册、找回密码等验证码邮件
- 如启用第三方人机验证，需要提前准备 Turnstile 或 hCaptcha 的 `Site Key` 和 `Secret Key`

## 配置需求

服务端启动时读取 `server/config.json`，也支持部分环境变量覆盖。生产环境至少需要配置数据库、接口密钥、后台账号、JWT 密钥和监听地址。

```json
{
  "db_host": "127.0.0.1",
  "db_port": 3306,
  "db_name": "chexian",
  "db_user": "chexian",
  "db_pass": "your_password",
  "db_charset": "utf8mb4",
  "api_secret": "至少32位强随机hex，用 openssl rand -hex 32 生成",
  "api_timestamp_tolerance": 300,
  "admin_username": "admin",
  "admin_password": "强随机密码（禁止 adminadmin，否则服务端拒绝启动）",
  "listen_addr": "0.0.0.0:8081",
  "jwt_secret": "与api_secret不同的至少32位随机hex，用 openssl rand -hex 32 生成",
  "static_dir": "../admin-web/dist",
  "email_api_primary": "",
  "email_api_backup": "",
  "email_sender": "no-reply@example.com",
  "email_password": "",
  "captcha_secret": "",
  "turnstile_secret": "",
  "hcaptcha_secret": "",
  "local_debug_no_db": false
}
```

| 字段 | 说明 |
|---|---|
| `db_*` | MySQL 连接信息 |
| `api_secret` | 客户端 API 签名密钥，客户端与服务端必须一致 |
| `api_timestamp_tolerance` | 签名时间戳容忍秒数 |
| `admin_username` / `admin_password` | 初始后台管理员账号 |
| `listen_addr` | 服务端监听地址 |
| `jwt_secret` | 用户与邮箱模块 JWT 签名密钥 |
| `static_dir` | 后台前端静态文件目录，相对路径从 `server/` 目录算起 |
| `email_*` | 邮件发送的环境兜底配置，推荐在后台页面配置 |
| `captcha_secret` | 通用人机验证 Secret 环境兜底 |
| `turnstile_secret` | Turnstile 专用 Secret 环境兜底 |
| `hcaptcha_secret` | hCaptcha 专用 Secret 环境兜底 |
| `local_debug_no_db` | 无数据库本地调试模式，生产环境保持 `false` |

首次启动时，服务端会自动创建所需数据库表，并插入部分默认配置项。

## 功能配置文档

详细功能配置都放在 `docs/` 下，主文档只保留入口链接。

| 配置项 | 文档 |
|---|---|
| 邮箱机、SMTP、外部邮件 API | [内置邮箱机使用说明](docs/BUILTIN_MAILER.md) |
| Turnstile / hCaptcha 人机验证 | [人机验证配置说明](docs/HUMAN_CAPTCHA.md) |
| APP API action 清单 | [服务端 API 文档](server/API.md) |

## 版本管理与商店分发（防误填说明）

桌面端版本配置里有**两个并列且相互独立**的渠道字段，语义不同，不可混用：

| 字段 | 应填内容 | 消费方 |
|---|---|---|
| **下载渠道**（上传安装包 / 填写下载链接） | 官网版安装包（NSIS / MSI）的直链 | ① 官网下载按钮 ② 官网版客户端的应用内更新 |
| **商店分发**（可选） | 微软商店商品页 `https://apps.microsoft.com/detail/...` | 仅官网下载页展示「从微软商店获取」次级入口 |

**严禁把商店页链接填进「下载渠道」**：应用内更新会把该 URL 当安装包地址下载，客户端拿到的是 HTML 页面而非可执行安装包，更新直接损坏。后台保存时若检测到商店域名会拦截提示。

与 Microsoft Store 商店版（MSIX）的关系：商店版客户端编译期禁用自更新（桌面端 `store-build` 特性），版本完全由商店审核推送，**不走这套版本管理**；本系统管理的始终是官网版的更新链路。两渠道天然独立，不会指向同一个链接。


---

## 🛠️ 生产构建

项目现在提供多种构建方式。你的服务器是 Linux 时，优先看“Windows 构建 Linux 包”或“WSL 构建 Linux 包”。

### 方式一：Windows 构建 Linux 包

适合在 Windows 开发机上直接生成 Linux 服务器可用的部署包。运行：

```bat
build-linux.cmd
```

也可以运行中文入口：

```bat
交叉编译Linux.bat
```

`交叉编译Linux.bat` 只是调用 `build-linux.cmd`，推荐优先运行 `build-linux.cmd`，因为英文文件名更不容易受编码影响。

第一次运行前需要准备：

| 工具 | 用途 | 安装方式 |
|---|---|---|
| Node.js | 构建后台前端 | 安装 Node.js 18+ |
| Rust | 编译服务端 | 安装 Rust |
| Zig | Windows 交叉编译 Linux 的链接器 | `winget install zig.zig` |
| cargo-zigbuild | Rust 交叉编译工具 | 脚本会自动安装，也可手动执行 `cargo install cargo-zigbuild` |
| Linux target | Rust Linux 编译目标 | 脚本会自动执行 `rustup target add x86_64-unknown-linux-musl` |

如果脚本提示：

```text
[ERROR] Zig was not found.
```

先在 PowerShell 执行：

```powershell
winget install zig.zig
```

安装完成后重新打开命令窗口，再运行：

```bat
build-linux.cmd
```

构建完成后会生成：

```text
deploy-linux/
├── server/
│   ├── server
│   ├── config.json
│   └── uploads/
├── admin-web/dist/
├── start-server-linux.sh
└── xianyu-music-server.service
```

把整个 `deploy-linux/` 上传到 Linux 服务器即可。

上传后在 Linux 服务器执行：

```bash
chmod +x server/server
chmod +x start-server-linux.sh
./start-server-linux.sh
```

如果要用 systemd 后台运行，修改并复制 `xianyu-music-server.service` 到 `/etc/systemd/system/`。

### 方式二：WSL 构建 Linux 包

这是最稳的 Windows 构建方式，因为 WSL 本身就是 Linux 环境，生成的二进制天然适配 Linux 服务器。

先在 Windows PowerShell 管理员窗口安装 WSL：

```powershell
wsl --install -d Ubuntu
```

重启后打开 Ubuntu，安装环境：

```bash
sudo apt update
sudo apt install -y curl build-essential pkg-config

# 安装 Rust
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"

# 安装 Node.js 18 (Ubuntu/Debian)
curl -fsSL https://deb.nodesource.com/setup_18.x | sudo -E bash -
sudo apt-get install -y nodejs
```

进入项目目录。Windows 的 D 盘在 WSL 里是 `/mnt/d/`：

```bash
cd "/mnt/d/Program Files/MC/开发端/开发组/弦予音乐/XianYu-Music-Server"
```

运行 Linux 构建脚本：

```bash
chmod +x 构建部署包.sh
./构建部署包.sh
```

构建完成后会生成 `deploy/`，把整个 `deploy/` 上传到 Linux 服务器。

### 方式三：Linux 服务器直接构建

适合服务器性能足够、能安装编译环境的情况。把源码上传到 Linux 服务器后安装环境：

```bash
sudo apt update
sudo apt install -y curl build-essential pkg-config
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
curl -fsSL https://deb.nodesource.com/setup_18.x | sudo -E bash -
sudo apt-get install -y nodejs
```

然后运行：

```bash
chmod +x 构建部署包.sh
./构建部署包.sh
```

输出目录是 `deploy/`。

### 方式四：手动构建

如果不使用脚本，也可以手动构建。

构建后台前端：

```bash
cd admin-web
npm install
npm run build
```

构建当前系统对应的服务端：

```bash
cd server
cargo build --release
```

构建产物路径：

| 平台 | 路径 |
|---|---|
| Linux | `server/target/release/server` |
| Windows | `server/target/release/server.exe` |

注意：在 Windows 直接执行 `cargo build --release` 得到的是 `server.exe`，只能给 Windows 服务器用，不能上传到 Linux 服务器运行。Linux 服务器要用上面的 `build-linux.cmd`、WSL 或 Linux 直接构建。

### 方式五：Windows 服务器构建

在 Windows 上运行 `构建部署包.bat`，自动构建前端和 Windows 服务端，打包到 `deploy/` 目录。

## 生产部署

以下步骤以 Linux + Nginx + systemd 为例，域名示例为 `xymusic.example.com`，服务端监听 `127.0.0.1:8081` 或 `0.0.0.0:8081`。

### 准备目录

在服务器创建站点目录：

```bash
mkdir -p /www/wwwroot/xymusic.example.com/admin-web/dist
mkdir -p /www/wwwroot/xymusic.example.com/server
mkdir -p /www/wwwroot/xymusic.example.com/beifen
```

最终目录建议如下：

```text
/www/wwwroot/xymusic.example.com/
├── admin-web/dist/
├── server/
│   ├── server
│   └── config.json
├── beifen/
└── nginx.conf
```

### 上传文件

如果用「方式一」在服务器上构建，跳过上传步骤，直接从 `deploy/` 目录复制文件。

上传后台构建产物：

```text
本地 admin-web/dist/* -> 服务器 /www/wwwroot/xymusic.example.com/admin-web/dist/
```

上传服务端二进制：

```text
本地 server/target/release/server -> 服务器 /www/wwwroot/xymusic.example.com/server/server
```

给服务端二进制添加执行权限：

```bash
chmod +x /www/wwwroot/xymusic.example.com/server/server
```

### 写入服务端配置

在服务器创建：

```text
/www/wwwroot/xymusic.example.com/server/config.json
```

示例：

```json
{
  "db_host": "127.0.0.1",
  "db_port": 3306,
  "db_name": "chexian",
  "db_user": "chexian",
  "db_pass": "your_password",
  "db_charset": "utf8mb4",
  "api_secret": "replace_with_random_api_secret",
  "api_timestamp_tolerance": 300,
  "admin_username": "admin",
  "admin_password": "replace_with_admin_password",
  "listen_addr": "127.0.0.1:8081",
  "jwt_secret": "replace_with_random_jwt_secret",
  "static_dir": "../admin-web/dist",
  "email_api_primary": "",
  "email_api_backup": "",
  "email_sender": "no-reply@example.com",
  "email_password": "",
  "captcha_secret": "",
  "turnstile_secret": "",
  "hcaptcha_secret": "",
  "local_debug_no_db": false
}
```

生产环境必须修改：

- `db_pass`
- `api_secret`
- `admin_password`
- `jwt_secret`

`listen_addr` 推荐使用 `127.0.0.1:8081`，由 Nginx 代理到公网。首次启动时服务端会自动建表并写入默认配置。

### 无数据库启动

服务端支持在没有数据库的情况下启动，自动进入本地缓存模式。所有数据暂存在 `server/data/debug/state.json`，后续可在后台「配置文件管理」页面配置数据库连接，然后点击「迁移本地缓存」将数据导入数据库。

### 测试启动

在正式配置 systemd 之前，先手动测试启动：

```bash
cd /www/wwwroot/xymusic.example.com/server
./server
```

看到服务端正常监听后，按 `Ctrl+C` 停止，继续配置 Nginx 和 systemd。

### 配置 Nginx

Nginx 站点配置示例：

```nginx
server {
    listen 80;
    server_name xymusic.example.com;

    root /www/wwwroot/xymusic.example.com/admin-web/dist;
    index index.html;

    location / {
        try_files $uri $uri/ /index.html;
    }

    location /api {
        proxy_pass http://127.0.0.1:8081;
        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
    }

    location /admin/api {
        proxy_pass http://127.0.0.1:8081;
        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
    }

    location /uploads {
        proxy_pass http://127.0.0.1:8081;
        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
    }
}
```

检查并重载 Nginx：

```bash
nginx -t
systemctl reload nginx
```

如果使用 HTTPS，先完成证书配置，再将 `listen 80` 调整为对应的 HTTPS 配置。

### 配置 systemd

项目根目录已提供 `xianyu-music-server.service` 模板文件，复制到服务器后修改路径即可：

```bash
# 复制模板（Windows 构建 Linux 包时在 deploy-linux/ 目录中，Linux 构建时在 deploy/ 目录中）
sudo cp xianyu-music-server.service /etc/systemd/system/

# 修改 WorkingDirectory 和 ExecStart 路径
sudo vim /etc/systemd/system/xianyu-music-server.service
```

模板内容：

```ini
[Unit]
Description=XianYu Music Server
After=network.target mysql.service

[Service]
Type=simple
WorkingDirectory=/www/wwwroot/xymusic.example.com/server
ExecStart=/www/wwwroot/xymusic.example.com/server/server
Restart=always
RestartSec=3
User=www
Group=www
Environment=RUST_LOG=info

[Install]
WantedBy=multi-user.target
```

根据实际情况修改 `WorkingDirectory`、`ExecStart`、`User`、`Group`。

启动并设置开机自启：

```bash
systemctl daemon-reload
systemctl enable xianyu-music-server
systemctl start xianyu-music-server
```

查看运行状态和日志：

```bash
systemctl status xianyu-music-server
journalctl -u xianyu-music-server -f
```

### 首次访问

打开：

```text
https://xymusic.example.com/login
```

使用 `config.json` 中的 `admin_username` 和 `admin_password` 登录后台。首次登录后建议立即修改后台密码。

## 宝塔面板部署

适用于使用宝塔面板（BT Panel）管理 Linux 服务器的场景。整体流程与通用部署一致，区别在于用宝塔界面操作数据库、网站和守护进程。

### 1. 创建数据库

宝塔「数据库」→「添加数据库」：

- 数据库名：`chexian`
- 用户名：`chexian`
- 密码：设一个强密码
- 字符集：`utf8mb4`

### 2. 编译并上传二进制

#### 服务器上直接编译

在宝塔 SSH 终端中安装 Rust：

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
```

上传 `server/` 源码后编译：

```bash
cd /www/wwwroot/xianyu/server
cargo build --release
```

产物在 `target/release/server`。

#### 本地交叉编译后上传

Windows 下使用 WSL 或交叉编译工具链编译 Linux 二进制，编译完成后直接上传到服务器。

### 3. 构建并上传前端

```bash
cd admin-web
npm install
npm run build
```

将 `dist/` 内容上传到服务器 `/www/wwwroot/xianyu/dist/`。

### 4. 准备目录结构

```text
/www/wwwroot/xianyu/
├── server                  ← 编译好的二进制
├── config.json             ← 配置文件
├── dist/                   ← 前端构建产物
│   ├── index.html
│   └── assets/
├── uploads/                ← 上传目录
└── api/                    ← 公告、关于页等 JSON 配置目录
    ├── announcement.json
    └── about_config.json
```

### 5. 写入配置文件

创建 `/www/wwwroot/xianyu/config.json`：

```json
{
  "db_host": "127.0.0.1",
  "db_port": 3306,
  "db_name": "chexian",
  "db_user": "chexian",
  "db_pass": "宝塔创建数据库时设的密码",
  "db_charset": "utf8mb4",
  "api_secret": "替换为随机字符串",
  "api_timestamp_tolerance": 300,
  "admin_username": "admin",
  "admin_password": "替换为强密码",
  "listen_addr": "127.0.0.1:8081",
  "jwt_secret": "替换为随机字符串",
  "email_api_primary": "",
  "email_api_backup": "",
  "email_sender": "no-reply@example.com",
  "email_password": "",
  "static_dir": "./dist",
  "local_debug_no_db": false
}
```

`listen_addr` 设为 `127.0.0.1:8081`，由 Nginx 反向代理到公网。

### 6. 设置权限

```bash
chown -R www:www /www/wwwroot/xianyu
chmod +x /www/wwwroot/xianyu/server
chmod -R 755 /www/wwwroot/xianyu/uploads
```

### 7. 宝塔建站与反向代理

宝塔「网站」→「添加站点」：

- 域名：`api.example.com`
- 根目录：`/www/wwwroot/xianyu/dist`
- PHP 版本：纯静态

建好后点「设置」→「反向代理」→「添加反向代理」：

- 代理名称：`xianyu-api`
- 目标 URL：`http://127.0.0.1:8081`
- 发送域名：`$host`

或手动在站点 Nginx 配置中添加：

```nginx
location /api {
    proxy_pass http://127.0.0.1:8081;
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
}

location /admin/api {
    proxy_pass http://127.0.0.1:8081;
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
}

location /uploads {
    proxy_pass http://127.0.0.1:8081;
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
}
```

### 8. 配置守护进程

#### 方式 A：宝塔进程管理插件

宝塔软件商店搜索「进程管理」→ 安装 → 添加守护进程：

- 名称：`xianyu-server`
- 启动命令：`/www/wwwroot/xianyu/server`
- 运行目录：`/www/wwwroot/xianyu`
- 运行用户：`www`

#### 方式 B：Systemd（推荐）

```bash
cat > /etc/systemd/system/xianyu.service << 'EOF'
[Unit]
Description=XianYu Music Server
After=network.target mysql.service

[Service]
Type=simple
User=www
WorkingDirectory=/www/wwwroot/xianyu
ExecStart=/www/wwwroot/xianyu/server
Restart=always
RestartSec=5
Environment=RUST_LOG=info

[Install]
WantedBy=multi-user.target
EOF

systemctl daemon-reload
systemctl enable xianyu
systemctl start xianyu
```

### 9. 验证

- 后台管理：`https://api.example.com/login`
- API 健康检查：`https://api.example.com/api?action=check`
- 返回 JSON 即说明服务正常

## 无数据库模式与缓存迁移

服务端支持在数据库不可用时自动以本地缓存模式启动，无需预先配置数据库即可运行。适合快速部署或数据库暂未就绪的场景。

### 自动降级机制

服务端启动时会探测数据库连接：

- 数据库可连接：正常数据库模式启动，自动建表。
- 数据库不可连接：自动进入本地缓存模式，数据缓存在 `data/debug/state.json`，不阻塞启动。

本地缓存模式下，后台使用 `config.json` 中的 `admin_username` 和 `admin_password` 登录。

### 从缓存迁移到数据库

1. 启动服务端（数据库未配置时自动进入缓存模式）。
2. 登录后台 → 系统管理 → 配置文件管理。
3. 填写数据库连接信息并保存。
4. 点击「迁移本地缓存」按钮。
5. 服务端会使用新配置连接数据库、自动建表，并将缓存中的用户、用户设置、反馈数据导入数据库。本地缓存中的明文测试密码会自动转为 bcrypt 哈希。
6. 迁移完成后重启服务端。
7. 重启后数据库可连接，自动切换到正式数据库模式。

### Windows 一键启动

项目根目录提供 `一键启动服务端.bat`，双击即可启动：

- 优先运行已编译的 `server.exe`。
- 没有 `exe` 时尝试 `cargo run` 源码启动。
- 数据库不可用时自动进入本地缓存模式。

## 部署后检查

按下面顺序检查：

1. 访问后台登录页，确认静态资源正常加载。
2. 登录后台，检查仪表盘是否能加载数据。
3. 打开 `https://xymusic.example.com/api?action=check`，确认 API 能返回服务端响应。
4. 在后台「系统管理 -> 邮箱机设置」配置邮箱机并发送测试邮件。
5. 如启用人机验证，在后台「系统管理 -> 人机验证设置」保存 Turnstile 或 hCaptcha 配置。
6. 在客户端服务器 API 地址中填写 `https://xymusic.example.com/api`，不要填写 `/admin/api`。
7. 测试客户端登录、注册、找回密码和发送邮箱验证码流程。

### 更新发布

后续更新时，按下面顺序替换产物：

1. 重新构建 `admin-web/dist/` 和 `server/target/release/server`（运行 `构建部署包.sh` 或 `交叉编译Linux.bat`）。
2. 上传新的 `admin-web/dist/` 覆盖旧静态文件。
3. 停止服务端：`systemctl stop xianyu-music-server`。
4. 替换 `/www/wwwroot/xymusic.example.com/server/server`。
5. 确认 `config.json` 不被覆盖。
6. 启动服务端：`systemctl start xianyu-music-server`。
7. 查看日志：`journalctl -u xianyu-music-server -f`。

## 构建脚本说明

| 脚本 | 平台 | 说明 |
|---|---|---|
| `build-linux.cmd` | Windows | 在 Windows 上交叉编译 Linux 部署包，输出到 `deploy-linux/` |
| `交叉编译Linux.bat` | Windows | 中文入口，实际调用 `build-linux.cmd` |
| `start-server-linux.sh` | Linux | Linux 部署包里的启动脚本 |
| `构建部署包.sh` | Linux | 在 Linux 上构建前端 + Rust 服务端，打包到 `deploy/` |
| `一键启动服务端.sh` | Linux | 在 Linux 上启动服务端，兼容开发和部署目录 |
| `构建部署包.bat` | Windows | 构建 Windows 版前端 + 服务端，打包到 `deploy/` |
| `一键启动服务端.bat` | Windows | 在 Windows 上启动服务端 |
| `start.bat` | Windows | 本地开发模式，启动前端 dev server + 后端 |
| `clean.bat` | Windows | 清理构建缓存 |
| `cross-compile-android.bat` | Windows | 交叉编译 Android aarch64 版本 |

## 安全说明

- `config.json` 包含数据库密码、签名密钥和 JWT 密钥，不要提交到公开仓库。
- `api_secret` 和 `jwt_secret` 生产环境必须改为随机长字符串。
- 后台初始密码部署后应立即修改。
- 邮箱授权码、人机验证 Secret 只保存在服务端或后台配置中，不要写入客户端。

## 许可

本项目基于弦予源码可见协议（XianYu Source-Available License，XSAL）1.2 授权发布，SPDX 标识：`LicenseRef-XSAL-1.2`，完整协议文本见 [LICENSE](LICENSE)。允许个人非商业自编译、修改、服务端自部署及累计不超过 500 人的小范围非商业分发，禁止商业使用。

## 客户端渠道策略

服务端支持按 `X-XY-Channel` 请求头区分官方客户端（`official`）、社区自编译客户端（`community`）与未携带该头的旧客户端（`legacy`），通过 `ALLOWED_CLIENT_CHANNELS` 环境变量或 `config.json` 的 `allowed_client_channels` 配置允许接入的渠道（默认 `official,community,legacy`）。官方部署建议按 `official,legacy` → `official` 逐步收紧。详见 `docs/CLIENT_CHANNEL_POLICY.md`。
