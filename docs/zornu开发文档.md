# ZORNU 工程架构与开发实施计划

**版本**：1.0  
**对应产品文档**：《ZORNU 产品设计文档》  
**更新日期**：2026年11月25日  
**文档定位**：面向 Coding Agent 与研发工程师的直接施工蓝图（含技术选型论证、仓库结构、数据库 DDL、核心协议、子系统实现细则、Agentic Engineering 约束体系与拓扑开发计划）

---

## 1. 工程目标、刚性红线与关键技术选型

本计划旨在以最小工程复杂度交付一套**单二进制分发、零外部数据库依赖、跨平台（Windows / macOS / Linux）一致**的本地优先（Local-First）数字创作资产库与多项目阶段成果审阅工作台。

### 1.1 量化性能与安全指标（SLA）

| 指标维度 | 刚性验收红线 | 技术保障手段 |
| :--- | :--- | :--- |
| **分发包体积** | CLI + Web 内嵌单文件 $< 15\text{ MB}$ | Rust Release LTO + `opt-level = "s"` + `rust-embed` 静态内嵌 + 浏览器原生 Canvas 合成替代服务端字体光栅化 |
| **空闲常驻内存** | 后台守护进程空闲内存占用 $< 30\text{ MB}$ | Rust 无 GC 内存模型 + 按需拉起外部子进程 |
| **检索与同步延迟** | $10,000$ 资产混合检索 $< 5\text{ ms}$；外部更新 `zornu.json` 至前端看板刷新 $< 300\text{ ms}$ | SQLite WAL + FTS5 (`trigram`) + `notify` 防抖文件监听 + SSE 实时广播 |
| **大文件拷贝与校验** | 同卷大资产复制支持零拷贝克隆；哈希校验吞吐 $> 2\text{ GB/s}$ | `reflink-copy` 写时复制优先 + `blake3` 多核并行与 SIMD 加速 |
| **3D 与逐帧批注响应** | 百万三角面 `.glb` 表面部件射线拾取 $< 1\text{ ms}$；视频逐帧步进与涂鸦稳定 $60\text{ fps}$ | `three-mesh-bvh` 空间加速树 + 归一化 SVG 矢量叠加层 + HTTP `206 Range` 本地流 |
| **子进程清理率** | 连接器调用取消或托管项目入口停止时，子孙进程清理率 $100\%$ | Windows Job Objects (`KILL_ON_JOB_CLOSE`) + Unix 独立进程组 (`PGID`) |
| **目录与执行安全** | 项目媒体服务零目录逃逸；`zornu.json` 外部命令零自动执行；密钥明文泄漏次数 $= 0$ | `dunce::canonicalize` 根目录前缀沙盒 + 仅限本地 UI 显式触发入口 + OS `keyring` 与流式脱敏 |

### 1.2 核心技术栈锁定清单

* **后端与命令行内核**：Rust Edition 2024（`tokio` 异步运行时、`axum` 0.8 Web/SSE/Range 框架、`rusqlite` `bundled`、`clap` v4、`blake3`、`reflink-copy` 写时复制拷贝、`dunce` 跨平台路径规范化、`keyring` 系统密钥库、`notify` + `notify-debouncer-mini` 多项目监听、`aho-corasick` 流式脱敏、`zeroize` 敏感内存清零、`reqwest` `rustls-tls` + `sha2` + `semver` + `self-replace` GitHub Release 检测与单二进制原地自更新）
* **前后端契约同源**：`serde` + `schemars`（生成 `asset.schema.json` 与 `zornu.schema.json`）+ `ts-rs`（编译期自动导出前端 TypeScript 严格类型定义）
* **前端工作台底座**：React 19 + TypeScript 5.7 + Vite 6 + Tailwind CSS v4 + `lucide-react`（唯一线性图标源）+ `@tanstack/react-query` v5 + `zustand`（批注画板局部交互状态）
* **多模态看板与精准批注组件栈**：
  * **图片与视频暂停帧批注**：HTML5 `<video>`（配合 `requestVideoFrameCallback` 帧级步进）+ **原生归一化 SVG 矢量交互层**（图钉、矩形框、箭头、画笔、标尺）+ **`OffscreenCanvas`**（原帧与合成标注帧双图光栅化导出 + `getImageData` 像素吸管拾色）
  * **音频波形区间批注**：`wavesurfer.js` v7 + 官方 `RegionsPlugin`（波形渲染、拖拽起止秒数框选与区间循环试听）
  * **3D 模型检视与表面部件打点**：Three.js + `@react-three/fiber` + `@react-three/drei` + **`three-mesh-bvh`**（BVH 加速表面射线求交拾取 `Mesh` 节点名与局部 `XYZ` 坐标，`<Html occlude>` 三维锚点跟随）
  * **可交互 Web Demo 试玩与抓拍**：受控 `<iframe>` / 外部窗口打开 + 浏览器标准 `navigator.mediaDevices.getDisplayMedia({ preferCurrentTab: true })` 单帧实时抓拍转入批注态
* **外置按需运行时（不打包进内核）**：`uv`（Python PEP 723 单文件解析与连接器脚本，缺失时可按需拉取至 `~/.zornu/bin/`）、`blender`（无头规格提取）、`ffmpeg`/`ffprobe`、`node`/`pnpm`

### 1.3 关键技术选型对比论证

| 技术决策点 | 备选方案对比 | 最终选定方案与核心理由 |
| :--- | :--- | :--- |
| **1. 资产供给到项目的方式** | A. NTFS Junction / Symlink 只读链接至 `.zornu/assets/`<br>B. **物理拷贝（优先 CoW `reflink`）+ `blake3` 源哈希对账** | **选 B**：Agent 在实际创作中常需直接修改拷入项目的控制器代码、Shader 或工作流脚本；物理拷贝保证项目 100% 自包含可迁移，在 APFS/ReFS/Btrfs 上由 `reflink-copy` 实现毫秒级零额外空间克隆，配合 `source_hash` 即可无感识别「未修改」与「项目内已修改（支持打包沉淀回库）」。 |
| **2. 画面涂鸦批注与合成图生成** | A. 引入 `tldraw` / `fabric.js` 重型画板库<br>B. 后端 Rust 集成 `skia` / `imageproc` + 中文字体渲染合成图<br>C. **前端归一化 SVG 矢量层 + `OffscreenCanvas` 导出双图 PNG POST 落盘** | **选 C**：方案 A 引入上兆冗余白板依赖且破坏极简 UI；方案 B 需在二进制内嵌中文字体与光栅库（膨胀 $>10\text{ MB}$，突破单文件体积红线）。方案 C 零外部依赖、支持任意缩放二次编辑，且直接利用浏览器 GPU 抗锯齿与系统字体一键导出「原帧 + 带红框 `#N` 标号合成图」交由后端原子写入 `.zornu/feedback/`。 |
| **3. 高面数 3D 表面部件坐标拾取** | A. Three.js 原生遍历三角面 `Raycaster`<br>B. **集成 `three-mesh-bvh` 构建 BVH 空间加速树** | **选 B**：角色与街景 `.glb` 常达数十万面，原生暴力求交在点击与悬停预览时会出现百毫秒卡顿；`three-mesh-bvh` 仅约 `25 KB`，可将表面求交压缩至 $< 0.2\text{ ms}$，精准返回 `Mesh` 名称、局部 `(x, y, z)` 与表面法线。 |
| **4. 外部项目跨盘媒体文件加载** | A. 通用任意路径文件读取 `/api/file?path=...`<br>B. **项目作用域路由 `/api/projects/{id}/files/{*rel}` + `dunce::canonicalize` 前缀围栏 + HTTP `Range`** | **选 B**：方案 A 存在任意本地敏感文件读取漏洞；方案 B 严格限制在用户已注册的项目目录内，通过规范化真实物理路径阻断项目内恶意符号链接越界，并借由 `206 Partial Content` 保障百兆未压缩直出视频毫秒级逐帧拖动。 |
| **5. 版本检测与单文件自更新** | A. `cargo-dist` + `axoupdater` 安装收据模式<br>B. **GitHub Releases API + `SHA256SUMS.txt` 校验 + `self-replace` 原地替换** | **选 B**：方案 A 依赖安装脚本写入本地收据，用户直接下载绿色单文件放置时无法自更新，且对 `pnpm build` + `rust-embed` 流程侵入较重；方案 B 直接拉取 `.github/workflows/release.yml` 产出的平台包并强制核对 SHA-256，借由 `self-replace` 重命名移走运行态旧句柄（兼容 Windows 文件锁），支持任意位置绿色单文件一键升级且几乎零体积开销。 |

---

## 2. 仓库结构与模块职责划分（Monorepo）

