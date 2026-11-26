---
name: zornu-onboarder
description: >-
  将外部原始 3D 模型、音视频、代码脚本、多资产工作流方案（template）、AI 创作技能规范（skill）或项目内已修改副本（modified）标准化封装为自包含资产包并注册入库。
---

# ZORNU 资产入库标准化与修改回流指南（`zornu-onboarder`）

当创作者要求将外部原始文件（模型、贴图、音视频、脚本）、多资产组合工作流方案、AI 创作技能文档入库，或将外部项目中经实战调优的 `modified` 资产副本重新沉淀回 ZORNU 资产库时，严格按本流程执行。

## 一、核心安全与自包含硬规则

1. **绝不破坏原始文件**：严禁原地覆盖、重命名或删除用户提供的源资产。始终在独立的临时打包目录（例如系统临时目录下的 `zornu-stage/<asset-id>/`）组装标准包，入库完成后资产由 ZORNU 不可变归档至 `store/<id>/<version>/`，随后即可清理临时打包目录。
2. **严格遵守包目录白名单**：`zornu_asset_register`（`zornu register`）只允许以下顶层条目，任何多余文件、软链接、硬编码宿主机路径（如 `C:\Users\...`、`/Users/...`）或 `../` 越界引用都会被直接拦截：
   - `asset.json`：符合 `schemas/asset.schema.json` 的包元数据与文件摘要清单。
   - `AGENT_GUIDE.md`：面向下游 Agent 按需读取（L2）的集成说明、参数边界与排障要点。
   - `previews/`：必须存在的预览目录（存放四视图标尺图 `axis_sheet.png`、关键帧或波形图 `waveform.png`）。
   - `files/`：实际载荷目录。`asset.json` 的 `files` 数组必须逐一列出 `files/` 下**每一个**普通文件的相对路径（`files/...`）与精确 64 位小写十六进制 `blake3`；`solid`、`kit`、`connector` 三种形态的 `files` 不能为空。
   - `dependencies.lock`（可选）：锁定随分享包（`.zornu.zip`）一并导出的依赖资产 `assets`（`["id@version"]`）与宿主运行时要求 `runtimes`（如 `["uv>=0.5.0", "ffmpeg>=6.0.0"]`）。
3. **明文密钥零落盘、零回显**：严禁将任何 API Key、Bearer Token 或私钥写入 `asset.json`、`AGENT_GUIDE.md` 或 `files/`，也严禁把密钥原文打印到标准输出或粘贴进对话。仅 `form = "connector"` 的云端连接器资产允许配置 `auth`、`params` 与 `execution`。

---

## 二、标准五步封装入库 SOP

### 第 1 步：运行 PEP 723 确定性探针提取真实规格

本技能自带三个零外部网络依赖的 PEP 723 探针脚本（位于本 `SKILL.md` 同级的 `probes/` 目录），标准输出仅返回结构化 JSON，诊断信息输出至标准错误：

1. **3D 模型探针（`.glb` / `.gltf` / `.obj` / `.fbx` / `.blend`）**
   ```bash
   uv run --no-project --script skills/zornu-onboarder/probes/probe_3d_blender.py "<raw_model_path>" \
     --preview "<stage_dir>/previews/axis_sheet.png"
   ```
   - 若本机已安装 `blender`，探针自动以 `blender --background --factory-startup --python` 无头解析全格式（含 `.blend` / `.fbx`）；若未安装 `blender`，内置几何引擎直接解析 `.glb` / `.gltf` / `.obj`。
   - 从返回的 JSON 中读取真实的 `vertex_count`、`triangle_count`、`face_count`、`bones`、`animation_duration_sec`、`bbox`、`blake3`，并将 `spatial_profile`（`unit_scale`、`up_axis`、`forward_axis`、`ground_offset`、`host_slots`）直接写入 `asset.json`。
   - 读取生成的 `previews/axis_sheet.png`（叠加彩色 $\pm X, \pm Y, \pm Z$ 坐标轴箭头与网格标尺的 `FRONT / RIGHT / TOP / ISO 3/4` 四视图），核对模型朝向与悬浮/入地偏移并在 `AGENT_GUIDE.md` 中注明。

2. **音视频与图像序列探针（`.mp4` / `.mov` / `.wav` / `.mp3` / `.png` / 序列帧目录）**
   ```bash
   uv run --no-project --script skills/zornu-onboarder/probes/probe_media.py "<raw_media_path>" \
     --preview "<stage_dir>/previews/preview.png"
   ```
   - 提取 `modality`（`video` / `audio` / `2d`）、`width`、`height`、`fps`、`duration_sec`、`sample_rate`、`channels`、`loudness.integrated_lufs`（EBU R128 综合响度）与精确 `blake3`，自动生成视频代表帧或音频波形快照图。

