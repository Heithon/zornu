---
name: git-workflow
description: >-
  在 ZORNU 仓库创建或切换分支、执行原子提交、合并功能分支、升级语义化版本号或向远端推送里程碑标签时使用，规范 Agent 开发过程中的分支切分与版本管理。
---

# Git 分支与版本管理规范（Git Workflow）

采用**稳定主干（`main`）+ 短生命周期拓扑分支 + 语义化版本标签（SemVer）**工作流，使提交历史与开发计划阶段（`P0`–`P5`）清晰对应。

## 1. 分支模型

- **`main`（稳定主干）**：始终保持编译、静态检查与测试全绿（`just check` + `just test`）。不在 `main` 上直接堆叠未验证的半成品提交。
- **任务与特性分支**：从最新 `main` 切出，粒度对齐开发计划中的单个任务节点或独立模块，完成后及时合并回 `main` 并清理本地分支：
  - `feat/<task-or-topic>`：新功能或阶段节点（如 `feat/p1-1-boundary-types`、`feat/p1-2-sqlite-fts5`、`feat/checkpoint-board`）
  - `fix/<topic>`：缺陷与边界问题修复（如 `fix/media-range-bounds`、`fix/svg-overlay-coords`）
  - `refactor/<topic>`：内部结构清理与反膨胀重构
  - `docs/<topic>` / `chore/<topic>` / `ci/<topic>`：文档、构建脚本或流水线维护
- **多 Agent 并行开发**：并行推进互不依赖的模块（如 Phase 3 业务 Skills 与 Phase 4 前端工作台）时，各自使用独立分支或 `git worktree`，合入 `main` 前先基于最新 `main` 变基并重跑检查。

## 2. 原子提交与提交前门禁

1. **检查暂存边界**
   - 提交前执行 `git status` 与 `git diff --staged` 核对变更文件。
   - 严禁暂存 `.tmp/`、`target/`、`ui/node_modules/`、`ui/dist/`、`.zornu/`、临时调试产物或任何明文密钥。
2. **保持契约与镜像同提交闭环**
   - 修改 `crates/zornu-types` 时，必须在同一提交内包含 `just gen-types` 刷新的 `schemas/` 与 `ui/src/types/generated/`。
   - 修改 `AGENTS.md` 时，必须在同一提交内同步逐字一致的 `CLAUDE.md`。
3. **运行提交前验证**
   - 代码、契约或配置改动提交前必须通过 `just check` 与 `just test`（涉及物理复制、目录围栏、进程监管或日志脱敏时含 `just test-redteam`）。
4. **提交说明格式（Conventional Commits）**
   - 标题行：`<type>(<scope>): <简明摘要>`
   - `type`：`feat` | `fix` | `refactor` | `perf` | `test` | `docs` | `build` | `ci` | `chore`
   - `scope`：`types` | `core` | `worker` | `server` | `cli` | `ui` | `skills` | `docs` | `repo`
   - 涉及开发计划任务时，可在正文末尾标注 `Refs: P1-2` 等节点编号以便追溯。

## 3. 版本号演进与里程碑标签（SemVer）

- **版本号同源维护**：根 `Cargo.toml`（`[workspace.package] version`）与 `ui/package.json`（`version`）保持一致；升级版本号时同步刷新 `Cargo.lock` 并在同一 `chore(repo): release vX.Y.Z` 提交中落盘。
- **`0.x` 开发阶段版本映射**：
  - `v0.1.0`：Phase 0 基线（产品与架构规范、Monorepo 门禁、同源契约管线、三栏工作台脚手架与单文件内嵌验证）
  - `v0.2.0`：Phase 1 完成（核心强类型契约、SQLite WAL + FTS5 检索引擎、资产存储与物理复制对账）
  - `v0.3.0`：Phase 2 完成（多项目监听、防逃逸媒体 Range 流、多模态批注落盘、系统密钥隔离与 9 工具 MCP 服务）
  - `v0.4.0`：Phase 3–4 完成（内置 `zornu-onboarder` / `zornu-producer` 技能与多模态精准批注桌面工作台）
  - `v0.5.0` / `v1.0.0-rc.1`：Phase 5 完成（种子资产与工作流模板封装、双项目 R1–R10 全链路验收与三端单二进制构建）
  - 阶段内增量修复或小特性递增修订号（`v0.1.1`、`v0.2.1`）。
- **打标要求**：仅在 `main` 分支通过 `just release` 全量门禁后创建附注标签：`git tag -a vX.Y.Z -m "Release vX.Y.Z: <里程碑摘要>"`。

## 4. 远端同步与历史安全红线

- **按指令推送远端**：仅在用户明确要求推送或发布时执行 `git push`；推送标签时显式指定标签名（`git push origin vX.Y.Z`），不使用 `git push --tags` 批量盲推。
- **保护共享历史**：禁止在 `main` 或已推送的共享分支上执行 `git push --force`、`git reset --hard`，禁止使用 `--no-verify` 绕过检查钩子。功能分支合入 `main` 优先采用 Rebase 后线性合并，或通过 Squash 合并收敛琐碎的中间调试提交。