```text
zornu/
├── AGENTS.md                      # [L0 根路由宪章] 全局架构地图、信任边界红线、just 指令与研发 Skill 路由 (<120行)
├── CLAUDE.md                      # AGENTS.md 的逐字镜像，兼容多生态 Coding Agent
├── .agents/                       # [工程研发态上下文] 仅约束如何开发 ZORNU 仓库本身
│   ├── hooks.json                 # 机械拦截钩子 (防直接手改 schemas/ 与 ui/src/types/generated/)
│   └── skills/                    # 按需加载的程序化研发 SOP
│       ├── contract-sync/         # 契约同源演进 SOP (zornu-types -> JSON Schema + ts-rs 前端类型)
│       ├── debloat-review/        # 跨模型反冗余瘦身审查 SOP (剥离重复校验、假想兜底与单实现包装)
│       ├── git-workflow/          # 分支切分、原子提交门禁与里程碑版本管理 SOP
│       ├── platform-sandbox-verify/# 项目路径围栏、物理复制对账、子进程树清理与密钥脱敏红队验证 SOP
│       └── seed-asset-packaging/  # 隔离 ZORNU_HOME 封装种子资产、工作流模板与双项目冒烟验证 SOP
├── .github/workflows/             # check.yml 全栈门禁与 release.yml (v* 标签自动构建四平台包 + SHA256SUMS + GitHub Release)
├── Cargo.toml                     # Rust Workspace 根配置 (含严格反冗余 workspace.lints)
├── justfile                       # 统一原子开发与门禁指令 (just check / gen-types / dev / test-redteam / release)
├── docs/                          # 产品设计文档、本工程架构文档与高保真交互原型
├── schemas/                       # 自动导出的 asset.schema.json 与 zornu.schema.json (禁止手改)
├── crates/
│   ├── AGENTS.md                  # [L1 后端作用域规则] Rust 2024、SQLite PRAGMA、路径围栏、JobObject 与脱敏红线
│   ├── zornu-types/               # 唯一契约源：资产/项目/阶段节点/多模态批注强类型、Newtype、Schema 与 ts-rs 导出
│   ├── zornu-core/                # 核心领域与持久化层：
│   │   ├── migrations/            # SQLite 建表与迁移 SQL
│   │   ├── db.rs                  # WAL 连接管理、FTS5 + 9 维分面组合检索、标准标签同义词归并
│   │   ├── store.rs               # 自包含资产包导入导出 (.zornu.zip)、密钥静态扫描、BLAKE3 校验
│   │   ├── checkout.rs            # 资产物理复制 (reflink 优先)、zornu.json 登记与 working_hash 本地修改检测
│   │   ├── indexer.rs             # 多项目目录注册、notify 防抖监听 zornu.json 与未读阶段节点状态同步
│   │   ├── feedback.rs            # 多模态批注 CRUD、双图 PNG (.zornu/feedback/) 原子落盘与结构化反馈拼装
│   │   ├── vault.rs               # OS Keyring 密钥存取、连接性校验与本地录入一次性 nonce 管理
│   │   └── updater.rs             # GitHub Releases 静默检查、12h 缓存、SHA-256 校验与 self-replace 原地自更新
│   ├── zornu-worker/              # 隔离进程与外部启动监管层：
│   │   ├── runtime.rs             # 外部运行时探测 (uv / blender / ffmpeg / node) 与命令拼装
│   │   ├── sandbox.rs             # 连接器 (connector) 隔离环境调用、内存密钥注入与结果写入
│   │   ├── launcher.rs            # 外部项目 entries 开发服/命令的显式托管启动、运行态追踪与一键停止
│   │   ├── supervisor.rs          # Windows JobObject / Unix PGID 进程树生命周期围栏
│   │   └── scrubber.rs            # Aho-Corasick 敏感密钥字节流实时过滤器
│   ├── zornu-server/              # 传输与服务层：
│   │   ├── api/                   # REST 路由、项目沙盒 HTTP Range 媒体流、批注双图上传、本地 UI 入口触发
│   │   ├── events.rs              # SSE 实时广播总线 (阶段节点主动推送、项目文件变更、密钥录入通知)
│   │   ├── mcp.rs                 # 原生双模 MCP Server (stdio + Streamable HTTP，严格收敛 9 工具)
│   │   └── assets_embed.rs        # rust-embed 内嵌 ui/dist 静态资源
│   └── zornu-cli/                 # 单二进制入口 (zornu 命令集)
├── ui/                            # 浏览器桌面工作台
│   ├── AGENTS.md                  # [L1 前端作用域规则] 黑白基调+低饱和绛红、纯色扁平按钮、阶段看板与多模态批注规范
│   └── src/
│       ├── types/generated/       # ts-rs 自动生成契约（禁止手改）
│       ├── api/                   # REST 封装、双图 Multipart/Blob 上传与 SSE 实时监听器
│       ├── components/
│       │   ├── shell/             # WorkbenchShell、Sidebar(含多项目导航)、StageHeader、SpotlightPalette、Toast
│       │   ├── assets/            # MultiDimFilterBar、AssetGrid、AssetDenseTable、AssetInspector
│       │   ├── board/             # CheckpointBoard(上半区多格交付物看板)、CheckpointTimelineRail(右栏圆点时间轴)
│       │   ├── annotator/         # StudioStage、VectorOverlay2D(框/箭/笔/钉/尺/拾色)、WaveformRegionStage、MeshPinStage3D
│       │   └── modals/            # ImportSheet、KeyringDialog、FeedbackBundleDialog
│       └── pages/                 # AssetsWorkspace、ProjectWorkspace
└── skills/                        # [产品交付态内置业务 Skills] 随二进制释放供创作者 Agent 使用
    ├── AGENTS.md                  # [L1 隔离守卫] 声明与 .agents/skills/ 职责物理隔离及 PEP 723 脚本规范
    ├── zornu-onboarder/           # 资产入库规格提取、标尺四视图、密钥剥离与项目修改资产沉淀入库 Skill
    │   ├── SKILL.md
    │   └── probes/                # probe_3d_blender.py / probe_media.py / inspect_code_ast.py
    └── zornu-producer/            # 检索工作流模板、物理复制资产、主动推送阶段成果与消费多模态批注 Skill
        └── SKILL.md
```

### 2.1 全局数据目录（`~/.zornu/`）与外部项目本地目录约定

```text
~/.zornu/                          # 全局资产池与索引库（支持 ZORNU_HOME 环境变量重定向）
├── config.toml                    # 监听端口、外部工具路径 (Blender/FFmpeg/Editor)、UI 偏好
├── zornu.db                       # SQLite 主数据库 (资产池 + 标准标签词表 + 多项目路径索引 + 批注索引)
├── bin/                           # 按需拉取的辅助单文件运行时 (如 uv)
├── store/<asset_id>/<version>/    # 不可变自包含标准资产包 (asset.json, AGENT_GUIDE.md, files/, previews/)
└── tmp/                           # 连接器隔离调用与入库规格解析临时工作目录 (自动清理)

<external_project_dir>/            # 用户任意磁盘位置的视频或游戏工程目录（完全自包含）
├── zornu.json                     # 项目索引清单：已复制资产记录、可运行入口 entries、阶段成果节点 checkpoints
├── assets/ | src/ | renders/ ...  # Agent 物理检出并自由修改的资产拷贝及业务代码/渲染产物
└── .zornu/feedback/<cp_id>/       # 工作台自动落盘的原帧快照与带编号红框合成标注图 (供多模态 Agent 直读)
```

---

## 3. 数据库完整建表规范（SQLite DDL）

每个连接启用 WAL、`synchronous=NORMAL`、外键和 5000 毫秒忙等待，页缓存按需使用，上限为 8 MiB。建库及升级受进程间文件锁保护。下列为 v1 基础表，v2 增量迁移添加项目副本的 `working_hash`、阶段内批注序号唯一索引、已提交事件表 `project_events` 与双图恢复表 `feedback_writes`。[基础迁移](../crates/zornu-core/migrations/0001_init.sql) · [Phase 2 迁移](../crates/zornu-core/migrations/0002_projects.sql)

