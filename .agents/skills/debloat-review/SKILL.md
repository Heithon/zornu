---
name: debloat-review
description: >-
  在完成 ZORNU 核心模块（zornu-core / zornu-worker / zornu-server）或前端工作台较大改动后使用，沿真实调用链清理重复校验、单实现包装与静默吞错代码。
---

# 代码反膨胀与边界审查（Debloat Review）

从外部真实入口选定一条完整调用链，标出不可信数据首次完成解析的位置，逐层向下排查并清理以下冗余实现。

## 审查清单

1. **严守四大解析边界（Parse, Don't Validate）**
   - ZORNU 仅在四处解析不可信输入：① 外部资产目录与 `.zornu.zip` 导入（`store`）；② CLI / REST / MCP 请求与批注双图上传（`server / cli`）；③ 外部项目 `zornu.json` 读取与媒体相对路径拼接（`indexer / server`）；④ 外部子进程输出与云端 API 响应（`worker`）。
   - 一旦解析为内部强类型（如 `AssetManifest`、`ProjectManifest`、`FeedbackAnchor`、`SafeRelPath`），下游直接信任其不变量，删除内部重复的判空、长度、范围或正则校验。
2. **移除单实现抽象与纯透传层**
   - 删除仅有一个具体实现的 `Trait`、`Factory`、Builder 或只做参数转发的包装函数，调用方直接依赖具体结构体或函数。
   - 操作系统差异（如 Windows `JobObject` 与 Unix `PGID`）直接使用 `#[cfg(...)]` 编译期静态分发，不引入多余的运行时动态抽象。
3. **消除静默吞错与通配符掩盖**
   - 内部枚举显式穷尽匹配所有分支（配合 `unreachable_patterns = "deny"`），不用 `_ =>` 默认分支掩盖新增状态。
   - 删除无业务依据的 `unwrap_or_default()`、吞掉错误的空 `catch` 或猜测式自动重试；底层返回明确的 `thiserror` 领域错误，在 CLI / HTTP / MCP 边界补充上下文。
4. **核对前端类型访问与视觉规范（`ui/`）**
   - 对 `ts-rs` 生成的非空字段直接访问，删除多余的 `?.` / `??` 防御判断（确保通过 `@typescript-eslint/no-unnecessary-condition`）。
   - 组件状态聚焦资产检索查阅、多项目阶段看板与多模态批注交互，样式遵循 `ui/AGENTS.md` 的三栏布局、纯色扁平按钮与淡红底细红边选中规范。
5. **收敛冗余测试样板**
   - 保留边界解析测试与真实业务分叉测试，合并在下游多层重复排列同一非法输入的样板用例。

## 验证门禁

运行 `just check` 与受影响模块的 `just test`，确认编译、Clippy、TS/ESLint 全绿且外部行为与副作用保持一致。
