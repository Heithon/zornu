---
name: platform-sandbox-verify
description: >-
  当修改 ZORNU 的物理复制（checkout）、项目监听与媒体流（indexer / server）、批注双图落盘（feedback）、显式启动器（launcher）、进程监管（supervisor）、连接器隔离调用（sandbox）、系统密钥库（vault）或日志脱敏（scrubber）时使用，验证目录防逃逸、本地修改保护、子进程树清理与密钥零泄漏。
---

# 本地安全边界与进程密钥红队验证（Platform Sandbox Verify）

对照开发文档第 5、10 节，在一次性系统临时目录与合成假密钥（如 `sk-zornu-redteam-998877`）上运行受改动影响的安全回归，严禁触碰用户真实项目目录或系统正式密钥条目。

## 回归检查项

1. **资产物理复制与本地修改保护（`checkout`）**
   - 普通用户权限下将测试资产复制到临时项目子目录，断言文件只读位已清除、`source_hash` 已记录且初始对账状态为 `clean`。
   - 修改项目内任意拷贝文件后，断言对账状态变为 `modified`；此时不传 `force = true` 再次执行同路径复制必须拒绝覆盖并返回明确冲突错误。
2. **项目目录围栏、批注落盘与 `entries` 零自动执行（`indexer / server / feedback / launcher`）**
   - 在临时项目目录内创建指向项目外部敏感文件的符号链接，并构造含 `..` 及 URL 编码的越界路径请求 `/api/projects/{id}/files/{*rel}`，断言经 `dunce::canonicalize` 前缀校验后 100% 返回 `403` 或 `400`；合法媒体请求断言正常响应 `206 Partial Content` Range 流。
   - 向批注接口上传非 PNG 字节流或含路径穿越的 `checkpoint_id`，断言被拒绝且不会在 `<workspace_dir>/.zornu/feedback/` 之外写入任何文件。
   - 索引或刷新包含 `command` 类 `entries` 的 `zornu.json` 时，断言外部命令执行次数为 `0`；不携带本机前端头 `X-Zornu-UI: 1` 请求启动接口必须被拒，且 MCP 工具集绝不暴露 `entries` 命令执行接口。
3. **子孙进程树完整清理（`supervisor / launcher / sandbox`）**
   - 使用会派生父、子、孙三层进程并将各自 PID 写入临时文件的测试夹具，分别通过连接器调用取消入口与项目开发服停止入口触发终止，断言 `100 ms` 内全部子孙 PID 从操作系统进程表彻底消失。
4. **API 密钥流式脱敏零泄漏（`vault / scrubber`）**
   - 将合成假密钥故意跨缓冲区边界分片输出至子进程 `stdout / stderr` 与异常信息中；调用结束后全量扫描日志、SQLite 数据库文件、SSE 广播流与 MCP 返回载荷，断言该密钥明文出现次数为 `0`。

## 验证门禁

将随实现落地的安全回归测试挂载至 `just test-redteam`，运行 `just test-redteam` 与 `just test` 全部通过。