```sql
-- 1. 资产主表（六角色 x 五形态统一存储，工作流作为 role = 'template'、AI 技能规范作为 role = 'skill' 入库）
CREATE TABLE IF NOT EXISTS assets (
    search_id       INTEGER PRIMARY KEY,               -- 与 FTS5 共享的稳定行号
    uid             TEXT NOT NULL UNIQUE,              -- "{id}@{version}"
    id              TEXT NOT NULL,                     -- 语义 ID, 如 "tmpl-rain-chase-workflow"
    version         TEXT NOT NULL,                     -- SemVer, 如 "1.0.0"
    name            TEXT NOT NULL,
    role            TEXT NOT NULL CHECK (role IN ('material', 'template', 'skill', 'generator', 'controller', 'tool')),
    form            TEXT NOT NULL CHECK (form IN ('solid', 'kit', 'blueprint', 'preset', 'connector')),
    modality        TEXT NOT NULL CHECK (modality IN ('3d', '2d', 'audio', 'video', 'code', 'doc')),
    category        TEXT NOT NULL CHECK (category IN ('角色与物体', '环境与材质', '动作与表演', '镜头与视觉', '声音与文字', '制作与工具')),
    summary         TEXT NOT NULL,
    manifest_json   TEXT NOT NULL,                     -- 完整 asset.json 原文
    storage_path    TEXT NOT NULL,                     -- 相对 ~/.zornu/store/ 路径
    content_hash    TEXT NOT NULL,                     -- 包内文件聚合 BLAKE3
    parent_uid      TEXT,                              -- preset 关联的父资产或派生来源 "{id}@{version}"
    auth_provider   TEXT,                              -- connector 依赖的系统密钥服务标识
    created_at      INTEGER NOT NULL,
    UNIQUE(id, version)
);
CREATE INDEX idx_assets_filter ON assets(role, form, category, modality);
CREATE INDEX idx_assets_role ON assets(role);           -- 单角色查询可按行号直接分页

-- 2. 标准分面标签词表与多对多关联表
CREATE TABLE IF NOT EXISTS controlled_tags (
    tag             TEXT PRIMARY KEY,                  -- 强制 "{facet}:{value}", 如 "题材:交通载具"
    facet           TEXT NOT NULL CHECK (facet IN ('题材', '风格', '氛围', '特性')),
    usage_count     INTEGER NOT NULL DEFAULT 0,
    is_builtin      INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS asset_tags (
    asset_uid       TEXT NOT NULL REFERENCES assets(uid) ON DELETE CASCADE,
    tag             TEXT NOT NULL REFERENCES controlled_tags(tag) ON DELETE CASCADE,
    PRIMARY KEY (asset_uid, tag)
);
CREATE INDEX idx_asset_tags_tag ON asset_tags(tag, asset_uid);
CREATE TABLE tag_aliases (alias TEXT PRIMARY KEY, tag TEXT NOT NULL REFERENCES controlled_tags(tag) ON DELETE CASCADE);
-- 3. FTS5 的 short_text 在相邻字符间插入空格，使一、二字也能生成 trigram。
CREATE VIRTUAL TABLE IF NOT EXISTS assets_fts USING fts5(
    uid UNINDEXED, id,
    name,
    summary,
    tags_text, short_text,
    tokenize = 'trigram'
);

-- 4. 本地多项目索引注册表（监听外部项目目录中的 zornu.json）
CREATE TABLE IF NOT EXISTS projects (
    id                   TEXT PRIMARY KEY,             -- 项目稳定 ID, 如 "proj_rain_robot_film"
    name                 TEXT NOT NULL,
    project_type         TEXT NOT NULL CHECK (project_type IN ('video', 'game', 'hybrid')),
    workspace_dir        TEXT NOT NULL UNIQUE,         -- 规范化后的本地项目根绝对路径
    dir_status           TEXT NOT NULL DEFAULT 'online' CHECK (dir_status IN ('online', 'missing')),
    manifest_json        TEXT NOT NULL,                -- 最近一次成功解析的完整 zornu.json 快照
    unread_checkpoint_id TEXT,                         -- Agent 主动推送但前端尚未切入阅读的最新节点 ID
    updated_at           INTEGER NOT NULL
);

-- 5. 项目关联资产追踪表（统一追踪工作台待复制选片与已物理复制资产的对账状态）
CREATE TABLE IF NOT EXISTS project_assets (
    project_id      TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE ON UPDATE CASCADE,
    asset_uid       TEXT NOT NULL,                     -- "{id}@{version}"
    copied_to       TEXT NOT NULL DEFAULT '',          -- pending 时为空串 ''，copied 时为项目内相对路径如 "scripts/vehicle/"
    state           TEXT NOT NULL CHECK (state IN ('pending', 'copied')),
    source_hash     TEXT,                              -- copied 瞬间的目录聚合 BLAKE3
    drift_status    TEXT CHECK (drift_status IN ('clean', 'modified', 'missing')),
    note            TEXT,
    updated_at      INTEGER NOT NULL,
    PRIMARY KEY (project_id, asset_uid, copied_to)
);
CREATE INDEX idx_project_assets_uid ON project_assets(asset_uid, project_id);

-- 6. 多模态精准批注表（与 <workspace_dir>/.zornu/feedback/ 双图文件联动）
CREATE TABLE IF NOT EXISTS feedback_notes (
    id                  TEXT PRIMARY KEY,              -- "ann_<ulid>"
    project_id          TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE ON UPDATE CASCADE,
    checkpoint_id       TEXT NOT NULL,                 -- 归属阶段节点 ID, 如 "cp_04"
    item_id             TEXT NOT NULL,                 -- 归属交付物 ID, 如 "it_vid" / "it_kf2"
    seq_num             INTEGER NOT NULL,              -- 节点内递增标号 #1, #2, #3...
    anchor_json         TEXT NOT NULL,                 -- 强类型 FeedbackAnchor 序列化 JSON (坐标/帧号/时间段/色值/Mesh+XYZ)
    raw_snapshot_rel    TEXT,                          -- 原图或原视频暂停帧相对路径 (.zornu/feedback/...)
    marked_snapshot_rel TEXT,                          -- 带编号红框合成图相对路径 (.zornu/feedback/...)
    note                TEXT NOT NULL DEFAULT '',      -- 用户针对该标记填写的修改要求
    status              TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'resolved')),
    created_at          INTEGER NOT NULL
);
CREATE INDEX idx_feedback_cp ON feedback_notes(project_id, checkpoint_id, seq_num);

-- 7. 外部服务 API 密钥配置表（严禁存储任何密钥明文！实际密钥仅存系统密钥库）
CREATE TABLE IF NOT EXISTS credential_providers (
    provider        TEXT PRIMARY KEY,                  -- 如 "elevenlabs", "suno"
    display_name    TEXT NOT NULL,
    fields_schema   TEXT NOT NULL,
    handshake_spec  TEXT,
    status          TEXT NOT NULL DEFAULT 'unconfigured' CHECK (status IN ('unconfigured', 'configured', 'verified', 'invalid')),
    last_checked_at INTEGER
);
```

---

## 4. 核心协议规范（`asset.json`、`zornu.json` 与多模态批注契约）

所有协议均在 `crates/zornu-types` 中定义，由 `just gen-types` 单向导出 JSON Schema 与前端 TS 声明。资产、项目与阶段节点标识禁止空白及前导或尾随点，资产引用采用 `id@SemVer`，标签由题材、风格、氛围或特性加英文冒号和标签值组成。包内文件、项目文件和复制目标使用相对路径，读取时接受 Windows 分隔符并折叠冗余 `.` 段与重复分隔符，写出时统一使用 `/` 且保留目录末尾分隔符。

### 4.1 资产清单规范（`asset.json`）

静态素材、工作流 `template`、组件包、蓝图及本地代码资产由 Agent 物理复制到项目后按 `AGENT_GUIDE.md` 自由使用；云端连接器 `connector` 按需声明调用参数与 `auth` 密钥映射供 MCP 调用：

```json
{
  "$schema": "https://zornu.local/schemas/asset.schema.json",
  "id": "conn-synth-music",
  "version": "1.0.0",
  "name": "电子合成配乐连接器",
  "role": "generator",
  "form": "connector",
  "modality": "audio",
  "category": "声音与文字",
  "tags": ["题材:城市", "风格:赛博朋克", "氛围:雨夜", "特性:无缝循环"],
  "summary": "调用云端音乐接口生成配乐并自动响度归一化至 -14 LUFS，密钥由系统密钥库隔离注入。",
  "spatial_profile": null,
  "requirements": { "runtimes": ["uv>=0.5", "ffmpeg>=6.0"], "env_os": ["windows", "macos", "linux"] },
  "auth": { "provider": "suno", "env_map": { "API_KEY": "ZORNU_CRED_API_KEY" } },
  "params": {
    "bpm": { "type": "int", "default": 108, "min": 70, "max": 160, "step": 2, "unit": "BPM" },
    "duration_sec": { "type": "float", "default": 15.0, "min": 5.0, "max": 120.0, "step": 1.0, "unit": "s" }
  },
  "execution": { "driver": "uv_script", "entry": "files/fetch_music.py", "timeout_sec": 180 },
  "files": [{ "path": "files/fetch_music.py", "blake3": "9f86d081884c7d659a2feaa0c55ad015..." }]
}
```

### 4.2 本地项目索引与阶段成果清单（`zornu.json`）

清单存放于各外部项目根目录，由 `zornu_asset_checkout` 与 `zornu_project_push` 维护，也支持手工编辑。读取 v0.1.0 的 `used_assets` 时，每项按 `copied` 迁入 `assets`，保留资产引用、复制目标、源哈希和备注。保存时使用 `assets`。两种字段同时出现会返回错误，避免覆盖任一份清单。

```json
{
  "$schema": "https://zornu.local/schemas/zornu.schema.json",
  "project_id": "proj_neon_dodge",
  "name": "雨夜街头躲避 Demo",
  "project_type": "game",
  "summary": "基于 Three.js 复用双足机器人与车辆控制器的街头闪避微游戏",
  "assets": [
    {
      "state": "pending",
      "uid": "tmpl-follow-cam@1.0.0",
      "note": "用户在工作台选入，待确认跟拍视角后复制"
    },
    {
      "state": "copied",
      "uid": "mat-biped-robot@1.2.0",
      "copied_to": "public/models/robot",
      "source_hash": "4a7d1ed414474e4033ac29ccb8653d9b...",
      "note": "主角模型与侧闪骨骼动画"
    },
    {
      "state": "copied",
      "uid": "ctrl-arcade-vehicle@1.0.0",
      "copied_to": "src/physics/vehicle",
      "source_hash": "7c4a8d09ca3762af61e59520943dc264...",
      "note": "Agent 扩展了三车道随机来车调度逻辑"
    }
  ],
  "entries": [
    { "id": "dev_demo", "label": "启动试玩服", "kind": "command", "command": "pnpm dev", "url": "http://localhost:5173" },
    { "id": "main_scene", "label": "打开关卡配置", "kind": "file", "target": "src/scenes/rain_street.ts" }
  ],
  "checkpoints": [
    {
      "id": "cp_03",
      "code": "#03",
      "title": "实机闪避手感 v3 与碰撞盒可视化",
      "summary": "调优急闪阻尼，提交实时 Web Demo 入口、实机录屏与关键帧截图。",
      "created_at": "2026-11-25T23:10:00+08:00",
      "starred": true,
      "items": [
        { "id": "it_demo", "kind": "link", "title": "实时试玩入口", "url": "http://localhost:5173", "entry_id": "dev_demo" },
        { "id": "it_rec", "kind": "video", "title": "连续侧闪实机录屏", "path": "captures/cp03/dodge.mp4", "fps": 60.0, "duration_sec": 12.0 },
        { "id": "it_hit", "kind": "image", "title": "擦肩碰撞框截图", "path": "captures/cp03/hitbox.png", "width": 1600, "height": 900 },
        { "id": "it_bgm", "kind": "audio", "title": "街机循环配乐", "path": "captures/cp03/loop.wav", "duration_sec": 12.0 },
        { "id": "it_car", "kind": "3d", "title": "来车碰撞代理网格", "path": "public/models/car_proxy.glb" }
      ]
    }
  ]
}
```

### 4.3 多模态精准批注锚点契约（`FeedbackAnchor`）

在 `zornu-types` 中以 `#[serde(tag = "kind", rename_all = "snake_case")]` 强类型枚举统一建模，消除松散字段校验：

