# ZORNU 仓库导航

ZORNU 是本地优先的数字创作资产工作台。以自包含资产包供视频与游戏工程复用，Web 和 Agent 共享同一份数据契约。

## 规格入口

| 改动涉及 | 先读 |
| --- | --- |
| 创作流程、资产包、阶段看板与批注、验收 R1–R10 | `docs/zornu需求文档.md` 第 2、4、7、8、10 节（37、111、235、254、327 行） |
| 技术选型、模块职责与目录约定 | `docs/zornu开发文档.md` 第 1–2 节（10–131 行） |
| SQLite 表与连接、资产/项目/批注契约 | 开发文档第 3–4 节（132–337 行） |
| 物理复制、项目监听、密钥隔离、MCP 九工具、自更新 | 开发文档第 5 节（338–387 行） |
| 前端工作台、交互原型、内置业务 Skills | 开发文档第 6–7 节（388–446 行）、`docs/zornu原型设计.html` |
| 研发约束、拓扑阶段计划与测试门禁 | 开发文档第 8–10 节（447 行起） |

新增或修改协议字段前，先核对需求文档与开发文档对应章节。

## 工作区

- `crates/zornu-types` 是清单与公共类型的唯一来源。`schemas/` 和 `ui/src/types/generated/` 由其派生。
- `crates/zornu-core` 管领域与持久化，`zornu-worker` 管执行，`zornu-server` 管传输，`zornu-cli` 提供 `zornu` 二进制。
- `ui/` 是浏览器工作台。`skills/` 存放交付创作者的业务技能，`.agents/skills/` 存放仓库研发流程。
- 动手前读取最近的 `crates/AGENTS.md`、`ui/AGENTS.md` 或 `skills/AGENTS.md`，按第 9 节的阶段依赖推进。

## 信任边界与工程约束

- 在资产导入、CLI/REST/MCP 请求、手改工程清单、外部工具与服务响应这四处解析外部数据。进入类型系统后直接使用已有不变量，禁止在内部重复校验。
- 内部枚举显式覆盖各分支。错误沿调用栈上抛到边界处理，禁止以默认值或静默重试掩盖失败。
- 优先具体实现。避免建立仅有一个实现的工厂或 Trait、纯透传函数和为假想状态准备的分支。
- 测试对准真实边界和业务分歧，避免在下游重复排列相同非法输入。
- 密钥仅经系统密钥库与隔离进程内存传递。数据库、日志、分享包和 MCP 输出均须脱敏。
- 资产使用采用物理拷贝（优先 CoW `reflink`）至外部项目自有目录并记录 `source_hash` 对账；项目媒体流服务须规范化路径严防目录逃逸，外部 `entries` 命令严禁自动执行。
- 自动生成文件统一用 `just gen-types` 更新。

## 研发流程

| 触发条件 | 仓库 Skill |
| --- | --- |
| 更改清单、枚举或接口类型 | `.agents/skills/contract-sync/SKILL.md` |
| 大块核心代码合入后审查冗余 | `.agents/skills/debloat-review/SKILL.md` |
| 改动物理复制、项目沙盒、批注落盘、进程监管、密钥或日志 | `.agents/skills/platform-sandbox-verify/SKILL.md` |
| 制作内置种子资产或运行跨项目集成联调 | `.agents/skills/seed-asset-packaging/SKILL.md` |
| 分支切分、原子提交、版本升级或自动发布 Release | `.agents/skills/git-workflow/SKILL.md` |

## 常用命令

| 命令 | 作用 |
| --- | --- |
| `just setup` / `just dev` | 安装锁定的前端依赖 / 启动 Vite |
| `just gen-types` | 从 Rust 刷新资产、项目、依赖锁和分享包 Schema 与 TS 声明 |
| `just check` / `just test` | 格式、编译、Clippy、契约漂移、TS/ESLint / 工作区测试 |
| `just test-redteam` | 运行当前已实现的写入边界回归 |
| `just serve` / `just build-single` | 启动内嵌工作台 / 构建单文件发布程序 |
| `just release` | 通过门禁并生成发布构建 |

`CLAUDE.md` 是本文件的镜像，修改时保持二者逐字一致。
