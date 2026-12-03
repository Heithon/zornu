---
name: zornu-producer
description: >-
  在外部视频短片、Web/引擎游戏或混合项目中与 ZORNU 工作台协同制作：渐进检索工作流模板与技能、物理复制资产、主动推送阶段看板节点及消费多模态精准批注返工。
---

# ZORNU 项目协同制作、阶段交片与批注迭代指南（`zornu-producer`）

当协助创作者在本地视频工程、3D 动画工程、Web 游戏或游戏引擎项目中推进制作、汇报阶段小样或根据 ZORNU 看板批注修改作品时，严格遵循以下四步标准闭环。

## 一、协同边界硬规则

1. **物理复制、项目自治**：通过 `zornu_asset_checkout` 复制到项目目录内的资产（`material` / `template` / `skill` / `generator` / `controller` / `tool`）属于当前项目的独立可写副本，可按工程需要自由裁剪与改装，不会污染全局资产库。目标 `dest_rel_path` 应选 `assets/`、`scripts/`、`skills/`、`docs/` 等工程普通子目录（项目根的 `.zornu`、`zornu.json` 及任意层级的 `.git` 受系统保护不可覆盖）；若某副本的 `drift_status == "modified"`，未经用户明确同意严禁传入 `force: true` 覆盖本地改动。
2. **连接器密钥隔离调用**：凡 `form == "connector"` 的云端生成资产，统一通过 `zornu_connector_call`（`action: "call"`）由 ZORNU 后端在隔离进程中注入系统密钥并将结果直接落盘到项目相对路径，严禁索要密钥明文或自行拼装硬编码请求脚本。
3. **顶层 `entries` 严控数量、绝不自启**：向 `zornu.json` 登记的 `entries` **仅限整个项目全局长期复用的 1～2 个总工程入口或本地预览服务**（如 `kind: "file"` 指向主 `.blend` / DCC 工程文件，或 `kind: "command"` 声明明文可读的本地试玩服启动命令，仅供创作者在工作台人工点击启动）。**严禁将阶段说明文档、分层/绑定笔记、参数表或单轮交付物塞入 `entries`**（文字说明直接写入阶段 `summary` 或存放在项目 `docs/` 目录内，常规阶段交片省略 `entries`）。
4. **阶段成果必上看板**：每完成一个可审阅片段、镜头效果或可玩机制，必须导出可视化/可试听交付物并调用 `zornu_project_push` 刷新看板，不得仅在对话框口头描述修改结果。

---

## 二、四步标准制作与审片闭环

### 第 1 步：索引项目、渐进式检索与物理复制（Checkout）

1. **初始化或读取项目快照**
   调用 `zornu_project_index` 注册或读取当前外部项目目录（自动创建或监听 `<project_dir>/zornu.json`）：
   ```json
   {
     "project_dir": "D:/Projects/rain-chase-film",
     "name": "雨夜机器人与漂移短片",
     "project_type": "video"
   }
   ```
   优先检查返回结果中的三项状态：
   - `manifest.timelines` 中已有的任务时间线列表（含 `id`、`name`、`archived`），明确当前任务应归入哪条既有时间线还是新开一条独立任务时间线；
   - `manifest.assets` 中是否存在创作者在网页工作台预先选入的 `"state": "pending"` 待复制资产；
   - `asset_statuses` 中已复制资产的 `drift_status`（`clean` / `modified` / `missing`）。

2. **三级渐进式上下文检索（严控 Token 开销）**
   - **L0 摘要检索（`zornu_asset_search`）**：先搜匹配的 `role: "template"` 工作流方案与 `role: "skill"` 创作技能规范，再按分面条件补齐所需角色、环境、控制器或配乐连接器。每条摘要仅约 60–80 Tokens：
     ```json
     {
       "query": "雨夜 追逐",
       "filters": [
         { "role": { "any": ["template", "skill", "material", "controller"] } },
         { "tags": { "any": ["风格:赛博朋克", "氛围:雨夜"] } }
       ],
       "match_mode": "all",
       "limit": 20
     }
     ```
   - **L1 规格核对（`zornu_asset_inspect`，`level: "L1"`）**：仅对初筛命中的候选资产拉取 `asset.json`，核对 3D 模型的 `spatial_profile`（`unit_scale`、`up_axis`、`forward_axis`、`ground_offset` 贴地补偿与 `host_slots` 骨骼名）、`requirements.runtimes` 或连接器 `params` 范围。
   - **L2 实操指南按需加载（`zornu_asset_inspect`，`level: "L2"`）**：确定采用某资产并准备接入工程时，再读取其 `AGENT_GUIDE.md` 获取调用示例与常见坑位。

