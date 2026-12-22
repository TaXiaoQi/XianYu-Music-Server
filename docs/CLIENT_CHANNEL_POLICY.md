# 客户端渠道策略（ALLOWED_CLIENT_CHANNELS）

服务端按请求头 `X-XY-Channel` 区分客户端构建渠道：

| 渠道 | 来源 |
| --- | --- |
| `official` | 官方 CI 打包（`XY_BUILD_CHANNEL=official`） |
| `community` | 社区自编译（源码默认构建） |
| `legacy` | 未携带 `X-XY-Channel` 的旧客户端（缺省归类） |

## 配置

`config.json`：

```json
{
  "allowed_client_channels": ["official"]
}
```

或环境变量（优先级更高，逗号分隔）：

```bash
ALLOWED_CLIENT_CHANNELS=official
```

源码默认 `official,community,legacy`（自部署开箱即用）。可选值仅限
`official` / `community` / `legacy`，为空或含未知值会在启动校验阶段拒绝启动。

## 官方部署迁移步骤

1. 先发布带 `X-XY-Channel` 头的官方客户端（服务端保持默认 `official,community,legacy`）
2. 切到 `ALLOWED_CLIENT_CHANNELS=official,legacy`（社区构建被拒，旧官方客户端可用）
3. 旧官方客户端全量升级后切到 `ALLOWED_CLIENT_CHANNELS=official`

被拒请求返回：

```json
{
  "code": 403,
  "msg": "客户端渠道不受支持：请使用官方客户端，或连接自部署服务器",
  "data": { "error": "client_channel_rejected", "channel": "community" }
}
```

并写入服务端日志 `client channel rejected: action=... channel=... ip=...`。

## 豁免 action

官网、TV 编辑器与后台页面不携带客户端渠道头，以下 action 不做渠道限制：

- `share_download`
- `get_deploy_doc`
- `generate_tv_login_code`
- `poll_tv_login_status`
- `get_site_logo`

## 注意

渠道标识是**策略隔离**而非认证：客户端源码公开，自编译客户端可以伪造请求头。
防止付费流失应依赖商店购买验单 + 账号权益（`entitlement`）服务端校验。