* **`Spatial2d`**（适用于 `image` 及暂停 `video` 帧）包含可选视频定位 `video_frame: Option<{ frame?: u32, time_sec: f64 }>`，以及几何形状 `shape`（`Pin { x, y }` | `Rect { x, y, w, h }` | `Arrow { x1, y1, x2, y2 }` | `Pen { points: Vec<[NormalizedCoord; 2]> }` | `Eyedropper { x, y, hex: HexColor, luminance_pct: u8 }` | `Ruler { x1, y1, x2, y2, pixel_len: u32, frame_ratio_pct: f32 }`）。二维坐标与宽高均在 `[0, 1]` 内，画笔至少含 1 点，拾色采用 `#RRGGBB` 且明度在 `0..=100` 内。
* **`VideoRange`**：`{ start_sec: f64, end_sec: f64, start_frame: u32, end_frame: u32 }`（要求 `0 <= start_sec <= end_sec` 且 `start_frame <= end_frame`）。
* **`AudioRange`**：`{ start_sec: f64, end_sec: f64 }`（要求 `0 <= start_sec <= end_sec`）。
* **`Surface3d`**：`{ mesh_name: String, local_xyz: [f64; 3], world_xyz: [f64; 3], normal: [f64; 3], camera_orbit: [f64; 2] }`（`mesh_name` 非空白）。

---

## 5. 六大底层核心子系统实现细则

### 5.1 项目选片挂单、物理复制与本地修改检测（`zornu-core::checkout`）

1. **工作台选片挂单（`stage_asset` / `POST /api/projects/{id}/assets`）**：用户在网页工作台将资产「加入项目」时，仅向 `<workspace_dir>/zornu.json` 的 `assets` 数组追加（或移除）`{ state: "pending", uid, note }` 记录并同步 `project_assets` 表，不在此时猜测或创建项目业务子目录；Agent 调用 `zornu_project_index` 即可立即读取到用户选定的待复制清单。
2. **确认后物理复制（`checkout_asset`）**：Agent 与用户确认目录方案并调用 `zornu_asset_checkout` 时，校验目标相对路径 `dest_rel: SafeRelPath` 不越界后，遍历 `~/.zornu/store/<id>/<ver>/` 调用 `reflink_copy::reflink_or_copy(src, dst)` 复制至 `<workspace_dir>/<dest_rel>/`，清除目标只读位供自由修改，并将 `zornu.json` 中同 `uid` 的 `pending` 记录原地升级为 `state = "copied"`。
3. **哈希对账与保护**：计算拷贝后目录的聚合 `blake3` 作为 `source_hash` 同步写入 `zornu.json` 与 `project_assets` 表。再次刷新项目时重新计算目标目录 `working_hash`：若与 `source_hash` 不一致则标记 `drift_status = 'modified'`；此时若重复复制同目录，除非显式传入 `force_overwrite = true`，否则直接返回冲突提示以保护本地修改。

### 5.2 多项目索引监听、安全媒体流与受控入口托管（`indexer` & `launcher`）

1. **多项目文件监听**：`zornu-server` 启动后为所有 `dir_status = 'online'` 的项目注册 `notify` 监听 `<workspace_dir>/zornu.json`（$200\text{ ms}$ 防抖）。检测到外部写入（如 Agent 完成工作后落盘）且最新 `checkpoints[0].id` 变化时，更新 SQLite 快照并向前端广播 SSE `checkpoint_pushed { project_id, checkpoint_id, code, title }`。
2. **防逃逸本地媒体 Range 服务（`GET /api/projects/{id}/files/{*rel}`）**：
   * 将 `rel` 解析为 `SafeRelPath`，拼接 `workspace_dir` 后调用 `dunce::canonicalize` 获取真实磁盘路径 `real_target`；
   * **硬围栏断言**：`real_target.starts_with(&real_workspace_dir)` 为假时立即返回 `403 Forbidden`，彻底封堵项目内符号链接指向宿主机敏感文件的越界读取；
   * 解析请求头 `Range: bytes=start-end`，通过 `tokio::fs::File` + `AsyncSeekExt` 返回 `206 Partial Content` 流，确保视频逐帧步进零缓冲卡顿。
3. **外部项目 `entries` 受控启动**：`POST /api/projects/{id}/entries/{entry_id}/launch` 强制校验请求来自本机回环且携带前端交互头 `X-Zornu-UI: 1`（**严禁暴露给 MCP**）。`file` 只打开项目内的普通文档或素材，启动前检查声明路径、实际目标和文件头，拒绝已知程序、脚本、快捷方式及应用包。对 `command` 类入口通过 `zornu-worker::supervisor` 在 `workspace_dir` 下拉起进程组并记录活跃句柄，支持工作台顶栏一键终止整棵开发服进程树。

### 5.3 多模态批注与双图合成落盘流水线（`zornu-core::feedback`）

1. **前端双图合成**：当用户在图片或暂停视频帧完成框选/箭头/画笔/图钉绘制时，前端在内存创建与源媒体同尺寸（上限封顶 `1920px` 长边以省视觉 Token）的 `OffscreenCanvas`：先输出纯净 `raw.png`，再按统一视觉规范绘制绛红描边（`#C85256`）与高对比度 `#N` 角标导出 `marked.png`。
2. 前端通过 `POST /api/projects/{id}/checkpoints/{cp_id}/feedback` 提交 multipart 字段 `item_id`、`anchor_json`、`note` 和成对可选的 `raw.png` 与 `marked.png`。后端校验归属和 PNG 魔数，将双图原子发布至 `<workspace_dir>/.zornu/feedback/<cp_id>/ann_<seq>_{raw,marked}.png`，记录进 `feedback_notes` 后广播 SSE。返回记录保留双图相对路径，并提供 `raw_snapshot_path` 和 `marked_snapshot_path` 供本机 Agent 打开。

### 5.4 API 密钥隔离存储与进程树监管器（`vault` + `supervisor` + `scrubber`）

1. **本地密钥录入链路**。Agent 调用 `zornu_connector_call(action="cred_prompt")` 生成五分钟有效的一次性 `nonce`。在线工作台通过 SSE 显示录入窗口，未打开网页时自动唤起本机填写页，无活跃服务时启动临时回环页。两种填写页在输入前均展示本次验证的接收主机、完整请求地址、发送字段及请求头，未配置验证时说明只在本机保存。用户填写的密钥保存在操作系统 `keyring::Entry`，内存使用 `Zeroize` 清零。配置握手并验证通过后向 Agent 返回 `{"status":"verified"}`，仅登记字段并完成录入时返回 `{"status":"configured"}`。
2. **连接器隔离调用与日志脱敏**。Agent 调用云端 `connector` 资产时，`Command::env_clear()` 清空环境后仅放行基础系统白名单变量并注入 `ZORNU_CRED_*`。子进程绑定 Windows `JobObject`（`KILL_ON_JOB_CLOSE`）或 Unix `PGID`。`stdout/stderr` 经 `aho-corasick` 跨分片替换敏感串为 `[REDACTED]`。产物与资产复制共用项目写入保护，排除任意层级的 `.git`、根级 `.zornu`、`zornu.json` 及资产库。在目标目录写完临时文件后以无覆盖重命名发布，已有目标保留原内容。

### 5.5 双通道精简接口矩阵（REST/SSE + 9 个 MCP Server 工具）

MCP Server 通过 `zornu mcp`（stdio）与 `http://127.0.0.1:<port>/mcp` 提供同一组九个工具。CLI 与 stdio 发现同一 `ZORNU_HOME` 上的在线服务时，与该服务共用事件和凭据录入会话。独立运行时直接读写该库，`cred_prompt` 按需启动临时回环填写页。

| MCP Tool 名称 | 对应 CLI 命令 | 核心入参 | 核心职责与返回策略 |
| :--- | :--- | :--- | :--- |
| `zornu_asset_search` | `zornu search` | `query?, role?, form?, modality?, category?, tags?[]` | 返回精简 **L0 列表**（每项约 $60\sim 80\text{ Tokens}$，含工作流 `template`） |
| `zornu_asset_inspect` | `zornu inspect` | `uid, level="L1"\|"L2"` | `L1` 返回 `asset.json`；`L2` 返回 `AGENT_GUIDE.md` 使用说明或工作流步骤 |
| `zornu_tags_list` | `zornu tags` | `facet?` | 返回四维标准分面标签词表，供入库打标查表归并同义词 |
| `zornu_asset_register` | `zornu register` | `folder_path` | 自包含结构校验、密钥静态扫描、BLAKE3 计算与打包入库（支持项目修改资产沉淀回库） |
| `zornu_asset_checkout` | `zornu checkout` | `project_dir, asset_uid, dest_rel_path, note?, force?` | 物理复制（优先 CoW）资产至项目子目录，将 `zornu.json` 中对应的 `pending` 项升级为 `copied` 并登记哈希 |
| `zornu_project_index` | `zornu project` | `project_dir, name?, project_type?` | 初始化或注册本地项目目录进工作台监听，返回项目信息及 `pending`（待复制）与 `copied`（`clean/modified`）资产清单 |
| `zornu_project_push` | `zornu push` | `project_dir, title, summary, items[], entries?` | 向 `zornu.json` 追加新阶段节点 `checkpoint`，通过 SSE 主动触发工作台刷新成果看板 |
| `zornu_project_pull_feedback` | `zornu feedback` | `project_dir, checkpoint_id?, mark_resolved?` | 拉取用户在阶段看板标注的全部多模态精准反馈（含双图本地路径、帧号、坐标、Mesh 名） |
| `zornu_connector_call` | `zornu call / cred` | `action="call"\|"cred_define"\|"cred_prompt", ...` | 供 Agent 隔离注入系统密钥调用云端 `connector` 输出媒体至项目目录，或唤起本机密钥录入 |

### 5.6 版本静默检测与单二进制原地自更新（`zornu-core::updater`）

