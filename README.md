# ZORNU

ZORNU 是面向创作者与 Agent 的本地优先数字创作资产库与多项目阶段成果审阅工作台。ZORNU 提供自包含标准资产（含作为 `template` 提供的多资产工作流方案），并通过索引外部项目目录中的 `zornu.json` 提供阶段性成果看板、多模态精准批注与显式启动入口。

当前已完成 Phase 0 和 **Phase 1**。Rust 核心支持资产入库、检索、归档分享和项目物理复制。下一项 P2-1 将监听外部项目清单，同步阶段成果。

## 本地启动

准备 Rustup（`rust-toolchain.toml` 锁定 Rust `1.93.1`、`clippy`、`rustfmt`）、Node.js 24、`pnpm@10.28.2` 与 `just`：

```sh
just setup
just dev
```

Vite 开发工作台默认运行在 `http://127.0.0.1:4261`。运行 `just serve` 可构建前端并启动内嵌工作台（默认 `http://127.0.0.1:4260`），提供：
- `GET /api/health`：服务状态与版本号
- `GET /schemas/asset.schema.json`：标准资产包清单 JSON Schema
- `GET /schemas/zornu.schema.json`：外部项目索引与阶段看板 `zornu.json` JSON Schema

## 资产包入库与迁移

`AssetStore::open_in` 接受库目录。`register` 在临时目录检查 `asset.json`、`AGENT_GUIDE.md`、`previews/` 和声明的文件摘要，并扫描即将入库的内容。成功后，完整包保存在 `store/<id>/<version>/`，可通过 `db::search` 检索。相同版本和内容可重复导入，有冲突的版本会保留已有内容。

`export_archive` 将主资产和源库中可用的传递依赖写入新的 `.zornu.zip`。根目录的 `bundle.json` 列出版本与摘要，文件位于 `packages/<id>/<version>/`。目录摘要按 UTF-8 相对路径排序，包含空目录、文件路径和每个文件的 BLAKE3，由实际字节计算。导出和导入保留清单原文。

`import_archive` 接受归档路径和宿主已探测的运行时版本表（如 `node → 22.0.0`）。返回值列出已导入的版本、缺少的资产、未满足的运行时要求及待配置的凭据服务名。归档处理中只读取配置状态。单份元数据上限为 16 MiB，归档上限为 100,000 个条目及 256 GiB 解压内容。[依赖锁 Schema](schemas/dependencies.schema.json) · [分享包 Schema](schemas/bundle.schema.json)

## 项目选片与复制

`AssetStore::stage_asset` 和 `unstage_asset` 在已有 `zornu.json` 的项目中增删待复制记录，同时更新 SQLite。确认项目相对目录后，`checkout_asset` 优先使用写时复制，将完整资产包复制为可编辑的项目副本，登记 `copied_to` 和与入库一致的 `source_hash`。未挂单的资产也可直接复制到新目录或空目录。

`refresh_project_assets` 返回每份副本的工作摘要和 `clean`、`modified`、`missing` 状态。覆盖已修改的登记副本需要显式传入 `force_overwrite`。要将修改带到其他项目，更新副本清单的版本和载荷摘要后，调用 `register` 将它登记为新版本。

## 契约与质量门禁

```sh
just gen-types
just check
just test
just release
```

- `just gen-types` 从 `crates/zornu-types` 生成资产清单、项目清单、依赖锁及分享包的 JSON Schema，以及 `ui/src/types/generated/index.ts`。
- `just check`：执行 Rust 格式、编译、严格反冗余 Clippy、契约零漂移检查及前端 TypeScript / ESLint 检查。
- `just test` 验证文档清单和批注契约、生成目录写保护，以及临时数据库中的资产写入回滚、混合检索与 WAL 并发读写。
- `just test-redteam` 运行生成目录写保护和资产包导入边界回归。`just test` 也覆盖跨库往返、缺项报告与失败回滚。
- `just bench-search` 在临时数据库写入 10,000 个资产，用 release 构建测量关键词和分面组合查询。每组热查 100 次，输出中位数、P95 和最大耗时，单次耗时须低于 5 毫秒。
- `just release`：通过全部检查与测试后构建单二进制发布程序 `target/release/zornu`（Windows 为 `zornu.exe`），并在独立临时目录完成冒烟验证。向远端推送 `v*` 版本标签时，`.github/workflows/release.yml` 会自动构建 Windows / macOS / Linux 单文件包与 `SHA256SUMS.txt` 并发布至 GitHub Releases，供后续 `zornu update` 检测拉取。

## 工作区结构

| 目录 | 职责 |
| --- | --- |
| `crates/zornu-types` | 唯一契约源：六角色五形态资产清单、多项目阶段看板清单、多模态批注锚点与 Schema/TS 导出 |
| `crates/zornu-core` | 领域与持久化层（Phase 1–2：SQLite + FTS5、资产包存储、物理复制对账、多项目监听、批注存储与系统密钥库） |
| `crates/zornu-worker` | 隔离进程与启动监管层（Phase 2：连接器密钥隔离调用、项目显式入口启动、进程树清理与日志脱敏） |
| `crates/zornu-server`、`crates/zornu-cli` | 本机 HTTP / Range 媒体流 / SSE / 9 工具双模 MCP 服务与 `zornu` 单文件命令行入口 |
| `ui/` | React 19 + TypeScript 5.7 + Vite 6 + Tailwind CSS v4 桌面三栏工作台 |
| `skills/`、`.agents/skills/` | 交付创作者的内置业务技能（`zornu-onboarder` / `zornu-producer`）与仓库工程研发流程 |

完整设计见[产品设计文档](docs/zornu需求文档.md)、[工程架构与开发计划](docs/zornu开发文档.md)与[交互原型](docs/zornu原型设计.html)。仓库研发规范见 [AGENTS.md](AGENTS.md)。
