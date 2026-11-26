---
name: contract-sync
description: >-
  当修改 ZORNU 的 asset.json、zornu.json、多模态批注锚点（FeedbackAnchor）或 HTTP/SSE/MCP 载荷结构时使用，确保 Rust 唯一类型源、JSON Schema、前端 TypeScript 声明、文档示例与数据库约束完全同步。
---

# 数据契约同源同步（Contract Sync）

`crates/zornu-types` 是全栈清单与公共结构的唯一来源。`schemas/` 与 `ui/src/types/generated/` 由 `just gen-types` 单向生成（受 `.agents/hooks.json` 写保护，不直接手工修改）。

## 同步步骤

1. **修改 Rust 源类型（`crates/zornu-types`）**
   - 多形态载荷（如 `DeliverableItem`、`ProjectEntry`、`FeedbackAnchor`、`Shape2d`）统一使用 `#[serde(tag = "...")]` 强类型枚举建模，避免拆成松散的可选字段组合。
   - `AssetManifest` 的 `auth / params / execution` 为云端 `connector` 可选配置；`AssetManifest` 与 `ProjectManifest` 的每个顶层字段均编写中文 `///` 文档注释（`schemars` 依赖其输出字段 `description`，与前端 `satisfies Fields<...>` 编译期校验对齐）。
   - 无 `#[serde(default)]` 的可选字段统一标注 `#[ts(optional = nullable)]`。
   - 新增需要导出至前端的独立根类型时，在 `crates/zornu-types/examples/export_contracts.rs` 的 `sync_contracts` 中登记 `bindings.visit::<...>()`。
2. **重新生成 Schema 与前端声明**
   - 运行 `just gen-types`，核对 `schemas/asset.schema.json`、`schemas/zornu.schema.json` 与 `ui/src/types/generated/index.ts` 的必填项（`required`）、可空性与枚举字面量。
3. **同步文档示例、数据库与调用方**
   - `crates/zornu-types/tests/manifests.rs` 直接截取 `docs/zornu需求文档.md`（4.3 节）与 `docs/zornu开发文档.md`（4.1、4.2 节）中的 JSON 代码块做往返测试；字段变更时同步更新两份文档示例及单测（若文档章节行号变动，同步更新 `AGENTS.md` 与 `CLAUDE.md`）。
   - 涉及持久化字段时，同步更新 `crates/zornu-core/migrations/` 中的 SQLite `CHECK` 约束、外键及前后端消费代码。

## 验证门禁

运行 `just check` 与 `just test`，确认契约零漂移检查、双文档 JSON 往返测试及前端 `tsc --noEmit` 与 ESLint 零警告通过。