1. **异步非阻塞版本探测**：服务启动或执行 `zornu update --check` 时，后台异步请求 `GET https://api.github.com/repos/Heithon/zornu/releases/latest`，使用 `semver` 比对 `tag_name` 与当前 `CARGO_PKG_VERSION`。结果写入 `~/.zornu/update_cache.json` 缓存 $12\text{ 小时}$ 避免触发 GitHub API 速率限制；离线、内网或超时均静默跳过（零阻塞启动），并支持在 `config.toml` 中配置 `check_updates = false` 关闭自动检查。
2. 用户通过 CLI `zornu update` 或携带 `X-Zornu-UI: 1` 的本机 `POST /api/update/apply` 应用升级。按操作系统和 CPU 架构匹配发布包，Windows x86_64 的 GNU 与 MSVC 构建均选用 `zornu-x86_64-pc-windows-msvc.zip`，两个 macOS 架构及 Linux x86_64 各自选用发布工作流对应的 `.tar.gz`。依据 `SHA256SUMS.txt` 校验压缩包，在临时目录提取后通过 `self_replace` 替换运行中的可执行文件。工作台成功替换后，同一服务的 `GET /api/update` 和重复的 `POST /api/update/apply` 均返回 `applied`（已更新待重启），`current` 为运行中的版本，`latest` 为已安装版本。重启后按新进程版本比较。

---

## 6. 前端工作台 UI/UX 规范（Architectural Studio · 黑白基调 + 雅致绛红）

高保真交互原型见 `docs/zornu原型设计.html`，品牌与 IP 源文件位于 `docs/assets/ZORNU-logo-and-mascot/`。

### 6.1 核心「去 AI 味」、品牌融入与淡红细边选中准则

| 维度 | 严禁出现的通病 | ZORNU 强制设计标准 |
| :--- | :--- | :--- |
| **空间与密度** | 营销页窄栏居中、单一固定卡片尺寸 | **100vw × 100vh 三栏桌面骨骼**（左轨 `208px` + 全宽主舞台 `1fr` + 右常驻栏 `368px`）；资产库支持 **5 档无级密度缩放 + 网格/高密列表双模切换**。 |
| **黑白基调与扁平绛红** | 刺眼高饱和大红、按钮光泽渐变或侧边小竖条 | **92%+ 黑白纸石基调 + 低饱和雅致绛红（`#A83E42`）**：**所有按钮统一采用纯色扁平色块（零渐变）**；左轨选中项仅用微浮胶囊承载（无左侧竖条）；错误/排除色采用暖调铁锈铜褐（`#AD5628`）。 |
| **淡红底细边选中** | 选中卡片彩色阴影晕影、标题染红或粗黑框 | **淡红底色（`#FCF4F4`）+ `1px` 细红边框（`--brand-border`）**：选中卡片、看板小卡、时间轴节点与列表行统一采用淡红底配 `1px` 细红边，**标题保持常规墨色不变色，零彩色晕影**。 |
| **品牌 IP 与图标** | 用 Emoji（⚡✦●）当功能图标 | 功能图标 100% 采用 **`lucide-react`**（零 Emoji）；左轨顶栏集成官方切角等宽字标，底栏连接状态区、导入拖放区与空状态自然融入**「恶魔海马」分层骨骼动态矢量**。 |

### 6.2 视觉 Token 与排版规范

在 `ui/src/index.css` 中通过 Tailwind v4 `@theme` 与语义变量定义，默认浅色，支持一键切换深色：

* **三区底色**：浅色 `--nav-bg: #EEEFF2` / `--canvas-bg: #F5F6F8` / `--panel-bg: #FAFAFC`（预览底 `--vp-bg: #EAECEF`）；深色 `#101114` / `#131418` / `#17181D`（预览底 `#14151A`）。
* **校准墨阶与主色**：浅色主字 `--ink: #1D1E22`、品牌色 `--brand: #A83E42`、选中底 `--card-sel-bg: #FCF4F4`、细红边 `--brand-border: rgba(168,62,66,0.40)`；深色 `--ink: #E8EAEE`、`--brand: #C86B6E`、`--card-sel-bg: #241C1E`。
* **矿物状态色**：青玉 `--ok: #2E6F57`、岩蓝 `--info: #3A6289`、暮紫 `--agent: #57538A`、赭石 `--warn: #946328`、铁锈铜褐 `--danger: #AD5628`。
* **同心圆角与字号阶梯**：弹窗 `12px`、卡片与看板框 `10px`（内嵌 `6px` 预览窗）、按钮/输入框/工具栏 `7px`（内项 `5px`）；执行 `11 / 12 / 13px` 桌面工具字号，帧号、时间码、坐标与版本号统一绑定 `JetBrains Mono` 与 `tabular-nums`。

### 6.3 全宽三栏空间与组件清单

1. **左导航轨（`Sidebar`，`208px` 宽）**：品牌横标与明暗切换 $\rightarrow$ `资产库` 与本地多项目索引列表（未读新阶段节点亮起绛红呼吸点，支持 `+` 索引新目录）$\rightarrow$ 六角色快捷过滤 $\rightarrow$ 底部常驻 `API 密钥`、`MCP 服务已连接` 状态栏与版本号（检测到 GitHub Release 新版本时浮现轻量 `可更新` 按钮）。
2. **中全宽主舞台（`CenterStage`）**：
   * **`资产库`**：吸顶搜索框 + 纯色扁平 `+ 导入` + 9 维级联组合筛选栏 + 5 档密度滑杆与 `网格 / 高密列表` 切换。
   * **`项目阶段成果看板`**：顶栏常驻**「添加资产」悬浮搜索入口**、项目 `entries` 显式启动按钮（明文提示命令行）与非打断新节点到达胶囊；**上半区为单节点多模态交付物看板网格**（关键帧截图、Demo Link、音频、3D、视频小卡），**下半区为大画幅主预览与多模态精准批注工作台**（2D 矢量标号钉/框选/箭头/画笔/拾色/标尺、视频 `-1F/+1F` 逐帧步进与区间标记、音频波形区间拖拽、3D 表面射线部件打点、Demo 实时试玩与一键抓拍标注）。
3. **右常驻上下文栏（`ContextInspector`，`368px` 宽）**：资产库下展示 3D 多视图视口、`规格信息`（含关联项目跳转）、`使用说明`（`AGENT_GUIDE.md`），底部点击 **`加入项目`** 弹出**多项目搜索与勾选浮层**（支持检索并多选项目写入 `zornu.json` 的 `pending` 待复制清单）、`复制引用` 与 `导出包`；项目看板下提供 **`阶段时间轴` | `项目资产`** 切换——默认展示**圆点竖线串联的阶段节点时间轴**与当前节点 **`#1..#K` 待修改批注列表**（点击跳回对应帧/坐标，底部一键复制或预览结构化修改指令），切至 `项目资产` 可查看资产状态（`待复制` / `未修改` / `项目内已修改`）、打开**项目内搜索添加资产悬浮面板**及复制入库说明。

### 6.4 可用性与视觉门禁

* **扁平纯色与淡红细边门禁**：按钮零渐变；左轨导航无侧竖条；选中卡片与节点采用淡红底 + `1px` 细红边框且标题不变色；功能图标 100% 使用 `lucide-react`。
* **阶段看板与多模态批注门禁**：完整跑通“右栏时间轴切换节点 $\rightarrow$ 上半区看板选交付物 $\rightarrow$ 下半区五类模态精准定位批注 $\rightarrow$ 双图落盘导出结构化指令”。

---

## 7. 内置核心业务 Skills 实现规范（`skills/`）

### 7.1 资产入库标准化与沉淀回库 Skill（`zornu-onboarder`）

附带由 `uv run --no-project --script` 或无头 `blender` 执行的 PEP 723 自动化解析脚本，用于外部原始文件入库及项目内修改资产打包沉淀回库：

| 解析脚本文件 | 触发场景 | 确定性输出（JSON + 预览图） |
| :--- | :--- | :--- |
| `probes/probe_3d_blender.py` | 导入 `.glb` / `.fbx` / `.blend` | 提取面数、骨骼数组、动画时长、包围盒与原点偏移；无头渲染叠加彩色 $\pm X,\pm Y,\pm Z$ 轴标尺的 $2\times2$ 四视图 `previews/axis_sheet.png`。 |
| `probes/probe_media.py` | 导入音视频或图像序列 | 调用 `ffprobe` 提取分辨率、帧率、时长、采样率与响度，生成预览图或波形快照。 |
| `probes/inspect_code_ast.py` | 导入脚本或沉淀项目内修改模块 | AST 扫描入口参数与依赖；**正则 + 信息熵扫描疑似硬编码 API 密钥**，输出剥离行号清单。 |

### 7.2 项目协作、阶段交片与批注迭代 Skill（`zornu-producer`）

固化 Agent 在外部视频或游戏工程中与 ZORNU 工作台协同的 4 步标准闭环：
1. **检索工作流模板、技能与物理复制**：优先检索匹配的 `template` 工作流方案、`skill` 创作技能规范与所需 `material/generator/controller/tool`；对选定的资产调用 `zornu_asset_checkout` 物理拷入项目目录——其中 `skill` 资产由 Agent 根据技能自身说明、用户要求与当前项目结构灵活决定挂载位置及提示词/脚本融入方式（含密钥的 `connector` 则调用 `zornu_connector_call` 由后端隔离注入密钥输出至项目目录）。
2. **自由组装与阶段产物导出**：在外部工程中自由编写业务与胶水代码；每完成一个效果、镜头小样或游戏机制，按要求导出关键帧渲染截图、未渲染直出视频或配置好本地 Demo 启动命令。
3. **主动推送阶段节点**：调用 `zornu_project_push` 将本批多模态产物与启动入口写入 `zornu.json`，实时触发用户浏览器中的 ZORNU 看板刷新。
4. **拉取多模态批注精准返工**：收到用户修改指令时调用 `zornu_project_pull_feedback`，同时读取**原图与带 `#N` 红框的合成标注图**，结合精确视频帧号/时间戳、拾取色值、音频秒数区间或 3D `Mesh` 局部坐标定点修改，完成后推送下一阶段节点并将已处理批注标为 `resolved`。

---

