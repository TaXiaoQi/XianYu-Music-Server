//! 每日推荐分层模块：
//! - `domain`：纯模型/规则（无数据库、无 HTTP）
//! - `repo`：MySQL 读写
//! - `service`：用例编排与缓存
//! HTTP 适配仅保留在 `handlers::recommend`。

pub mod domain;
pub mod engine;
pub mod repo;
pub mod service;
