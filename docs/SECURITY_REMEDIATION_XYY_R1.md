# 第二份渗透报告（R1，`anime.xisb.cn/safe/xianyyu/`）整改说明

对应报告目标：`https://back.xianyumusic.cn`（测试时间 2026-12-28 22:48–23:20，版本 R1）。
共 7 项条目（XYY-01 ～ XYY-07）+ 报告第四节列出的 5 个建议人工深挖方向，逐项处置如下。

## 一、7 项条目处置

| 编号 | 报告结论 | 源码核查结论与整改 |
| --- | --- | --- |
| **XYY-01**（高危） | `GET /api/?action=install` 匿名无签名返回 `{"code":200,"msg":"安装完成"}` | **属实（但无破坏性写库）**。`reporting::install` 实际只是 `SELECT 1` 探活桩，不执行建表或初始化写入（表结构由服务启动 `schema::ensure_schema` 幂等迁移完成，这也解释了报告观察到备案号等数据未变）。整改：1) `install` handler 默认返回 `404 未知操作`，仅在环境变量 `ENABLE_INSTALL_API=1` 显式开启时放行并记录 `SECURITY` 审计日志；2) `main.rs` 从 `no_sign` 免签表移除 `install`，匿名无签名调用直接 `403 签名验证失败`；3) 后台 API 自测页移除 `install` 测试项。 |
| **XYY-02**（中危） | `email_register` 等 4 个接口免签名、人机验证配置返回 `enabled:false`，疑似可脚本轰炸/撞库 | **核心指控不成立（误读配置接口），但做了进一步加固**。这 4 个接口属于独立的 `email_auth` 测试体系（浏览器网页 `/email/*` 调用，无法内置 App 的 `api_secret` 签名，故免签是设计使然）。报告只看到 `email_get_turnstile_config` 的 `enabled:false`，**未实际发 POST 请求验证服务端守卫**。源码实证：四个写接口全部**无条件**执行 `require_pow`（不带 `pow` 直接 400，挑战一次性消费、校验 SHA-256 前导零难度，不受 `pow_required` 开关影响）+ `require_captcha`（Turnstile 未启用时**强制内置数学验证码**，绑定 IP 且一次性消费）。此外还有 IP 60s 10 次限流冷却封禁、邮件发送每 IP 10 次/小时、50 次/天、单邮箱 60s 冷却、密码/验证码 5 次错误锁 15 分钟。**额外加固**：1) `send_code` 新增**单邮箱 24h 最多 10 封**上限，封堵换 IP 绕过 IP 配额轰炸同一邮箱；2) `email_test_codes.code` 由明文改为存 `HMAC-SHA256(jwt_secret, code)` 摘要，列宽扩至 `VARCHAR(64)` 并迁移清理存量明文码（与第一份报告 V-08 对齐）；3) 注册/重置密码消费验证码改为 `UPDATE ... WHERE used=0` 原子消费并校验影响行数，封堵并发双花同一验证码；4) 自测页 `email_send_code` 预期码修正为 `[400, 429]`（不带 PoW 和验证码时稳定 400）。 |
| **XYY-03**（中危） | `proxy_api_test` 服务端代签功能，低权限角色若未限角色可任意调 App 接口 | **部分属实（原代码对 `admin` 一级角色放行）**。`role_allowed` 对 `guest`/`admin2` 因非只读动作拒绝，但对普通 `admin` 角色返回 `true`；`AdminLayout.sensitiveBlocked` 也只拦 guest/admin2，普通 `admin` 可直接访问自测页。整改：1) `proxy.rs` handler 首行强制 `ctx.role == "super_admin"`，否则 `403`；2) `role_allowed` 显式限定 `proxy_api_test` 仅 `super_admin`（双保险）；3) 目标 `api_action` 强制小写 snake_case 格式校验 + **33 个测试接口白名单**（明确排除 `install`、`check` 等敏感动作），`method` 仅允许 `GET`/`POST`；4) 每次代签写 `SECURITY proxy_api_test` 审计日志（操作管理员 ID/用户名/IP/目标接口）；5) 新增环境变量 `DISABLE_PROXY_API_TEST=1` 可在生产一键彻底关闭代签（返回 404）。 |
| **XYY-04**（低危） | `GET /api/?action=check` 匿名返回 `{"connection":true}` 暴露数据库连通状态 | **属实**。整改：`check` 从 `no_sign` 免签表移除（匿名直调返回 403），且 handler 不再查询数据库，仅返回静态 `{"status":"ok"}`，不再向外泄露 DB 连接状态；自测页移除 `check` 测试项。 |
| **XYY-05**（低危） | 前端 JS 分块暴露全部后台操作名、参数、角色及 API 自测接口定义表 | **部分属实（攻击面清单暴露，未发现硬编码密钥）**。整改：1) 路由表中 `ApiTest` 与 `MobileApiTest` 改为条件注册 `import.meta.env.VITE_ENABLE_API_TEST === 'true'`，**默认 `vite build` 产物不再生成 `ApiTest*.js` / `MobileApiTest*.js` 分块**（已实测验证：产物中自测接口表特征串 `test_nonexist` 为 0 命中）；2) 前端路由全局守卫对 `ApiTest`/`MobileApiTest`/`Database`/`MobileDatabase` 强制要求当前缓存角色为 `super_admin`（且后端本就有独立 `verify_token` 校验角色，缓存角色仅控制界面展示）；3) 桌面侧边栏与移动端“更多”菜单的数据库管理/接口测试入口仅对超管显示，`sensitiveBlocked` 同步拦截自测页非超管直访 URL；4) 自测页定义表移除 `install`/`check` 项；5) 报告建议的后台路径 VPN/IP 白名单属于 Nginx/网络层运维加固，可在反代对 `/admin` 与后台静态路径加 `allow`/`deny` 或 Basic Auth（与后台登录双因子无关，注意别让 `/api` 受影响）。 |
| **XYY-06**（警告） | 重复 `action` 参数（HPP）时服务端取最后一个 action | **属实（行为一致未绕过，但与 WAF 存在解释差异风险）**。整改：`handle_api` 与 `handle_admin_api` 在解析前直接扫描原始 query，对包含多个 `action` 键的请求（含 `%61ction` 等百分号编码/加号变形键）直接返回 `400 参数 action 重复`；附单元测试覆盖重复与编码变形场景。 |
| **XYY-07**（警告） | crt.sh 查询 502，源站 IP 未确认（测试覆盖说明） | 非代码漏洞，无需改代码。运维侧建议：确认源站防火墙/安全组**只对 CDN 回源 IP 段开放 80/443**，拒绝非 CDN 来源直连源站 IP（防绕过 CDN/WAF 打源站），并定期复核 SSL 证书透明度日志。 |