## 8. 轻量级 Agentic Engineering 工程约束体系

本项目采用 **「分层渐进式上下文（Hierarchical `AGENTS.md`）+ 按需研发技能（`.agents/skills/`）+ 确定性编译硬护栏」** 架构，物理隔离仓库研发配置（`.agents/`）与随产品交付的创作者业务技能（`skills/`）。

### 8.1 信任边界与「一次解析，内部绝对信任」（Parse, Don't Validate）

1. **四大唯一不可信解析边界**：① 外部资产目录与 `.zornu.zip` 导入入口；② CLI / REST / MCP 请求载荷与批注上传入口；③ 外部项目目录中的 `zornu.json` 读取与媒体路径拼接入口；④ 外部子进程输出与第三方 API 响应入口。
2. **强类型 Newtype 封印**：在 `crates/zornu-types` 中以私有字段 Newtype 一次性完成边界校验（`AssetUid`、`ControlledTag`、`SafeRelPath`、`CheckpointId`、`HexColor`、`NormalizedCoord`）。进入内部业务层（`zornu-core`、`zornu-worker`、`ui`）后直接消费已有不变量，**严禁内部二次非空/正则校验，严禁为假想异常状态编写默认值兜底或 `unwrap_or_default()` 吞错**。
3. **具体实现优先（Concrete First）**：少于 2 个具体实现时严禁提前抽象 `Trait`、`Factory` 或透传包装函数；跨平台差异（JobObject vs PGID）直接使用 `#[cfg(...)]` 编译期静态分发。

### 8.2 编译器与静态分析硬门禁

* **Rust Workspace Lints（全部 `deny`）**：`unreachable_patterns`（内部枚举禁用 `_ =>` 通配符）、`dead_code`、`clippy::unnecessary_wraps`、`clippy::cognitive_complexity`（阈值 `20`）、`clippy::redundant_clone`、`clippy::needless_pass_by_value`、`clippy::manual_let_else`、`clippy::match_same_arms`。
* **TypeScript / ESLint（全部 `error`）**：开启 `strict`、`noUnusedLocals`、`exactOptionalPropertyTypes` 及 `@typescript-eslint/no-unnecessary-condition`（拦截对 `ts-rs` 非空生成字段的多余 `?.` / `??` 防御分支）。
* **生成目录保护钩子（`.agents/hooks.json`）**：自动阻断对 `schemas/` 与 `ui/src/types/generated/` 的任何直接手工编辑。

---

## 9. Agent 驱动开发计划清单

去除人工排期假设，按 **工程底座 $\rightarrow$ 契约与物理复制内核 $\rightarrow$ 多项目监听/安全媒体流/批注与 MCP 服务 $\rightarrow$ 双轨并行（业务 Skills / 多模态看板工作台） $\rightarrow$ 双项目全链路验收与单文件发布** 拆解为 Phase 0 – Phase 5。

### Phase 0：工程脚手架、反冗余门禁与契约同源管线

* **[P0-1] 完善 Monorepo 编译骨架、反冗余 Linter 与统一 `justfile`**
  * **前置依赖**：无
  * **核心内容**：锁定根 `Cargo.toml` 五成员包与 `[workspace.lints]` 反冗余 `deny` 规则；配置 `ui/`（React 19 + TS 5.7 严格模式 + Tailwind v4 + `@typescript-eslint/no-unnecessary-condition`）；在 `justfile` 固化 `setup`、`gen-types`、`check`、`test`、`test-redteam`、`dev`、`serve`、`release`。
  * **闭环验证**：`just check` 全栈静态检查零警告通过。
* **[P0-2] 对齐分层 `AGENTS.md` 与 `.agents/` 研发 Skills 护栏**
  * **前置依赖**：`P0-1`
  * **核心内容**：同步根 `AGENTS.md`（镜像 `CLAUDE.md`）、`crates/AGENTS.md`、`ui/AGENTS.md`、`skills/AGENTS.md` 及 `.agents/skills/` 下的五套研发 SOP 与生成目录写保护钩子。
  * **闭环验证**：钩子成功拦截对 `schemas/` 和 `ui/src/types/generated/` 的直接写入。
* **[P0-3] 打通 `zornu-types` 至 JSON Schema 与前端 TS 的自动导出管线**
  * **前置依赖**：`P0-1`
  * **核心内容**：实现 `zornu-types/examples/export_contracts.rs`，使 `just gen-types` 一键生成 `schemas/asset.schema.json`、`schemas/zornu.schema.json` 与 `ui/src/types/generated/`。
  * **闭环验证**：`just gen-types` 与契约零漂移检查通过。

---

### Phase 1：核心数据契约、SQLite 检索引擎与物理复制底座

* **[P1-1] 实现资产、多项目阶段清单与多模态批注强类型契约（`zornu-types`）**
  * **前置依赖**：`P0-3`
  * **核心内容**：完整定义六角色（含工作流 `template` 与 AI 技能 `skill`）、五形态、六分类、四维标准分面标签枚举及边界 Newtype（`AssetUid`、`ControlledTag`、`SafeRelPath`、`CheckpointId`、`HexColor`、`NormalizedCoord`）；实现 `AssetManifest`、`ProjectManifest`（`assets` 支持 `Pending/Copied` 双态、`entries`、`checkpoints` 多模态 `DeliverableItem`）及 `FeedbackAnchor` 强类型枚举（覆盖 2D 框/箭/笔/钉/拾色/标尺、视频帧与时间段、音频区间、3D `Surface3d`），运行 `just gen-types` 同步全栈契约。
  * **闭环验证**：六角色序列化往返测试、多模态批注枚举 JSON 往返测试及非法越界路径拦截单测全部通过。
* **[P1-2] 实现 SQLite WAL 存储引擎与 9 维分面混合检索（`zornu-core::db`）**
  * **前置依赖**：`P1-1`
  * **核心内容**包括第 3 节的业务表、标签别名表与全文索引。入库时原子写入清单、标准标签和检索词。L0 搜索支持 `是 / 任一 / 同时含 / 排除`、跨项目使用状态（待复制或已复制）及中英文子串匹配。
  * **闭环验证**：$10,000$ 条资产规模下多维组合检索 $< 5\text{ ms}$，并发读写零 `SQLITE_BUSY`。
* **[P1-3] 实现自包含资产包校验、密钥扫描与 `.zornu.zip` 迁移器（`zornu-core::store`）**
  * **前置依赖**：`P1-2`
  * **核心内容**包括标准包结构与 BLAKE3 校验、凭据特征与熵值扫描，以及传递依赖的导出和换机导入。归档以 `bundle.json` 记录主资产与每个版本的目录摘要，文件保存在 `packages/<id>/<version>/`。目标库结合本地资产、宿主运行时版本和凭据服务配置状态生成缺项报告。[锁文件契约](../schemas/dependencies.schema.json) · [分享包契约](../schemas/bundle.schema.json)
  * **闭环验证**：含外部路径或明文高熵密钥的资产包入库被精准拦截；跨目录导出导入哈希一致（对齐验收 **R1、R2**）。
* **[P1-4] 实现项目选片挂单、物理复制与本地修改对账（`zornu-core::checkout`）**
  * **前置依赖**：`P1-3`
  * **核心内容**：支持向项目 `zornu.json` 增删 `pending` 待复制选片记录；集成 `reflink-copy` 将资产包物理复制到外部项目目标子目录（清除只读锁供 Agent 自由修改），自动将 `pending` 升级为 `copied` 并同步维护 `project_assets` 表；实现 `working_hash` 与 `source_hash` 快速比对，识别 `clean`（未修改）与 `modified`（防误覆盖并支持打包沉淀回库）。
  * **闭环验证**：普通用户权限下完成跨项目复制、修改项目内拷贝文件后准确识别 `modified` 状态并阻止默认覆盖（对齐验收 **R3、R9**）。

---

### Phase 2：多项目实时索引、防逃逸媒体服务、批注落盘与双模 MCP

* **[P2-1] 实现多项目 `zornu.json` 防抖监听器与阶段节点同步（`zornu-core::indexer`）**
  * **前置依赖**：`P1-4`
  * **核心内容**：实现多项目目录注册、离线目录探测与 `notify-debouncer-mini`（$200\text{ ms}$）文件监听；当 Agent 调用接口或直接改写 `zornu.json` 新增 `checkpoint` 时，自动更新 `projects` 快照、设置 `unread_checkpoint_id` 并发出实时通知事件。
  * **闭环验证**：同时注册两个项目目录，修改任一 `zornu.json` 后 $300\text{ ms}$ 内索引库准确同步最新节点（对齐验收 **R4、R6**）。
* **[P2-2] 实现多模态批注持久化与双图原子落盘器（`zornu-core::feedback`）**
  * **前置依赖**：`P2-1`
  * **核心内容**：实现阶段节点内批注序号分配、PNG 魔数校验与 `<workspace_dir>/.zornu/feedback/<cp_id>/` 原帧及合成标注帧原子写入；实现面向 Agent 的结构化反馈汇总查询（支持按节点过滤与 `mark_resolved` 状态流转）。
  * **闭环验证**：写入包含 2D 框选双图、视频帧、音频区间与 3D 部件坐标的复合批注，落盘文件路径与 JSON 锚点读取 $100\%$ 准确（对齐验收 **R7、R8**）。
* **[P2-3] 实现系统密钥存储、流式脱敏与进程树监管（`vault` + `supervisor` + `scrubber`）**
  * **前置依赖**：`P1-2`
  * **核心内容**：对接 OS `keyring` 与 `Zeroize` 实现短效 `nonce` 本地密钥录入与连接性校验；实现 Windows `JobObject` / Unix `PGID` 进程树围栏与 `aho-corasick` 跨分片实时脱敏器；实现 `connector` 隔离调用器（将生成的音频/图像直接写入外部项目指定路径）及外部项目 `entries` 开发服托管启动器 `launcher.rs`。
  * **闭环验证**：三层孙进程取消后 $100\text{ ms}$ 清零；红队模拟密钥跨分片打印在日志/DB/SSE/MCP 中零残留（对齐验收 **R5**）。
