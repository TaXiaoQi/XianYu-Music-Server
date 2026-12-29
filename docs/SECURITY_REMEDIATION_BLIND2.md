# 越权与黑盒盲测（R3，xy-blind2）整改记录

> 对应报告：`D:\Program Files\Toor\xy-blind2\REPORT.md`（2026-12-29）
> 代码提交：Server `master`（本轮提交），已部署首尔 `47.80.58.50`。

## 1. 逐项处置

| 报告项 | 结论与处置 |
|---|---|
| **#1（中危）角色授权 fail-open** | `role_allowed` 已再无 `_ => true`：仅显式 `super_admin`/`admin`（仍受 `SUPER_ADMIN_ONLY_ACTIONS`/`USER_PRIVACY_ACTIONS` 约束）、`guest`、`admin2` 放行，其余一律 `false`。`verify_token` 改为回查 `admin_users` 的 `role`、`status`、`token_invalid_before`：账号不存在/`status != 1`/`iat < invalid_before` 均拒绝，且**以数据库当前 role 覆盖 JWT 内 role**，降级/停用/伪造未知角色立即生效。 |
| **#3（低危）JWT 角色不随库更新** | 同上（`verify_token` 同时校验 `status` 与 DB `role`；角色变更/停用 handler 本就写 `token_invalid_before = NOW()`）。 |
| **#2（低危）SSRF 校验 TOCTOU/重定向/IPv4-mapped IPv6** | 新增 `resolve_validated_addrs` 一次解析并校验全部 IP 返回 `(host, SocketAddr[])`；新增 `build_ssrf_safe_client` 统一构造外呼客户端：`.redirect(Policy::none())` 禁用重定向 + `resolve_to_addrs` 固定已校验 DNS 结果（域名经 HTTPS 时 SNI/证书校验不受影响）；`is_private_ip` 对 IPv6 先 `to_ipv4()` 归一化（拦截 `::ffff:127.0.0.1`、`::ffff:169.254.169.254`、`::127.0.0.1` 等）并补 multicasts。已用于 `audit_policy::call_external`、`commtool::webhook::test_webhook`、`commtool::webhook` 运行时推送、`commtool::api` 四处。 |
| **#4（低危）admin_login 无 PoW/验证码、账号锁 DoS** | `admin_login` 前置 `require_pow`（`main.rs` admin 分发分支，位于 IP 限速与 DB 可用检查之后、密码校验之前）：无/错 PoW 直接 400，**不进入密码校验也不累加账号失败计数**。后台前端 `auth.ts` 登录前调用 `buildPow()`（`email.ts`，异步分片求解，不阻塞页面；迭代上限 5M→12M 降低偶发失败），把 `pow` 随 `admin_login` 提交。账号级 5 次/15min→锁 30min 与 IP 限速保持（不再可零成本触发锁号）。 |
| **#5（低危）get_leaderboard 返回 ciyuanxi_id** | **保留 ciyuanxi_id**：客户端排行榜点击用户即依赖该字段作为 `platformId` / `openOnlineDetail` 目标打开用户主页（桌面 `LeaderboardPage.vue`/`useStatisticsLeaderboard.ts`、移动 `account_api.stats.dart`），且 `ciyuanxi_id` 本身是面向其他用户的公开账号标识（用户搜索/分享均可见），服务端已下发 `is_me` 标记且缓存 60~600s、limit≤100。不改字段以免破坏已发布客户端的排行榜→用户主页跳转。 |
| **#6（低危）qq_share_sign 为任意 URL 签名** | `share.rs` 增加 `is_allowed_qq_share_host_for`：仅允许配置 `public_base_url`/`share_base_url` 的主机以及 `xianyumusic.cn`、`www.xianyumusic.cn`、`share.xianyumusic.cn`、`api.xianyumusic.cn`，必须 http(s)、拒绝带 `userinfo@` 与协议相对地址。含单测；客户端鸿蒙 QQ 分享传的 `_ensureUrl` 分享链接域名匹配通过。 |
| **#7（低危）TV 登录 QRLjacking** | 服务端 `scan_tv_login` 已返回设备 `app_name`/`device_id`/`location` 供确认页展示，`confirm_tv_login` 已核对扫码者与 token 归属（标准 OAuth 设备流，需受害者主动扫码+确认）。本轮加固：同一二维码已被其他账号扫码后不允许再被另一账号覆盖扫码（409），防抢绑已扫登录码。 |
| **#8（信息）主站 CSP unsafe-inline** | 信息级项：主站 7 个静态 HTML 共 9 处内联事件属性（`onclick` 等）与 3 处内联脚本；CSP hash 无法白名单内联事件属性（需 `unsafe-hashes` 或改造 HTML），强删会破坏官网按钮。已在官网源码后续迭代中把脚本外置、`onclick` 改 `addEventListener` 后再收紧 CSP；当前按报告“风险有限”说明保留。 |
| **#9（信息）Nginx 版本号 / OpenSSH 8.0** | 已在首尔 `/etc/nginx/nginx.conf` 的 `http {}` 加 `server_tokens off;`（备份 `nginx.conf.bak.r3b_*`，`nginx -t` 通过后 reload），响应头现为 `Server: nginx` 无版本号。SSH 实测 `sshd -T`：`permitrootlogin without-password`、`passwordauthentication no`、`pubkeyauthentication yes`，已只允许密钥登录无需改动。 |
| **#10（信息）未签名公开配置接口** | `get_source_status` 已从 `/api` 免签名单移除（全工作区检索确认无任何客户端调用，自测页经 `proxy_api_test` 带签）；未签名返回 403，带合法签名 200。`email_get_captcha_config`/`email_get_turnstile_config` 必须保持免签：网页邮箱登录/注册页在未登录、无 `api_secret` 状态下获取人机验证配置。生产启用 Turnstile 为运维控制台操作项（后台配置 `turnstile_secret`/`site_key`），未强制改变验证方式（服务端已强制 PoW + 内置验证码）。 |

## 2. 验证结果
- Rust：`cargo test` **166 passed / 0 failed**（新增 SSRF 归一化/拒绝用例、角色 fail-closed 用例、qq 分享域名白名单用例）；`cargo check` 0 警告。
- 前端：`vue-tsc` 0 错误；`vite build` 成功（`index-BZnH-NPS.js`）；`vitest` **73 passed**。
- 首尔线上黑盒回归 **18/18 通过**：guest(id=3) JWT 伪造 `super_admin` 调 `add_admin`→403、同 token 实际按 DB guest 只读+脱敏；`admin_login` 无 PoW→400、有效 PoW→401；4 类内网/元数据地址在 `test_webhook` 与 `comm_http_client` 均 400；`qq_share_sign` 第三方域 400、官方 share 域 200；`get_source_status` 未签名 403、签名 200；新前端 `index-BZnH-NPS.js` 公网 200；`/api/version.json` 仍无 `downloadPwd`。测试用的假账号限流/登录日志记录已清理。
- 回滚锚点（首尔）：`src.bak.r3b_20261229_165534`、`target/release/server.bak.r3b_*`、`admin-web/dist.bak.r3b_*`、`/etc/nginx/nginx.conf.bak.r3b_*`。
