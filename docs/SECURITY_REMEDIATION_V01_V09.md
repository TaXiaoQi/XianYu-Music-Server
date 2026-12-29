# 安全整改说明与线上密钥轮换操作手册（V-01 ～ V-09）

对应渗透测试报告（`D:\Program Files\Toor\xy\REPORT.md`）逐项修复说明。**代码修复必须部署上线，并在线上完成密钥与令牌轮换后，漏洞才算真正闭环。**

## 一、逐项修复对照

| 编号 | 根因 | 代码修复 |
| --- | --- | --- |
| V-01 | `config.json` 泄露 `jwt_secret` / `api_secret` / `qq_app_key` / fallback token；后台配置接口与部署包外泄合并后的密钥 | 1. `admin/config_file.rs`：`get` / `get_no_db` 仅限 `super_admin`；`public_config` 改为**白名单输出**，所有密钥字段（含新增 `api_secret_previous`）只回传空串与 `has_xxx` 布尔值，绝不回显 `qq_app_key`、fallback token、迅雷 secret 等合并值。<br>2. `merge_config_from_body` 支持 `api_secret_previous` 传空串写为 `null`，彻底清空旧密钥。<br>3. `构建部署包.bat`：不再打包 `server/config.json`，只打包无密钥模板 `server/config.example.json`；删除脚本内硬编码 `api_secret` 与默认口令 `adminadmin`。<br>4. 本地 `server/config.json` 已重新随机生成 `jwt_secret` 与 `api_secret`（文件本身在 `.gitignore`，未被 git 跟踪）。 |
| V-02 | `view_table` 无表白名单，`guest` 角色可读 `admin_users` / `user_tokens` / `email_verify_codes` 等表 | `admin/db.rs`：`view_table` 仅限 `super_admin`；表名先过正则 `^[a-z_][a-z0-9_]*$`（在 `information_schema` 查询前拦截），再查服务端静态表白名单（约 53 张非敏感业务表，明确排除账号、令牌、验证码、系统密钥配置、邮件正文/测试记录、同步密文分片等表）；返回行统一经 `sanitize_row_for_view` 掩码 `password` / `secret` / `token` / `code` 等敏感列并截断超长字段。`data_group_detail` 同步做角色与敏感列限制。后台前端 `Database` 页面路由对非超管隐藏。 |
| V-03 | `download_backup` 等备份/表维护操作无 `super_admin` 限制 | `backup_db` / `list_backups` / `view_backup` / `download_backup` / `delete_backup` / `repair_database` / `list_tables` / `clear_data_group` 全部收紧为 `super_admin`。`download_backup` 额外记录完整 `log_operation` 操作日志与 `SECURITY` 级别 `tracing::warn` 告警日志（操作者、IP、文件名、大小）。 |
| V-04 | `user_tokens.token` 查询存在明文回退（`WHERE token = ? OR sha256 = ?`），且库内可能存在明文 token | `handlers/token.rs`：`find_by_token` 与 `verify_owner` 只按 `SHA-256(token)` 哈希列查询，删除明文比对分支与明文诊断 SQL。签发原本使用 `rand::thread_rng()`（OS 播种的 CSPRNG）生成 32 字节（64 hex 字符）随机令牌并仅存哈希。历史库内若残留明文 `token` 行，去掉明文查询分支后其永远无法匹配 `SHA-256(提交值)`，持有旧 token 的客户端会收到 401 并自动重新登录换发哈希 token；也可按第三节 SQL 主动清空 `user_tokens` 强制全员重登。 |
| V-05 | `api_secret_previous` 长期有效，双钥过渡变成永久两把万能钥匙 | `config.rs` / `main.rs`：新增 `api_secret_previous_expires_at`（或环境变量 `API_SECRET_PREVIOUS_EXPIRES_AT`，Unix 秒），配置旧密钥时**默认只给 24 小时过渡窗口，硬上限 7 天**，到期后签名验证与 AES 解密均自动拒绝旧密钥；`validate_security` 打印剩余分钟数。支持 `api_secret_previous` 置空立即清除。 |
| V-06 | `VIEW_OTHER_ACTIONS`（`favorites_sync_download` / `file_sync_download` / `file_sync_v2_download_ops`）对归属不匹配（Mismatch）请求直接放行 | 删除 `VIEW_OTHER_ACTIONS` 白名单与 Mismatch 隐式放行分支，跨用户身份不匹配一律返回 `401`。客户端同步均传本人 `ciyuanxi_id`，不受影响；管理端查看用户数据走 `get_user_playlists` / `get_user_favorites`（后台独立鉴权）。同时修复了请求体未带 `identity` 字段时提前返回、跳过 `verify_owner` 校验的旁路。 |
| V-07 | 用户 token 不校验 `device_id`，泄露后可跨设备重放 | `ReqCtx` 解析请求头 `x-device-id` / `x-device` 与 UA，`token.rs` 提取请求 `device_id`/`deviceId` 或请求头，与 `user_tokens.device_id` 绑定关系比对：库内已绑定非空设备且本次请求携带设备号时不一致即拒绝（`DeviceMismatch` → 401），兼容未携带设备字段的旧客户端部分接口。支持 `FORCE_USER_TOKEN_RESET=1` 启动一次性清空全部用户令牌。 |
| V-08 | `email_verify_codes.code` 明文 6 位验证码可被 `view_table` 直接读出；且验证码明文曾写入 `email_send_log.subject` | 1. `view_table` 已彻底禁止读 `email_verify_codes`、`email_test_codes`、`email_send_log` 等表。<br>2. 验证码入库改为 `HMAC-SHA256(jwt_secret, code)` 64 位十六进制摘要（防 6 位数字空间裸哈希暴力穷举），`schema.rs` 将 `code` 列扩为 `VARCHAR(64)` 并清除存量明文码；登录、注册、找回密码、改密、解绑/注销、换绑全部改为按摘要查询并在消费时原子标记/删除。<br>3. 修复新发现的旁路：`account.rs` 原先将 `邮件主题 ... 验证码: 123456` 写入 `email_send_log.subject`，现已去除明文码；`ensure_schema` 启动迁移会清洗历史 `email_send_log.subject` 末尾的 6 位验证码并删除存量明文验证码行。 |
| V-09 | 备份文件名固定 `backup_YYYYMMDD_HHMMSS.sql.gz` 可预测，叠加 V-03 可直接猜名下载 | `perform_backup` 文件名改为 `backup_YYYYMMDD_HHMMSS_<16位随机hex>.sql.gz`（总长度 46 字符，兼容 `sanitize_filename` 与 64 字符上限），不可枚举；配合 `download_backup` 强制 `super_admin` 鉴权。新增 `BACKUP_DIR` 环境变量支持把备份目录指定到 Web 根目录之外的独立目录（默认仍为 `beifen`，SPA fallback 已拦截 `..` 穿越）。 |

