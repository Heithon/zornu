---
name: seed-asset-packaging
description: >-
  当封装 ZORNU 内置种子资产、多资产工作流模板（template），或执行「视频短片 + Web 游戏」跨项目端到端联调验收时使用，确保在隔离的 ZORNU_HOME 中完成规格提取、标签归并、物理复制、阶段看板推送与多模态批注闭环。
---

# 内置种子资产封装与隔离环境联调（Seed Asset Packaging）

## 环境隔离硬规则（防跨命令环境变量丢失）

每次 Shell 工具调用均运行在独立新进程中，单独执行 `$env:ZORNU_HOME = ...` 不会保留到后续命令。因此每次调用 `zornu` CLI、启动测试服务或运行联调脚本时，**必须在同一条命令或同一个自包含脚本内显式指定 `ZORNU_HOME` 指向 `.tmp/zornu_home/<case>`**，严禁污染本机默认的 `~/.zornu` 目录。

## 封装与联调步骤

1. **规格提取与密钥静态检查**
   - 对原始 3D 模型、音视频或代码模块运行 `skills/zornu-onboarder/probes/` 下的解析脚本，获取真实包围盒尺寸、彩色坐标轴四视图（写入 `previews/`）或媒体参数。
   - 确认包内文件无硬编码 API 密钥；仅云端 `connector` 资产在 `asset.json` 中按需配置 `auth`、`params` 与 `execution`。
2. **编写标准自包含资产包**
   - 通过隔离环境下的 CLI / MCP 查询四维标准分面标签词表（`题材:`、`风格:`、`氛围:`、`特性:`），优先映射既有标准词以避免同义词膨胀。
   - 在单一资产文件夹内补齐符合 `asset.schema.json` 的 `asset.json`、面向 Agent 实操的 `AGENT_GUIDE.md`、`previews/` 与 `files/`（`preset` 需锁定确切父资产 `parent_uid`），确保不存在任何指向包外的本地路径引用。
3. **隔离入库与导出还原验证**
   - 在同一隔离 `ZORNU_HOME` 命令内调用 `zornu register <folder>` 完成 BLAKE3 完整性校验与入库；将资产导出为 `.zornu.zip` 并在另一全新隔离目录导入，断言哈希与依赖检查一致。
4. **双项目阶段看板与批注闭环联调（集成验收时执行）**
   - 在临时外部项目目录调用 `zornu checkout` 物理复制工作流 `template` 与所需资产，核对项目 `zornu.json` 的 `used_assets` 与 `source_hash`。
   - 调用 `zornu push` 追加包含视频、关键帧截图、音频、3D 模型或 Demo 入口的阶段节点 `checkpoint`，验证索引同步与看板刷新。
   - 提交多模态批注双图（`.zornu/feedback/<cp_id>/` 原图与带 `#N` 红框合成图 + `FeedbackAnchor`），验证 `zornu feedback` 拉取准确；修改项目内资产拷贝后验证识别 `modified` 状态并可重新打包注册为新版本。

## 验证门禁

全部种子资产与工作流模板通过 `register` 结构、标准标签与零明文密钥校验，联调断言通过，且本机默认 `~/.zornu` 目录未被创建或修改。