* **[P2-4] 实现统一 HTTP / 防逃逸 Range 媒体流 / SSE 服务（`zornu-server`）**
  * **前置依赖**：`P2-1`、`P2-2`、`P2-3`
  * **核心内容**：基于 `axum` 实现资产库 REST 接口、项目索引与阶段看板接口、批注双图上传接口、仅限本地 UI（`X-Zornu-UI: 1`）调用的 `entries` 显式启动/停止接口，以及经 `dunce::canonicalize` 严格限制在 `workspace_dir` 内的 `/api/projects/{id}/files/{*rel}` HTTP `Range` 媒体流服务；挂载 `/api/events` SSE 总线与 `rust-embed` 静态前端。
  * **闭环验证**：视频 `206 Partial Content` 拖动响应正常；在项目内构造指向宿主机外部文件的恶意软链访问媒体路由返回 `403`；无交互头的 `entries` 启动请求被拒（对齐验收 **R9**）。
* **[P2-5] 实现 `zornu` CLI 与 9 工具双模 MCP Server（`zornu-cli` & `zornu-server::mcp`）**
  * **前置依赖**：`P2-4`
  * **核心内容**：封装完整 CLI 命令集与同时支持 `stdio` 和 `/mcp` 的原生 MCP Server，严格实现第 5.5 节定义的 9 个工具签名（`search`、`inspect`、`tags_list`、`register`、`checkout`、`project_index`、`project_push`、`project_pull_feedback`、`connector_call`）。
  * **闭环验证**：端到端 MCP 会话演练“检索模板 $\rightarrow$ 物理复制 $\rightarrow$ 推送阶段成果 $\rightarrow$ 拉取多模态批注”全链路零报错跑通。
* **[P2-6] 实现 GitHub Release 版本检测与单二进制自更新器（`zornu-core::updater`）**
  * **前置依赖**：`P2-4`、`P2-5`
  * **核心内容**：实现 `releases/latest` 异步静默探测、$12\text{ 小时}$ 本地缓存与 `config.toml` 开关；实现目标三元组资产匹配、`SHA256SUMS.txt` 强校验与 `self-replace` 运行中二进制原地替换；暴露 CLI `zornu update [--check]` 与本机工作台 `GET /api/update`、`POST /api/update/apply`（校验 `X-Zornu-UI: 1`）。
  * **闭环验证**：使用本地 Mock Release 服务验证离线零阻塞、篡改哈希包被拦截，以及运行态二进制成功完成原地替换升级。

#### Phase 2 首次本机验收记录（`e685c71`，2026-11-27）

Windows x64，系统 Build 26200，Rust 1.93.1，目标 `x86_64-pc-windows-gnu`。`just check`、`just test`、`just test-redteam`、`just release` 和 `just bench-search` 全部通过。下表记录本机单次实测值。

| 验收项 | 实测结果 |
| --- | --- |
| 内嵌工作台的发布程序 | 7,925,760 字节，限额 15,000,000 字节。SHA-256 为 `6cef43d2aaa088d6ce26f5cd3b0dce08bde8ce056143f078539f49a15e5e1362` |
| 两个项目同时监听 | 从外部修改清单到收到对应的已提交阶段事件耗时 211.63 ms，限额 300 ms |
| 三代进程树 | 连接器取消后 1.17 ms 全部退出，项目入口停止后 2.78 ms 全部退出，限额均为 100 ms |
| 三个项目并发 30 秒 | 1,908 次清单写入、1,050 对 PNG 上传、6,402 次 FTS 查询，最终快照与磁盘一致 |
| 万条资产混合检索 | 五组查询各热查 100 次，最慢一次 1.185 ms，限额 5 ms |

真实进程测试覆盖独立 CLI 和 stdio、在线 HTTP MCP 与 SSE、双图批注往返，以及工作台被强制结束后同一 stdio 会话继续读写。临时本机凭据页已验证提交与过期关闭，系统密钥库测试使用唯一临时条目并在退出时清理。Windows 临时运行程序成功完成原地升级并执行新程序。四组发布包名和两种归档格式均经过参数化测试。macOS 两种架构与 Linux x86_64 的原生执行留待相应 CI 运行器验收。

#### 审阅修复复验（2026-11-27）

本轮 Windows x64 发布程序为 7,930,880 字节，限额为 15,000,000 字节。万条资产的五组检索中，最慢一次为 1.0151 ms，限额为 5 ms。C、D 盘均为 NTFS。连接器在 NTFS 上实测了正常发布、保留路径拒绝（含 4 个实际短文件名）、已有文件保留、并发写入同名目标及失败清理。针对 exFAT，代码检查确认临时文件建在目标目录，最终发布复用无覆盖重命名，全程无需硬链接。本机未挂载 exFAT 实盘，尚无该文件系统的实测结果。

凭据页在 320 像素宽的 Chrome 窗口内完整换行显示 1,092 个字符的验证地址，回环握手核对了实际接收的路径、查询及凭据字段。文件入口使用无执行内容的样本和真实 Windows 目录联接验证拒绝分支。更新器在临时程序上实际替换可执行文件，验证成功后重复查询和提交都保留待重启状态，校验失败后仍可重试。

---

### Phase 3：产品内置业务 Skills 研发（`skills/`，可与 Phase 4 并行）

* **[P3-1] 开发资产入库标准化与项目修改沉淀回库 Skill（`skills/zornu-onboarder`）**
  * **前置依赖**：`P2-5`
  * **核心内容**：按 PEP 723 规范编写 `probe_3d_blender.py`（含彩色 $\pm XYZ$ 标尺四视图渲染）、`probe_media.py` 与 `inspect_code_ast.py`（密钥扫描剥离）；编写 `SKILL.md` 覆盖新外部文件入库、多资产工作流封装为 `template` 以及将项目内 `modified` 修改资产打包沉淀回库的标准 SOP。
  * **闭环验证**：拖入非标 `.glb` 与含硬编码密钥脚本完成标准化入库，并将项目中修改过的控制器成功封装注册为新版本（对齐验收 **R2、R9**）。
* **[P3-2] 开发项目工作流复制、阶段交片与批注迭代 Skill（`skills/zornu-producer`）**
  * **前置依赖**：`P2-5`
  * **核心内容**：编写 `skills/zornu-producer/SKILL.md`，规范 Agent 检索工作流 `template`、`zornu_asset_checkout` 物理复制资产、阶段工作完成后自动导出关键帧截图/直出视频/Demo 入口并调 `zornu_project_push` 主动刷新看板，以及调 `zornu_project_pull_feedback` 结合合成标注图与精确坐标/帧号/Mesh 名定向修改的闭环。
  * **闭环验证**：模拟视频与游戏两类项目指令，验证 Agent 准确遵循渐进上下文读取、主动交片与按坐标返工流程（对齐验收 **R6、R8**）。

---

### Phase 4：桌面级 Web 工作台与多模态精准批注工作室（`ui/`，可与 Phase 3 并行）

* **[P4-1] 搭建全宽三栏外壳、低饱和绛红/纸石 Token、多项目导航与 SSE 总线**
  * **前置依赖**：`P0-3`、`P2-4`、`P2-6`
  * **核心内容**：在 `ui/src/index.css` 落地第 6 节视觉体系（纯色扁平按钮、淡红底 + `1px` 细红边选中态且标题不变色、左侧无竖条）；接入官方切角字标与「恶魔海马」分层骨骼微动效；实现左轨 `资产库` + 本地多项目列表（含未读新节点呼吸点与新增目录索引）、底栏版本状态与一键更新提示、`SpotlightPalette`（`⌘K`）及全局 SSE 实时同步器。
  * **闭环验证**：浅/深色切换自然，零渐变按钮与零 Emoji 门禁达标，外部更新 `zornu.json` 时左轨与顶栏实时响应。
* **[P4-2] 开发资产库 9 维级联筛选器、5 档无级密度网格/高密列表与单窗导入**
  * **前置依赖**：`P4-1`
  * **核心内容**：实现 `MultiDimFilterBar`（9 正交维度、`是/任一/同时含/排除` 算子与跨维秒搜）、5 档密度滑杆、`AssetCard` 悬停刮擦网格与 6 列 `AssetDenseTable` 列表切换；实现支持全局拖放、四视图旋转确认与内联密钥剥离保存的 `ImportSheet` 及 `AssetInspector`（展示 `规格信息`、关联项目跳转、`使用说明`，底部提供**多项目搜索与勾选浮层**将资产加入任意项目 `pending` 待复制清单）。
  * **闭环验证**：9 维组合筛选、5 档密度缩放、资产检视及加入项目待复制清单即时同步 `zornu.json`（对齐验收 **R1、R3**）。
* **[P4-3] 开发项目阶段成果看板、右侧圆点时间轴与非打断主动刷新（`CheckpointBoard` & `CheckpointTimelineRail`）**
  * **前置依赖**：`P4-1`
  * **核心内容**：严格对齐设计规范构建项目工作区——右栏顶部提供 `阶段时间轴 | 项目资产` 切换，默认渲染圆点竖线串联的阶段节点卡片（含星标里程碑、产物计数与批注角标）及本节点 `#1..#K` 批注列表，切至 `项目资产` 展示 `待复制 / 未修改 / 项目内已修改` 状态、**项目内搜索添加资产悬浮面板**与 `复制入库说明`；顶栏渲染 `entries` 显式启动/停止按钮；当用户在查看历史旧节点期间收到 SSE `checkpoint_pushed` 时，以顶栏非打断胶囊提示切换。
  * **闭环验证**：多项目与多历史节点切换零延迟，主动推送在「跟随最新」与「回看历史」两种状态下交互符合预期（对齐验收 **R4、R6、R9**）。