## 二、上线后必须执行的轮换步骤（不可省略）

> 报告中的测试者已经拿到过线上 `jwt_secret`、`api_secret`、`api_secret_previous`、`qq_app_key`、fallback 签名 token 和数据库口令。**只部署新二进制而不换密钥，攻击者手里的旧密钥依然有效。**

### 1. 生成新密钥（本地安全机器执行）

```powershell
# PowerShell 生成 64 位十六进制随机密钥（32 字节）
-join ((1..32) | ForEach-Object { '{0:x2}' -f (Get-Random -Minimum 0 -Maximum 256) })
# 更推荐用密码学随机数生成器生成多个独立密钥（不要用同一个值复用）：
$rng = [System.Security.Cryptography.RandomNumberGenerator]::Create()
function New-Secret { $b = New-Object byte[] 32; $rng.GetBytes($b); ($b | ForEach-Object { $_.ToString('x2') }) -join '' }
$jwt = New-Secret; $api = New-Secret; $apiPrev = ''
```

### 2. 线上服务端环境变量 / 配置更新

优先用环境变量注入（不落 `config.json` 明文，环境变量优先级高于 `config.json`）：

```bash
# 必填：全新随机值，切勿沿用泄露值
JWT_SECRET=<新生成的64位hex>
API_SECRET=<新生成的64位hex>
# 双钥过渡：若担心已分发客户端升级不及，可临时设置旧 api_secret 为 API_SECRET_PREVIOUS
# 默认 24 小时到期；也可显式指定过期时间（Unix 秒，最长不超过 7 天）
# API_SECRET_PREVIOUS=<旧api_secret>        # 用完立即清除！
# API_SECRET_PREVIOUS_EXPIRES_AT=<now+86400>
# 轮换其它已泄露凭据：
DB_PASS=<新数据库密码>                       # 先在 MySQL 改密再改这里
QQ_APP_KEY=<向 QQ 互联申请重置后的新 AppKey>
FALLBACK_SIGNER_TOKEN=<新生成的64位hex>     # 若启用外部 FALLBACK_SIGNER_URL，签名服务端同步改
EMAIL_PASSWORD=<新邮箱SMTP授权码>
CAPTCHA_SECRET / TURNSTILE_SECRET / HCAPTCHA_SECRET 若有泄露一并重置

# 一次性强制下线所有用户令牌（首次带新配置重启时设置）：
FORCE_USER_TOKEN_RESET=1
# 备份目录放到 Web 根之外：
BACKUP_DIR=/var/lib/xianyu/backups
```