3. **代码结构与密钥剥离探针（`.py` / `.js` / `.mjs` / `.cjs` / `.ts` / `.tsx` 或源码目录）**
   ```bash
   uv run --no-project --script skills/zornu-onboarder/probes/inspect_code_ast.py "<raw_code_path>"
   ```
   - 提取函数签名与默认参数、PEP 723 内联依赖、第三方模块导入、推荐 `driver`（`uv_script` / `blender_python` / `node_script`）、宿主机绝对路径隐患 `path_hazards`、文件精确 `blake3`，以及疑似硬编码凭据的脱敏行号清单 `secret_findings`。

---

### 第 2 步：硬编码密钥剥离与系统密钥库登记（仅针对含凭据脚本）

若 `inspect_code_ast.py` 返回 `"clean_of_secrets": false`：

1. **非破坏剥离到打包目录**：
   ```bash
   uv run --no-project --script skills/zornu-onboarder/probes/inspect_code_ast.py "<raw_code_path>" \
     --strip-to "<stage_dir>/files/<entry_file>" --provider "<provider_id>"
   ```
   探针保持用户源文件不动，将硬编码字面量自动替换为 `os.environ["ZORNU_CRED_..."]`（Python）或 `process.env.ZORNU_CRED_...`（JS/TS），并返回 `suggested_auth` 与脱敏后文件的 `stripped_files[].blake3`。
2. **对齐连接器隔离执行约定**：
   ZORNU 的 `zornu-worker` 在隔离临时目录中启动连接器子进程：
   - **参数输入**：从标准输入 `stdin` 读取 JSON 对象（与 `asset.json` 的 `params` 声明一一对应，类型支持 `int`、`float`、`string`、`bool`）；
   - **密钥注入**：按 `auth.env_map`（格式为 `{"<vault_field>": "ZORNU_CRED_<UPPER_NAME>"}`）将系统密钥库中的凭据注入子进程环境变量；
   - **产物输出**：连接器必须将生成的目标文件写入环境变量 `ZORNU_OUTPUT_PATH` 指定的路径（由后端校验不含密钥后原子发布至外部项目目录）。
   若对 `<stage_dir>/files/<entry_file>` 补充了 `stdin` / `ZORNU_OUTPUT_PATH` 适配代码，修改后重跑一次 `inspect_code_ast.py "<stage_dir>/files"` 以获取最终 `blake3` 并确认 `"clean_of_secrets": true`。
3. **登记凭据服务并引导本机安全录入**：
   通过 MCP 工具 `zornu_connector_call`（或 CLI `zornu cred`）先登记服务，再视需要发起 5 分钟一次性本机表单录入（Agent 全程不经手密钥）：
   ```json
   {
     "action": "cred_define",
     "definition": {
       "provider": "suno",
       "display_name": "Suno 配乐生成服务",
       "fields": ["suno_api_key"],
       "handshake": {
         "url": "https://api.suno.example/v1/account",
         "field": "suno_api_key",
         "header": "Authorization"
       }
     }
   }
   ```
   随后可调用 `{"action": "cred_prompt", "provider": "suno"}` 通知用户在浏览器或本机临时回环页完成密钥保存。

---

### 第 3 步：查询四维标准标签词表归并同义词

编写 `tags` 前，**必须先调用 `zornu_tags_list`**（`{}`）或 CLI `zornu tags` 查询库内现有受控词表（返回按使用量降序排列的 `["题材:交通载具", ...]` 字符串数组）：

- 标签严格采用 `{维度}:{词条}` 格式，仅限四个固定维度：`题材`、`风格`、`氛围`、`特性`。
- 优先复用词表中已有的高频标准词（例如将“跑车 / 轿车 / 载具”统一归并为 `题材:交通载具`，将“带骨骼 / 已蒙皮”统一归并为 `特性:已绑骨骼`，将“低模 / 游戏级面数”归并为 `特性:低面数游戏可用`），仅当现有词条确实无法表达核心语义时才创建简练新词。

---

### 第 4 步：按六角色 × 五形态编写 `asset.json` 与 `AGENT_GUIDE.md`

#### 角色、形态、分类与模态速查

| 字段 | 合法枚举值 |
| :--- | :--- |
| `role`（六角色） | `material`（静态/动态素材）、`template`（多资产工作流模板）、`skill`（AI 创作技能规范）、`generator`（程序化/云端生成器）、`controller`（运动/物理/相机控制器）、`tool`（批处理/质检/转换工具） |
| `form`（五形态） | `solid`（单一成品文件）、`kit`（多文件源码/贴图组件包）、`blueprint`（纯架构/分镜/规则蓝图，允许 `files: []`）、`preset`（参数预设，建议指明 `parent_uid`）、`connector`（带 `auth`/`params`/`execution` 的隔离执行连接器） |
| `category`（六分类） | `角色与物体`、`环境与材质`、`动作与表演`、`镜头与视觉`、`声音与文字`、`制作与工具` |
| `modality`（六模态） | `3d`、`2d`、`audio`、`video`、`code`、`doc` |

#### 标准 `asset.json` 示例（3D 角色与云端连接器对照）

