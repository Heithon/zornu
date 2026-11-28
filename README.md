# ZORNU

ZORNU 是面向创作者与 Agent 的本地优先数字创作资产库与多项目阶段成果审阅工作台。ZORNU 提供自包含标准资产（含作为 `template` 提供的多资产工作流方案），并通过索引外部项目目录中的 `zornu.json` 提供阶段性成果看板、多模态精准批注与显式启动入口。

Phase 2 提供本机项目监听、阶段推送、批注存储、受控执行、双传输 MCP 和自更新；Phase 3 提供随产品交付的创作者业务技能 `skills/zornu-onboarder`（3D/音视频/代码密钥剥离探针、标准打包与项目内修改回流）与 `skills/zornu-producer`（渐进式检索、物理复制、主动阶段交片与多模态精准批注返工）。Phase 4 交付桌面级三栏工作台（视觉与布局与 `docs/zornu原型设计.html` 一致）：资产库 9 维级联筛选、5 档密度网格/高密列表、资产检视（`.glb` 实时视口、预览图、规格与 `AGENT_GUIDE.md`）、多项目待复制挂单；项目阶段看板、圆点时间轴与 SSE 非打断推送；图片/视频逐帧 2D 矢量批注与 `OffscreenCanvas` 双图落盘、音频波形区间、3D BVH 表面打点、Web Demo 内嵌试玩与抓拍标注，以及结构化修改指令导出。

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

本机工作台可通过 `GET /api/assets/{uid}/archive` 下载归档。向 `POST /api/assets/import` 提交 `{"archive_path":"本机已选归档路径"}` 或通过携带 `X-Zornu-UI: 1` 的 `POST /api/assets/import-upload` 上传 `.zornu.zip`，服务会探测宿主运行时并返回导入报告。拖入原始 `.glb`、松散 `.gltf + .bin` 多文件、`.fbx`/`.blend`、音视频或脚本文件时，工作台通过 `POST /api/onboarding/probe`、`POST /api/onboarding/{session}/reorient`、`POST /api/onboarding/{session}/commit` 与 `DELETE /api/onboarding/{session}` 执行内存级密钥扫描剥离（明文零落盘）、缓存网格四视图旋转确认、现有凭据服务无损复用与同义标签归并入库。

## 项目选片与复制

`AssetStore::stage_asset` 和 `unstage_asset` 在已有 `zornu.json` 的项目中增删待复制记录，同时更新 SQLite。确认项目相对目录后，`checkout_asset` 优先使用写时复制，将完整资产包复制为可编辑的项目副本，登记 `copied_to` 和与入库一致的 `source_hash`。未挂单的资产也可直接复制到新目录或空目录。

`refresh_project_assets` 返回每份副本的工作摘要和 `clean`、`modified`、`missing` 状态。覆盖已修改的登记副本需要显式传入 `force_overwrite`。要将修改带到其他项目，更新副本清单的版本和载荷摘要后，调用 `register` 将它登记为新版本。

## CLI 与 MCP

命令行、stdio 和本机 HTTP 使用同一个 `ZORNU_HOME`（默认 `~/.zornu`）。`zornu serve --port 0` 会选择空闲端口，并向标准错误输出 `ZORNU http://127.0.0.1:<port>`。Agent 可启动 `zornu mcp` 使用 stdio，或连接正在运行的工作台的 `/mcp`。已启动的工作台接收阶段与凭据提示事件，关闭工作台后 CLI 和 stdio 仍可直接操作本地项目。

```sh
zornu register ./storyboard-package
zornu search "短片" --role template
zornu inspect storyboard@1.0.0 --level L2
zornu project ./film --project-type video --name "短片"
zornu checkout storyboard@1.0.0 --project-dir ./film --dest-rel-path assets/storyboard
zornu push ./film --title "第一镜" --summary "初版构图" --items @items.json
zornu feedback ./film
```

`items.json` 是交付物数组，例如 `[{"kind":"image","id":"frame","title":"关键帧","path":"renders/frame.png"}]`。Agent 通过 `tools/list` 读取九项工具的参数 Schema。凭据由 `zornu_connector_call` 的 `cred_define` 定义，由 `cred_prompt` 发起录入。填写链接五分钟内有效，工作台关闭时会打开临时回环页。输入密钥前，页面会显示验证请求的接收主机、完整地址和发送字段。未配置验证时，页面会说明凭据仅保存到本机系统密钥库。