> 说明：`api_secret` 同时用于桌面/移动/手表客户端的 HMAC 请求签名。由于客户端程序分发给最终用户，`api_secret` 无法做到绝对保密（逆向客户端可提取），因此本次整改重点保证：**即使攻击者知道 `api_secret`，没有用户真实登录 token 也无法伪造任何用户身份**（V-04/V-06/V-07 已封堵伪造链）。`api_secret_previous` 只是短期过渡兼容，完成客户端升级后务必清空（后台配置页将 `api_secret_previous` 留空保存，或环境变量置空后重启）。

### 3. MySQL 侧强制失效管理端会话与用户会话

如果未使用 `FORCE_USER_TOKEN_RESET=1`，也可直接执行 SQL：

```sql
-- 所有已登录后台管理员 JWT 立即失效（token_invalid_before 已接入每次请求校验）
UPDATE admin_users SET token_invalid_before = UNIX_TIMESTAMP();

-- 吊销全部用户 token（用户需重新登录一次）
DELETE FROM user_tokens;

-- 清除可能残留的明文 token / 明文验证码 / 邮件日志中的验证码
DELETE FROM user_tokens WHERE token NOT REGEXP '^[0-9a-f]{64}$' OR CHAR_LENGTH(token) <> 64;
DELETE FROM email_verify_codes WHERE CHAR_LENGTH(code) <> 64 OR used = 1 OR expired_at < NOW();
UPDATE email_send_log SET subject = '历史验证码通知（明文已清除）' WHERE subject REGEXP '验证码: [0-9]{6}$';

-- 清理历史遗留的可预测旧格式备份文件名对应文件（建议在服务器文件系统确认后手动移走或重命名加随机后缀）
-- 旧文件形如 backup_20261228_120000.sql.gz，下载接口已限 super_admin，仍建议清理旧备份目录权限（chmod 700）。
```

管理员默认口令检查：`admin_users` 若仍存在初始口令账号，登录后立即修改强密码（`admin/auth.rs` 改密会自动刷新 `token_invalid_before`）。

### 4. 重启与验证清单

1. 首次重启带着 `FORCE_USER_TOKEN_RESET=1` 启动，确认日志出现 `已强制注销全部用户登录令牌`，随后**移除 `FORCE_USER_TOKEN_RESET`** 再重启一次（防止以后每次重启把全部用户踢下线）。
2. 检查日志确认 `api_secret_previous` 到期时间提示正常（若配置了过渡密钥）。
3. 验证未登录 / 普通管理员（`admin` 或 `guest` 角色）调用 `view_table`、`download_backup`、`backup_db` 返回 `403`；`super_admin` 调用非白名单表 `admin_users` / `user_tokens` 返回 `403`。
4. 验证请求头/参数伪造他人 `ciyuanxi_id` 调 `file_sync_download` 返回 `401`。
5. 验证桌面 / 移动 / 手表端登录、歌单同步、邮箱验证码登录与重置密码全流程正常。

### 5. 渗透证据文件处置

`D:\Program Files\Toor\xy\` 下的 `loot.json`、下载的 `.sql.gz` 备份包等包含真实用户与密钥数据，属于测试证据：

- **不要删除**，保留用于整改复测对照与责任审计。
- 移动到仅本机管理员可读的位置，不要提交进任何 git 仓库或分发；复测确认线上旧密钥全部失效、旧备份无法再下载后，按团队数据保管制度归档或安全销毁。
