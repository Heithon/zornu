---
name: git-workflow
description: >-
  在 ZORNU 仓库创建或切换分支、执行原子提交、合并功能分支、升级语义化版本号或创建 GitHub Release 发布版本时使用，规范 Agent 开发过程中的分支切分、版本管理与自动发版闭环。
---

# Git 分支、版本管理与自动 Release 规范（Git Workflow）

采用**稳定主干（`main`）+ 短生命周期拓扑分支 + Tag 触发 GitHub Release 自动构建**工作流，使提交历史、版本发布与客户端自更新机制无缝衔接。

## 1. 分支模型

- **`main`（稳定主干）**：始终保持编译、静态检查与测试全绿（`just check` + `just test`）。不在 `main` 上直接堆叠未验证的半成品提交。
- **任务与特性分支**：从最新 `main` 切出，粒度对齐开发计划中的单个任务节点或独立模块，完成后及时合入 `main` 并删除本地临时分支：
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

## 3. 版本号演进与自动创建 GitHub Release 流程

### 3.1 `0.x` 开发阶段版本映射（SemVer）
- `v0.1.0`：Phase 0 基线（产品与架构规范、Monorepo 门禁、同源契约管线、三栏工作台脚手架与自动发版流水线）
- `v0.2.0`：Phase 1 完成（核心强类型契约、SQLite WAL + FTS5 检索引擎、资产存储与物理复制对账）
- `v0.3.0`：Phase 2 完成（多项目监听、防逃逸媒体 Range 流、多模态批注落盘、系统密钥隔离、9 工具 MCP 与自更新器）
- `v0.4.0`：Phase 3–4 完成（内置 `zornu-onboarder` / `zornu-producer` 技能与多模态精准批注桌面工作台）
- `v0.5.0` / `v1.0.0-rc.1`：Phase 5 完成（种子资产与工作流模板封装、双项目 R1–R10 全链路验收与正式版发布）
- 阶段内增量修复或小特性递增修订号（`v0.1.1`、`v0.2.1`），预发布版加 `-alpha.N` 或 `-rc.N` 后缀。

### 3.2 Agent 创建 Release 标准步骤（供客户端自更新拉取）
当用户要求发布新版本（`vX.Y.Z`）时，严格按以下 4 步执行：
1. **同步升级双端版本号**
   - 修改根 `Cargo.toml` 的 `[workspace.package] version = "X.Y.Z"` 与 `ui/package.json` 的 `"version": "X.Y.Z"`（`.github/workflows/release.yml` 会强制校验 Tag 去除 `v` 前缀后与这两处严格相等，不一致会直接阻断发版）。
2. **执行全量本地门禁**
   - 运行 `just check`、`just test` 与 `just build-single`（自动同步 `Cargo.lock` 并确认单文件构建通过）。
3. **提交版本变更并创建附注标签**
   - 确保当前位于干净的 `main` 分支，提交：`git commit -m "chore(repo): release vX.Y.Z"`；
   - 创建附注标签：`git tag -a vX.Y.Z -m "Release vX.Y.Z: <本版里程碑与核心变更摘要>"`。
4. **推送标签触发 GitHub Actions 自动发布 Release**
   - 显式推送主干与该版本标签：`git push origin main` 与 `git push origin vX.Y.Z`（严禁使用 `git push --tags` 盲推全部本地标签）。
   - 远端 `.github/workflows/release.yml` 监听到 `v*` 标签后，会自动在云端构建 Windows (`x86_64-pc-windows-msvc.zip`)、macOS (`aarch64-apple-darwin.tar.gz` / `x86_64-apple-darwin.tar.gz`)、Linux (`x86_64-unknown-linux-gnu.tar.gz`) 四份单二进制包及 `SHA256SUMS.txt`，并自动创建供 `zornu update` 拉取的 GitHub Release。
   - 若本机已安装并登录 `gh` CLI，可执行 `gh run list --workflow=release.yml -L 1` 或 `gh release view vX.Y.Z` 核验构建结果，并按需通过 `gh release edit vX.Y.Z --notes ...` 补充中文更新说明。

## 4. 远端同步与历史安全红线

- **按指令推送远端**：仅在用户明确要求推送或发布版本时执行 `git push`。
- **保护共享历史**：禁止在 `main` 或已推送的共享分支上执行 `git push --force`、`git reset --hard`，禁止使用 `--no-verify` 绕过检查钩子。功能分支合入 `main` 优先采用 Rebase 后线性合并（Fast-Forward），或通过 Squash 合并收敛琐碎的中间提交。