## 二、报告第四节 5 个建议深挖方向核查结论

1. **`install` 服务端实现**：确认无任何 `CREATE TABLE`/管理员重置逻辑，仅 `SELECT 1`。现已默认 404 + 强制签名。
2. **邮箱通道频率限制**：已确认存在且远超报告预期——PoW + 内置数学验证码 + 账号 5 次锁 15 分钟 + IP/邮箱多档配额；本次再补单邮箱日上限与验证码哈希。
3. **`proxy_api_test` 角色限制**：已实测代码确认原来普通 `admin` 角色可调用，现已限 `super_admin` 并加 action 白名单。
4. **带签名接口水平越权（`get_user_info`、`get_user_settings`、`list_my_feedback`、`report_listen_stats`、`delete_account`）**：
   - 这 5 个动作**全部在 `USER_BOUND_ACTIONS` 中**，`handlers::dispatch` 入口统一调用 `check_dispatch_auth` → `verify_owner`（按 `SHA-256(token)` 校验，且核对 token 绑定的 `ciyuanxi_id` 与请求体 `ciyuanxi_id`/`user_id`/`id`/`uid` 一致）。
   - 已结合第一份报告 V-06/V-07 修复了**请求体不带身份字段时跳过校验**、**身份键只认 `ciyuanxi_id` 不认 `id`/`uid` 的混淆绕过**以及**明文 token 回退**问题；请求换他人 `ciyuanxi_id` 会命中 `OwnerState::Mismatch` 返回 `401`。
   - 注意：本地 `config.json` 中 `require_user_token: true`（不带 token 直接 401）。**请确认线上生产配置 `require_user_token` 同样保持 `true`**（或环境变量 `REQUIRE_USER_TOKEN=true`），避免未携带 token 的纯签名请求落入兼容放行分支。
5. **后台 Token 存 `localStorage`（XSS 可读取）**：
   - 已具备兜底：后台 `token_invalid_before` 校验（改密/改角色/封禁即吊销全部旧 JWT）、空闲自动登出、JWT 有效期限制。
   - 改存 HttpOnly Cookie 属于大改（CSRF 防护需同步重做），当前保留 localStorage；防 XSS 的关键是后台视图避免未消毒 `v-html`、保持 Vue 默认转义与 Nginx 安全响应头。建议线上 Nginx 补充 `Content-Security-Policy`、`X-Content-Type-Options: nosniff`、`Referrer-Policy` 等响应头（CSP 需先按现有内联脚本/样式评估再强制，可先 `Content-Security-Policy-Report-Only` 试运行）。

## 三、部署与回归验证步骤

1. **部署服务端二进制与后台静态产物**：本次改动了服务端和 `admin-web/dist`，两者需一起发布。若服务器反代缓存了旧 hash 的 `index-*.js`，发布后需刷新 CDN/反代缓存并确认旧 `ApiTest-*.js` 文件已从服务器静态目录删除（本地 `scripts/clean.mjs` 已清空旧 `dist` 后全新构建）。
2. **生产环境可选环境变量**：
   - `REQUIRE_USER_TOKEN=true`（确认用户接口强制携带登录 token）
   - `DISABLE_PROXY_API_TEST=1`（生产彻底关闭代签测试；开启后 `super_admin` 也用不了自测页）
   - `POW_REQUIRED=true`（新版客户端全量后开启 username 流程强制 PoW；email_* 本就已无条件强制）
   - 默认不要设置 `ENABLE_INSTALL_API`（或确保不为 `1`）。
3. **复测命令**（对线上域名执行，验证报告项已闭环）：

```bash
# XYY-01：应返回 403 签名验证失败（不再是无鉴权 200）
curl -i 'https://back.xianyumusic.cn/api/?action=install'
# XYY-04：应返回 403 签名验证失败（不再返回 connection:true）
curl -i 'https://back.xianyumusic.cn/api/?action=check'
# XYY-06：应返回 400 参数 action 重复
curl -i -X POST 'https://back.xianyumusic.cn/admin/api?action=get_users&action=admin_login'
# XYY-03：用普通 admin / guest 登录后调 proxy_api_test，应返回 403（guest 在 dispatch 或 role_allowed 即被拦）
# XYY-05：后台首页引用的最新 index-*.js 中不再含 ApiTest 分块引用，直接访问 /assets/ApiTest-*.js 应为 404
```