3. **执行物理复制与连接器生成**
   - 与创作者确认目录规划（或沿用 `template` 推荐的项目目录布局）后，对选定资产及挂单的 `pending` 资产逐一调用 `zornu_asset_checkout`：
     ```json
     {
       "project_dir": "D:/Projects/rain-chase-film",
       "asset_uid": "vehicle-drift-ctrl@1.0.0",
       "dest_rel_path": "scripts/vehicle",
       "note": "第 2 镜入弯侧滑动力学控制"
     }
     ```
     `checkout` 会自动把 `zornu.json` 中对应的 `pending` 项升级为 `copied` 并记录 `source_hash`。
   - **`skill` 技能资产的灵活融入**：对 `role == "skill"` 的资产执行 `checkout`（例如复制到 `skills/<skill-id>` 或 `docs/skills/<skill-id>`）后，依据该技能 `AGENT_GUIDE.md` 的说明、用户要求与当前工程结构灵活决定应用方式（如吸收其镜头/材质约束指导当前代码编写，或直接运行其包内质检脚本）。
   - **`connector` 云端连接器的隔离调用**：对配乐、配音或图像生成连接器调用 `zornu_connector_call`：
     ```json
     {
       "action": "call",
       "project_dir": "D:/Projects/rain-chase-film",
       "asset_uid": "suno-synth@1.0.0",
       "params": { "bpm": 132, "mood": "rainy-synth" },
       "output": "audio/bgm_shot02.wav"
     }
     ```
     若提示凭据未配置，调用 `{"action": "cred_prompt", "provider": "<provider>"}` 请创作者在本机安全页面录入后再执行 `call`。

---

### 第 2 步：外部工程自由组装与阶段产物导出

在外部工程自有目录中编写场景组装、骨骼驱动、灯光材质或 Web/引擎交互逻辑（保持 `.zornu/` 批注目录只读不篡改）。在每个创作里程碑结束时，按工程类型生成便于人类在 ZORNU 看板一眼审清的多模态产物：

- **视频与动画工程（`video`）**：
  - **关键帧渲染图（`image`）**：导出 `.png` / `.jpg` 代表性构图与光影帧，记录像素宽高 `width` / `height`；
  - **未渲染直出或预览短片（`video`）**：导出浏览器可直接流式播放与逐帧步进的 `.mp4`（H.264 `yuv420p`）或 `.webm`，**务必填入准确的 `fps` 与 `duration_sec`**，保证前端逐帧批注的 `frame` 与 `time_sec` 严格对齐；
  - **声音小样（`audio`）**：导出 `.wav` / `.mp3` 配乐或对白轨，填入 `duration_sec`；
  - **3D 站位或阶段白模（`3d`）**：导出 `.glb` 供看板旋转检视与表面射线打点。
- **游戏与交互工程（`game` / `hybrid`）**：
  - 配置明文可见的 `entries`（例如 `{"kind": "command", "id": "web-demo", "label": "启动街头躲避试玩服", "command": "pnpm dev --port 5173", "url": "http://127.0.0.1:5173"}`）；
  - 同时导出至少 1 张实机关键画面截图或录屏片段，并在 `items` 中加入关联 `entry_id: "web-demo"` 的 `link` 交付物，方便创作者一键试玩并抓拍标注。

---

### 第 3 步：按任务选择时间线并推送阶段看板节点（`zornu_project_push`）

阶段产物就绪后，根据当前具体任务理解选择目标时间线（匹配 `manifest.timelines` 中对应任务的 `id`/`name`，或为新任务直接传入简洁明确的新时间线名称如 `"第 2 镜追逐灯光"`，系统会自动新建并从 `#01` 独立编号），调用 `zornu_project_push` 追加 `Checkpoint` 节点，**并在回复中明确告知创作者本次成果推送到了哪一条时间线（`timeline_name`）及阶段编号（`code`）**：

```json
{
  "project_dir": "D:/Projects/rain-chase-film",
  "timeline": "第 2 镜追逐灯光",
  "title": "第 2 镜 · 侧滑轨迹与雨夜灯光初稿",
  "summary": "完成双足机器人闪避动作、轿车入弯侧滑水花关键帧及 132 BPM 合成器配乐初混。",
  "items": [
    {
      "kind": "video",
      "id": "shot02-preview",
      "title": "第 2 镜直出预览",
      "path": "renders/cp01/shot02_preview.mp4",
      "fps": 24.0,
      "duration_sec": 8.0
    },
    {
      "kind": "image",
      "id": "kf-drift-splash",
      "title": "关键帧 02 · 轿车侧滑水花",
      "path": "renders/cp01/kf_drift_splash.png",
      "width": 1920,
      "height": 1080
    },
    {
      "kind": "audio",
      "id": "bgm-shot02",
      "title": "电子合成配乐小样",
      "path": "audio/bgm_shot02.wav",
      "duration_sec": 15.0
    },
    {
      "kind": "3d",
      "id": "shot02-stage",
      "title": "街口站位场景 GLB",
      "path": "exports/shot02_stage.glb"
    }
  ]
}
```