### 阶段成果、批注与执行

- 订阅 `GET /api/events` 接收 `checkpoint_pushed`、`project_updated`、`feedback_changed` 和 `project_index_error`（断线重连后前端自动重拉项目与批注快照对齐最新节点）。每条项目事件均带 `type`。读取历史节点时，只有与当前未读 ID 匹配的确认操作才会清除未读标记。
- `POST /api/projects/{id}/checkpoints/{cp}/feedback` 接收 multipart 字段 `item_id`、`anchor_json`、`note`、可选 `expected_seq`（序号并发冲突时返回 `409` 以保证 `marked.png` 角标与数据库序号一致）以及成对可选的 `raw.png`、`marked.png`。返回的批注包含序号、锚点、项目相对路径及可供本机 Agent 打开的绝对路径。`mark_resolved` 作用于请求指定的项目及可选阶段。
- `GET /api/projects/{id}/files/{*rel}` 支持 HTTP Range；`GET /api/projects/{id}/media-probe/{*rel}` 按同一目录围栏原生解析 MP4/MOV（`stts + ctts`）与 WebM/Matroska（EBML `Cluster/SimpleBlock`，`ffprobe` 作兜底）的真实容器帧率、时长与逐帧显示时间戳 `frame_pts`，支撑变帧率（VFR）视频精确标帧，并在暂停画面落笔瞬间冻结当前帧像素防错帧。项目清单的 `file` 入口可打开普通文档和素材。要运行程序或脚本，请声明 `command` 入口，由用户显式启动与停止，相应本机请求携带 `X-Zornu-UI: 1` 与用户已确认的 `workspace_dir` / `entry` 快照（若期间 `zornu.json` 发生变更则返回 `409 Conflict` 拒绝执行）。
- `GET /api/assets/{uid}/preview` 提供资产包 `previews/` 主封面缩略图，`GET /api/assets/{uid}/files/{*rel}` 以同一目录围栏与 Range 处理只读提供预览图与 `.glb` 等载荷，`POST /api/assets/stats` 直接由 SQLite 索引返回无上限角色与 9 维分面计数。
- `GET /api/credentials/providers` 返回 `[CredentialDefinition, CredentialStatus]` 列表（不读取密钥库）；携带 `X-Zornu-UI: 1` 的 `POST /api/credentials/providers` 与 `POST /api/credentials/providers/{provider}/prompt` 供工作台登记服务并发起本机录入，表单经 SSE `credential_prompt` 显示。
- 连接器从标准输入读取参数 JSON，通过 `auth.env_map` 指定的 `ZORNU_CRED_*` 变量使用密钥，将产物写入 `ZORNU_OUTPUT_PATH`。ZORNU 在项目目标目录中通过无覆盖重命名发布产物。项目根的 `.zornu`、`zornu.json` 及任意层级的 `.git` 均受保护。
- `zornu update --check` 比较版本，`zornu update` 校验发布包的 SHA-256 后应用升级。在 `ZORNU_HOME/config.toml` 中设置 `check_updates = false` 可关闭启动与页面加载时的自动检查（`GET /api/update` 遵循该开关，仅携带 `X-Zornu-UI: 1` 的手动检查 `POST /api/update/check` 发起实时请求）。正常检查结果缓存 12 小时。通过工作台成功升级后，服务会持续报告「已更新待重启」，重启后显示实际运行的新版本。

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
- `just test-redteam` 覆盖生成目录写保护、资产包与项目文件边界、批注恢复、进程树清理和凭据脱敏。系统密钥库测试使用隔离的临时条目并在结束时清理。
- `just bench-search` 在临时数据库写入 10,000 个资产，用 release 构建测量关键词和分面组合查询。每组热查 100 次，输出中位数、P95 和最大耗时，单次耗时须低于 5 毫秒。
- `just release` 构建内嵌网页的单文件程序（Windows 为 `zornu.exe`），在独立临时数据目录检查大小低于 15 MB，并以真实进程验证 CLI、stdio、HTTP 和 SSE。版本标签触发的工作流生成 Windows、macOS 两种架构和 Linux 的归档及 `SHA256SUMS.txt`。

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
