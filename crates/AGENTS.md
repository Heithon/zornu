# Rust 内核

- 使用 Edition 2024，各 crate 继承 workspace lints。执行 `just check` 和相关测试。
- 边界读取清单与请求时解析为 `zornu-types` 类型。内部消费已验证值，枚举穷尽匹配。
- 库中有领域错误时使用 `thiserror`。CLI 使用 `anyhow` 在操作边界补充上下文，通过 `?` 向上传递。
- SQLite 每个连接启用 WAL、synchronous=NORMAL、foreign_keys=ON、busy_timeout=5000；表结构参照开发文档第 3 节。
- 资产检出通过 `reflink-copy` 物理复制到项目目录并清除只读锁，以 `blake3` 对比 `source_hash` 检测本地定制漂移；外部项目媒体 Range 路由必须经 `dunce::canonicalize` 校验位于已注册 `workspace_dir` 内，外部 `entries` 启动接口严禁暴露给 MCP。
- 任务进程由 supervisor 管理整棵进程树，注入的密钥使用 Zeroize，日志与 SSE 在写出前脱敏。
- 生成器位于 `zornu-types/examples/export_contracts.rs`。协议演进依 .agents/skills/contract-sync 核对序列化、Schema 和 TS。