> **稳定 ID 原则**：同一交付物在相邻阶段的演进中保持语义清晰的 `id`（如 `shot02-preview`、`kf-drift-splash`），便于准确映射批注中的 `item_id`。
>
> **严禁往 `entries` 堆叠文档**：常规阶段推送请直接省略 `entries` 字段；仅在首次登记项目唯一主工程或 Web/引擎试玩服务命令时传入 1～2 个全局入口，切勿把各阶段或各模型的 Markdown 说明文档追加进 `entries`。

---

### 第 4 步：拉取多模态精准批注、定点返工与资产回流

当创作者在看板完成审片并要求按批注修改时：

1. **拉取待处理批注（先保持 `open` 状态）**
   调用 `zornu_project_pull_feedback`：
   ```json
   {
     "project_dir": "D:/Projects/rain-chase-film",
     "checkpoint_id": "<target_checkpoint_id>",
     "mark_resolved": false
   }
   ```
   仅过滤处理 `"status": "open"` 的批注条目（按 `seq_num` `#1, #2...` 顺序核对）。

2. **双图视觉对照 + 四类强类型锚点精确定位**
   - **必读双图**：凡批注条目包含非空的 `raw_snapshot_path` 与 `marked_snapshot_path`，**必须同时读取原图与带 `#N` 红色编号框/箭头/涂鸦的合成标注图**，将画面视觉位置与 `anchor` 数值交叉印证，杜绝理解偏差。
   - **按 `anchor.kind` 精确换算工程修改量**：
     - `spatial2d`（图片、Demo 抓拍或视频单帧）：
       - 若含 `video_frame: { frame, time_sec }`，先锁定工程时间轴的第 `frame` 帧（`time_sec` 秒）；
       - 归一化坐标 `x, y, w, h` 均在 `[0.0, 1.0]` 区间（左上角为 `(0, 0)`，换算像素坐标 `px = round(x * width)`、`py = round(y * height)`）：
         - `pin` / `rect` / `arrow` / `pen`：定位需调整的物体、穿模部位、过曝灯箱或 UI 遮挡区域；
         - `eyedropper`：结合采样点 `(x, y)` 的实测色值 `hex`（`#RRGGBB`）与明度 `luminance_pct`（`0–100`）定量调整曝光、Shader 粗糙度或补光强度；
         - `ruler`：依据两点像素距离 `pixel_len` 与画面占比 `frame_ratio_pct` 定量缩放间距、字号或景别比例。
     - `video_range`：仅对 `[start_sec, end_sec]`（`[start_frame, end_frame]`）区间内的动画曲线、运镜速度或物理模拟关键帧做局部修正，保持其余段落稳定。
     - `audio_range`：精准在 `[start_sec, end_sec]` 秒数区间施加包络压限（Ducking）、增益调整或音效对齐。
     - `surface3d`：直接在 3D 场景中定位 `mesh_name` 网格对象及其模型局部坐标 `local_xyz`（辅以世界坐标 `world_xyz`、表面法线 `normal` 与审视角度 `camera_orbit`），定点修复该部件的穿模、碰撞盒、UV 或挂点偏移。

3. **推送修订节点并闭环标记 `resolved`**
   - 完成所有 `open` 批注对应的工程修改并重新导出交付物；
   - 先调用 `zornu_project_push` 推送新阶段节点（在 `summary` 中按 `#1`、`#2` 标号列出修改结果供创作者对比回溯）；
   - 新节点成功推送后，再调用 `zornu_project_pull_feedback` 将本轮已解决批注标记归档：
     ```json
     {
       "project_dir": "D:/Projects/rain-chase-film",
       "checkpoint_id": "<reviewed_checkpoint_id>",
       "mark_resolved": true
     }
     ```

4. **识别实战调优成果并衔接回流（`zornu-onboarder`）**
   在里程碑收尾或跨项目复用前，若 `zornu_project_index` 显示项目中的控制器、工具脚本或材质蓝图处于 `drift_status == "modified"` 且已在当前作品验证稳定，主动询问创作者是否切换执行 `zornu-onboarder`，将其沉淀为新版本（如 `1.1.0`）或封装为新的 `template` 工作流方案供后续视频与游戏工程直接复用。