```json
{
  "$schema": "https://zornu.local/schemas/asset.schema.json",
  "id": "biped-courier-rig",
  "version": "1.0.0",
  "name": "雨夜双足机器人角色绑定体",
  "role": "material",
  "form": "solid",
  "modality": "3d",
  "category": "角色与物体",
  "tags": ["题材:工业机械", "风格:赛博朋克", "特性:已绑骨骼", "特性:低面数游戏可用"],
  "summary": "含 Root/Head/Hand 标准骨骼与 1.25 秒步行循环的双足机器人 GLB 模型。",
  "spatial_profile": {
    "unit_scale": 1.0,
    "up_axis": "+Y",
    "forward_axis": "+Z",
    "ground_offset": -0.35,
    "host_slots": {
      "root": "Root",
      "head": "Head",
      "hand_r": "Hand.R"
    }
  },
  "files": [
    {
      "path": "files/robot.glb",
      "blake3": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
    }
  ]
}
```

> **连接器（`form = "connector"`）附加字段约定**：
> ```json
> "auth": {
>   "provider": "suno",
>   "env_map": { "suno_api_key": "ZORNU_CRED_SUNO_API_KEY" }
> },
> "params": {
>   "bpm": { "type": "int", "default": 128, "min": 60, "max": 200, "unit": "bpm" },
>   "mood": { "type": "string", "default": "rainy-synth" }
> },
> "execution": {
>   "driver": "uv_script",
>   "entry": "files/suno_gen.py",
>   "timeout_sec": 120
> }
> ```

#### 三类专项封装规范

1. **多资产工作流模板（`role = "template"`）**
   - 用于沉淀可跨项目复用的整套制作方案（如“三镜雨夜追逐短片工作流”或“Web 3D 街机躲避原型模板”），`form` 通常选 `blueprint`（纯分镜脚手架）或 `kit`（含工程目录骨架与合成脚本）。
   - 在包根目录编写 `dependencies.lock` 锁定配套资产版本（如 `{"assets": ["biped-courier-rig@1.0.0", "vehicle-drift-ctrl@1.0.0"], "runtimes": ["ffmpeg>=6.0.0"]}`），确保导出 `.zornu.zip` 时自动打包完整依赖链。
   - 在 `AGENT_GUIDE.md` 中清晰列出：推荐的项目子目录结构、每个配套资产 `zornu_asset_checkout` 的目标相对路径、各阶段应向 ZORNU 看板推送的 `Checkpoint` 交付物清单。

2. **AI 创作技能规范（`role = "skill"`）**
   - 用于封装运镜调度法则、三渲二灯光规范、分镜提示词矩阵或审美自检清单。
   - 纯规则文档采用 `form = "blueprint"` + `modality = "doc"`（核心内容写入 `AGENT_GUIDE.md` 或 `files/`）；带辅助校验脚本或参考图表的技能包采用 `form = "kit"`。
   - 在 `AGENT_GUIDE.md` 开头写明下游 Agent 检出本技能后的建议挂载位置与生效时机（例如在灯光渲染前核对色温表，或在阶段交片前运行自检）。

3. **项目内已修改副本沉淀回库（`modified` $\rightarrow$ 新版本或派生新包）**
   - 先调用 `zornu_project_index`（`{"project_dir": "<project_dir>"}`）读取 `asset_statuses`，确认目标副本的 `drift_status == "modified"`，记录其来源 `uid`（如 `vehicle-drift-ctrl@1.0.0`）与 `copied_to` 相对路径。
   - 将 `<project_dir>/<copied_to>` 复制到全新的临时打包目录 `<stage_dir>`，剔除运行期产生的临时缓存（`__pycache__`、`node_modules`、构建产物）以及任何只属于原项目的硬编码路径。
   - 对 `<stage_dir>/files` 重跑对应探针（`inspect_code_ast.py` / `probe_3d_blender.py` / `probe_media.py`），确认 `clean_of_secrets: true`、`clean_of_path_hazards: true`，并用最新文件摘要更新 `asset.json` 的 `files` 数组。
   - **版本与血缘规则**：
     - **同资产升级**：保留原 `id` 不变，按语义化版本递增 `version`（破坏接口升主版本 `2.0.0`，新增参数/能力升次版本 `1.1.0`，纯修补升修订号 `1.0.1`），并填写 `"parent_uid": "<id>@<old_version>"` 记录演进来源；
     - **派生新资产或预设**：赋予新语义 `id`（版本从 `1.0.0` 起），将 `"parent_uid"` 指向原 `uid`。
   - 在 `AGENT_GUIDE.md` 中补充本次在真实项目中验证过的调优变更说明。

---

### 第 5 步：校验入库与回读确认

1. 调用 MCP `zornu_asset_register`（`{"folder_path": "<stage_dir_abs_path>"}`）或执行 CLI：
   ```bash
   zornu register "<stage_dir_abs_path>"
   ```
2. 核对返回的 `uid` 与 `content_hash`，调用 `zornu_asset_inspect`（`{"uid": "<id>@<version>", "level": "L1"}`）确认索引字段完整无误，最后删除临时 `<stage_dir>` 目录，向用户汇报入库后的 `uid`、标准标签与关键规格摘要。