* **[P4-4] 开发图片与视频逐帧 2D 矢量批注及 `OffscreenCanvas` 双图合成引擎**
  * **前置依赖**：`P4-3`
  * **核心内容**：在下半区主视口实现支持 `-1F / +1F` 逐帧步进、时间轴批注锚点与入出点时间段标记的视频播放器；构建归一化 SVG 矢量交互层 `VectorOverlay2D`（支持**标号图钉、矩形框、箭头、自由画笔、像素吸管拾色、两点比例尺**及撤销）与标完即写的内联批注输入条；提交时通过 `OffscreenCanvas` 自动生成原帧与带 `#N` 红框合成帧上传落盘。
  * **闭环验证**：在关键帧截图与暂停视频任意帧绘制标记后，`.zornu/feedback/` 下准确生成清晰的原帧与合成标注 PNG，点击右栏批注项可毫秒跳回对应视频帧（对齐验收 **R7**）。
* **[P4-5] 开发音频波形区间、3D BVH 表面部件打点、Demo 抓拍与修改指令导出弹窗**
  * **前置依赖**：`P4-4`
  * **核心内容**：集成 `wavesurfer.js` `RegionsPlugin` 实现音频拖拽时间段批注；集成 R3F + `three-mesh-bvh` 实现 `.glb` 模型表面点击射线拾取 `Mesh` 部件名与局部 `XYZ` 坐标（`<Html occlude>` 三维标号随旋转实时跟随）；实现 Web Demo 内嵌/外置启动与 `getDisplayMedia` 一键抓拍当前试玩帧转入 2D 标注；实现 `FeedbackBundleDialog` 一键复制含双图路径与精确坐标的结构化 Agent 修改指令。
  * **闭环验证**：五类模态交付物均可完成精准定位批注并汇总导出结构化指令，`.glb` 视口与百万面拾取保持 $60\text{ fps}$（对齐验收 **R7、R8、R10**）。

#### Phase 4 实施记录（2026-11-28）

* **外壳与视觉**：`ui/src/styles/studio.css` 原样移植自交互原型，Tailwind v4 仅引入主题与工具类层而不叠加 preflight，三栏骨骼、绛红/纸石 Token、淡红底细红边选中态、切角字标与「恶魔海马」骨骼动效与原型逐像素对齐；图标统一改用 `lucide-react`，网格与列表缩略图优先加载资产包 `previews/` 主封面（`GET /api/assets/{uid}/preview`）。
* **数据流**：React Query 管理全部服务端状态，`useEventBus` 以单一 `/api/events?client=workbench` 订阅按事件精确失效缓存，并在断线重连后自动重拉项目与批注快照；zustand 仅保存视图、筛选、批注草稿（含抓拍帧独立 `Blob`）等本地交互状态。资产列表采用 `useInfiniteQuery` 按页拉取 `POST /api/assets/search`，全库角色与 9 维分面计数由 `POST /api/assets/stats` 在 SQLite 索引层直接聚合，消除固定条数上限。
* **批注与试玩链路**：提交 2D 锚点时先对齐服务端最新序号，由 `OffscreenCanvas` 生成原帧与带一致 `#N` 标号的合成图并以 `expected_seq` 上传（并发冲突返回 `409` 后自动重绘重试）；用户在暂停视频落笔瞬间同步冻结当前 `<video>` 画面像素与播放秒数，配合 `GET /api/projects/{id}/media-probe/{*rel}`（原生 MP4 `stts+ctts` 与 WebM EBML 逐帧 PTS 解析 + `ffprobe` 回退）实现定帧率与变帧率（VFR）视频精确帧号换算与步进；音频使用 `wavesurfer.js` Regions；3D 以 R3F + `three-mesh-bvh` 射线拾取并通过 `Matrix3.getNormalMatrix` 还原非均匀缩放网格的真实世界法线；Web Demo `<iframe>` 在打开弹窗或抓拍标注期间常驻挂载不卸载以保留游戏状态；修改说明导出完整保留 `raw_snapshot_path`、`marked_snapshot_path` 与无损 `FeedbackAnchor` JSON。
* **受控执行、单窗导入与更新开关**：`POST /api/projects/{id}/entries/{entry_id}/launch` 校验前端确认时的 `workspace_dir` 与 `entry` 快照（防确认后 `zornu.json` 被篡改，不一致返回 `409`）；`/api/onboarding/{probe,reorient,commit}` 与 `DELETE /api/onboarding/{session}` 通过内存 `stdin` 扫描剥离脚本密钥（明文零落盘）、支持松散 `.gltf + .bin` 多文件一并导入、基于首次提取的网格缓存完成 `.glb/.gltf/.obj/.fbx/.blend` 四视图旋转确认，并优先无损复用现有同名凭据服务（字段冲突返回 `409` 交由用户选择映射/改名/覆盖）；`GET /api/update` 严格遵循 `check_updates = false`，手动检查独立走 `POST /api/update/check`。

---

### Phase 5：内置种子资产与工作流模板封装、双项目闭环验收与单二进制发布

* **[P5-1] 封装首批自包含种子资产与多资产工作流模板**
  * **前置依赖**：`P3-1`
  * **核心内容**：在隔离 `ZORNU_HOME` 中通过 `zornu-onboarder` 标准制作并校验首批种子包：双足侦察机器人（`material/solid`）、古街飞檐模块化建筑组件（`material/kit`）、城市街区生成器与“雨夜旧城区”预设（`generator/solid & preset`）、积水柏油反射蓝图（`generator/blueprint`）、四轮车辆动力学控制器（`controller/solid`，含 Python 烘焙与 `vehicle_runtime.ts`）、在线电子配乐连接器（`generator/connector`）、九宫格抽帧器（`tool/solid`）、**“电影感低机位运镜与色彩约束 Skill”（`skill/blueprint`）**以及**“雨夜追逐三镜短片工作流模板”（`template/blueprint`）**。
  * **闭环验证**：全部种子资产通过 `zornu register` 完整性、标准标签与无明文密钥校验。
* **[P5-2] 跑通「视频短片 + Web 3D 微游戏」双项目阶段看板与批注迭代验收（R1–R10）**
  * **前置依赖**：`P3-2`、`P4-5`、`P5-1`
  * **核心内容**：端到端验证两个独立本地项目：① 短片项目复制工作流模板与资产，Agent 推送直出视频与关键帧至阶段看板，人工在看板实施框选拾色、视频逐帧标穿模与配乐区间批注，Agent 拉取双图与坐标精准修复并推送新节点；② Web 游戏项目跨项目物理复制同源机器人与车辆控制器，注册 `pnpm dev` Demo 入口，人工在看板试玩抓拍标注碰撞盒，并由 Agent 将项目内修改的控制器脚本打包沉淀回资产库。
  * **闭环验证**：产品设计文档定义的 **R1–R10** 十项验收标准逐条通过并产出对比基准报告。
* **[P5-3] 单二进制体积压测、全量安全红队门禁与 GitHub Release 四端自动发布**
  * **前置依赖**：`P5-2`
  * **核心内容**：内嵌 `ui/dist` 执行 Release LTO 构建，实测确认单文件体积 $< 15\text{ MB}$、空闲内存 $< 30\text{ MB}$、冷启动 $< 30\text{ ms}$；跑通第 10 节全部自动化门禁，通过 `.github/workflows/release.yml` 验证 `v*` 标签触发 Windows / macOS（Apple Silicon & Intel）/ Linux 四份单文件压缩包、`SHA256SUMS.txt` 发布与 `zornu update` 端到端自更新闭环。
  * **闭环验证**：三端单文件可执行程序构建成功且全部满足第 1.1 节刚性 SLA 红线。

---

## 10. 质量保障与自动化测试矩阵

以下 6 类自动化门禁必须在本地 `just check / test / test-redteam` 与 CI 流水线中强制执行：

1. **契约同源与反冗余静态门禁（Contract & Anti-Bloat Gate）**：运行 `just gen-types` 后断言 `schemas/` 与 `ui/src/types/generated/` 零未提交差异；强制通过 Rust `clippy -D warnings`（含 `unnecessary_wraps`、`cognitive_complexity`、`unreachable_patterns`）与前端 `@typescript-eslint/no-unnecessary-condition`。
2. **项目媒体沙盒防逃逸与入口防自启测试（Project Boundary Red-Team Test）**：在测试项目内创建指向项目目录外敏感文件的符号链接与含 `..` 编码的请求路径，断言媒体流接口 100% 返回 `403/400`；索引含 `command` 入口的测试 `zornu.json` 并模拟无 `X-Zornu-UI` 头的调用，断言外部命令执行次数为 $0$。
3. **物理复制修改检测与防误覆盖回归测试（Checkout Drift Test）**：复制资产至测试项目后校验 `clean` 状态；修改项目内任意拷贝文件后断言对账变为 `modified`、默认重复复制拒绝覆盖，且调用 `register` 可无损封装为新版本入库。
4. **子进程树完整清理测试（Process Tree Cleanup Test）**：分别通过 `connector` 调用与项目 `entries` 启动器拉起派生三层孙进程的测试脚本，执行取消/停止后断言 $100\text{ ms}$ 内全部子孙 PID 从 OS 进程表彻底消失。
5. **红队密钥防泄漏测试（Secret Scrubbing Test）**：注入随机高熵模拟密钥 `sk-zornu-test-998877` 并故意跨 Chunk 分片打印至 `stdout/stderr` 与异常栈，全量扫描任务日志、SQLite 二进制文件、SSE 流与 MCP 响应，断言明文出现次数为 $0$。
6. **并发监听与 WAL 压测（Multi-Project Watcher & WAL Torture Test）**：同时高频改写 3 个项目的 `zornu.json`、上传多模态批注双图并并发执行 FTS5 检索持续 $30\text{ s}$，断言零 `SQLITE_BUSY` 且最终阶段节点状态 100% 一致。
