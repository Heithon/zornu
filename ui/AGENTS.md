# Web 工作台

- React 19、TypeScript 5.7 严格模式、Vite 6、Tailwind v4、`lucide-react`。执行 `pnpm --dir ui check` 或根目录的 `just check`。
- 业务类型从 `src/types/generated/` 导入，契约变更回到 `crates/zornu-types`。对生成类型按其可空性直接访问。
- 视觉与交互遵循开发文档第 6 节、需求文档第 8 节与 `docs/zornu原型设计.html`：采用 `100vw × 100vh` 全宽左对齐三栏桌面骨骼（`208px` 左轨管理资产库与本地多项目 `zornu.json` 索引 + 自适应主舞台支持「资产库 5 档无级缩放网格/高密列表」与「项目单节点多模态成果看板 + 多模态精准批注画板 + 项目内搜索添加资产悬浮面板」 + `368px` 常驻右栏承载「资产检视与多项目搜索勾选浮层」及「圆点串联阶段时间轴 / 待修改批注列表 / 项目资产」），原生接入 `docs/assets/ZORNU-logo-and-mascot/` 切角字标与「恶魔海马」分层骨骼动态 IP。
- 维持 92%+ 黑白纸石大基调（浅色深石墨字 `#1D1E22` 配无影棚石白预览底 `#E8EAEF`），以低饱和雅致绛红（`--brand: #A83E42 / #C86B6E`，不扎眼、零彩色阴影晕影）点睛主按钮与进度游标，并与偏暖铁锈铜褐错误色（`--danger: #AD5628 / #D68258`）严格区分；**选中卡片与条目统一采用淡红底色（`#FCF4F4 / #241C1E`）配 `1px` 柔和细红边框（`--brand-border`），标题保持常规墨色不变色**。
- 全站图标统一使用 `lucide-react`（零 Emoji）；严格遵循同心圆角（$R_{\text{inner}} = R_{\text{outer}} - p$）与克制微质感（`0px` 阴影细线描边、滚动顶梁克制毛玻璃，**所有按钮采用纯色扁平色块，严禁渐变**）；执行 `11px / 12px / 13px` 专业工具字号阶梯，数值与版本号绑定 `JetBrains Mono` 与 `tabular-nums`。
- 业务数据接入后使用 React Query 管理服务端状态，根据 SSE 事件精确 `invalidateQueries`。3D 视口卸载时释放几何体、材质与监听器，按 60 fps 目标验收。
