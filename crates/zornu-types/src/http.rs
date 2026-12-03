use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    AssetForm, AssetRole, AssetUid, Auth, Category, CheckpointId, ControlledTag, DeliverableItem,
    Driver, FeedbackStatus, Modality, ProjectEntry, SafeRelPath, SpatialProfile,
};

/// 从本机选择一份自包含分享归档导入资产库。
#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ArchiveImportRequest {
    pub archive_path: String,
}

/// 将一个已入库版本加入项目的待复制清单。
#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct StageAssetRequest {
    pub uid: AssetUid,
    #[ts(optional = nullable)]
    pub note: Option<String>,
}

/// 在当前项目发布一个新的阶段节点。
#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct CheckpointRequest {
    /// 目标时间线 ID 或任务时间线名称；不存在时自动新建同名时间线。
    #[ts(optional = nullable)]
    pub timeline: Option<String>,
    pub title: String,
    pub summary: String,
    pub items: Vec<DeliverableItem>,
    #[ts(optional = nullable)]
    pub entries: Option<Vec<ProjectEntry>>,
}

/// 在项目下新建一条任务时间线。
#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct CreateTimelineRequest {
    pub name: String,
}

/// 重命名或归档/恢复一条任务时间线。
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct UpdateTimelineRequest {
    #[ts(optional = nullable)]
    pub name: Option<String>,
    #[ts(optional = nullable)]
    pub archived: Option<bool>,
}

/// 拉取或批量解决一个项目的批注。
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct FeedbackQuery {
    #[ts(optional = nullable)]
    pub checkpoint_id: Option<CheckpointId>,
    #[serde(default)]
    #[ts(as = "Option<_>", optional)]
    pub mark_resolved: bool,
}

/// 修改已提交批注的解决状态（单条或按阶段节点批量更新）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct UpdateFeedbackStatusRequest {
    pub status: FeedbackStatus,
}

/// SSE 的本机填写页路径；密钥由用户直接提交给该页。
#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
pub struct CredentialPromptEvent {
    pub url: String,
}

/// 经工作台人工确认后启动项目入口，核对确认时的工作目录与入口快照防篡改。
#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct LaunchEntryRequest {
    pub workspace_dir: String,
    pub entry: ProjectEntry,
}

/// 资产库总量、当前检索命中数及各维度选项计数（由 SQLite 聚合，不受分页上限截断）。
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema, TS)]
pub struct AssetStats {
    pub total: u32,
    pub matched: u32,
    pub by_role: BTreeMap<AssetRole, u32>,
    pub facets: BTreeMap<String, u32>,
}

/// 项目内媒体文件的真实帧率、时长、像素尺寸与逐帧显示时间戳探测结果。
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema, TS)]
pub struct MediaProbe {
    #[ts(optional = nullable)]
    pub fps: Option<f64>,
    #[ts(optional = nullable)]
    pub duration_sec: Option<f64>,
    #[ts(optional = nullable)]
    pub width: Option<u32>,
    #[ts(optional = nullable)]
    pub height: Option<u32>,
    /// 按显示顺序升序排列的逐帧起始时间戳（秒），供变帧率（VFR）视频精确换算帧号与逐帧步进。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<f64>>", optional)]
    pub frame_pts: Vec<f64>,
}

/// 原始文件拖放封装时检测到的主类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "lowercase")]
pub enum OnboardKind {
    #[serde(rename = "3d")]
    Model3d,
    Media,
    Code,
    Doc,
}

/// 源码静态扫描发现的脱敏凭据位置与环境变量替换预览（严禁包含密钥明文）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct SecretFinding {
    pub file: String,
    pub line: u32,
    pub variable: String,
    pub field_name: String,
    pub suggested_env: String,
    pub replacement: String,
    pub redacted_preview: String,
}

/// 同义标签归并记录（alias -> 标准受控词条）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct TagMerge {
    pub alias: String,
    pub canonical: ControlledTag,
}

/// 原始单文件探针分析与受控标签建议报告。
#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
pub struct OnboardProbeReport {
    pub session_id: String,
    pub file_name: String,
    #[serde(default)]
    pub companion_files: Vec<String>,
    #[ts(type = "number")]
    pub size_bytes: u64,
    pub kind: OnboardKind,
    pub suggested_id: String,
    pub suggested_name: String,
    pub role: AssetRole,
    pub form: AssetForm,
    pub modality: Modality,
    pub category: Category,
    pub summary: String,
    pub tags: Vec<ControlledTag>,
    pub merged_tags: Vec<TagMerge>,
    pub tag_aliases: BTreeMap<String, ControlledTag>,
    #[ts(optional = nullable)]
    pub preview_url: Option<String>,
    #[ts(optional = nullable)]
    pub spatial_profile: Option<SpatialProfile>,
    #[ts(optional = nullable)]
    pub vertex_count: Option<u32>,
    #[ts(optional = nullable)]
    pub triangle_count: Option<u32>,
    #[ts(optional = nullable)]
    pub bone_count: Option<u32>,
    pub secret_findings: Vec<SecretFinding>,
    #[ts(optional = nullable)]
    pub suggested_auth: Option<Auth>,
    #[ts(optional = nullable)]
    pub suggested_driver: Option<Driver>,
}

/// 3D 原始模型在导入确认阶段调整朝向并重绘四视图标尺图。
#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct OnboardReorientRequest {
    pub up_axis: String,
    pub forward_axis: String,
    #[serde(default)]
    #[ts(as = "Option<_>", optional)]
    pub yaw_quarters: u8,
}

/// 确认原始资产规格、标签与密钥剥离后组装自包含包并注册入库。
#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct OnboardCommitRequest {
    pub id: String,
    pub version: String,
    pub name: String,
    pub role: AssetRole,
    pub form: AssetForm,
    pub modality: Modality,
    pub category: Category,
    pub tags: Vec<ControlledTag>,
    pub summary: String,
    #[ts(optional = nullable)]
    pub spatial_profile: Option<SpatialProfile>,
    #[ts(optional = nullable)]
    pub provider: Option<String>,
    #[ts(optional = nullable)]
    pub provider_display_name: Option<String>,
    #[ts(optional = nullable)]
    pub env_field_map: Option<BTreeMap<String, String>>,
    #[serde(default)]
    #[ts(as = "Option<_>", optional)]
    pub overwrite_provider: bool,
    #[serde(default)]
    #[ts(as = "Option<_>", optional)]
    pub strip_secrets: bool,
}

/// 本机桌面快捷方式、开始菜单入口、开机后台自启与自动更新状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct DesktopSettings {
    /// 登录系统时在后台静默启动 `zornu serve`。
    pub autostart: bool,
    /// 桌面是否已创建「ZORNU 工作台」快捷方式。
    pub desktop_shortcut: bool,
    /// 开始菜单 / 启动台是否已创建「ZORNU 工作台」入口。
    pub start_menu_shortcut: bool,
    /// 点击快捷方式时是否优先以无地址栏的独立应用窗口打开。
    pub app_window: bool,
    /// 打开工作台时是否自动检查版本更新。
    pub check_updates: bool,
    /// 当前运行的可执行文件绝对路径。
    pub binary_path: String,
    /// 当前中央资产母库目录（`ZORNU_HOME`）。
    pub data_home: String,
    /// 当前工作台本机访问地址。
    pub workbench_url: String,
}

/// 更新本机桌面入口、开机自启或版本自动检查偏好。
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct DesktopSettingsPatch {
    #[ts(optional = nullable)]
    pub autostart: Option<bool>,
    #[ts(optional = nullable)]
    pub desktop_shortcut: Option<bool>,
    #[ts(optional = nullable)]
    pub start_menu_shortcut: Option<bool>,
    #[ts(optional = nullable)]
    pub app_window: Option<bool>,
    #[ts(optional = nullable)]
    pub check_updates: Option<bool>,
}

/// 资产详情弹窗内的单张例图条目（来自包内 `previews/`、`files/` 或用户补充的 `extra/`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct AssetPreviewItem {
    /// 例图唯一键（如 `"previews/preview.png"`、`"files/albedo.png"` 或 `"extra/shot.png"`）。
    pub key: String,
    /// 展示名称。
    pub label: String,
    /// 来源：`"package"`（包内自带）或 `"extra"`（用户补充例图）。
    pub source: String,
    /// 可直接用于 `<img>` 的相对 URL。
    pub url: String,
    /// 当前是否为资产卡片的封面主图。
    pub is_primary: bool,
}

/// 资产详情扩展数据：本地目录路径、例图画廊、文件大小与依赖列表。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct AssetDetailInfo {
    /// 资产包在本机母库中的绝对目录路径。
    pub storage_dir: String,
    /// 当前生效的主图键（无例图时为 `None`）。
    #[ts(optional = nullable)]
    pub primary_key: Option<String>,
    /// 全部可查看并支持设为主图的例图列表。
    pub previews: Vec<AssetPreviewItem>,
    /// 包内各相对路径文件的字节大小。
    #[ts(type = "Record<string, number>")]
    pub file_sizes: BTreeMap<String, u64>,
    /// `dependencies.lock` 中锁定的子资产列表。
    pub dependencies: Vec<AssetUid>,
}

/// 指定或重置资产封面主图请求。
#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct SetPrimaryPreviewRequest {
    /// 目标例图 `key`；传空字符串表示恢复默认封面顺序。
    pub key: String,
}

/// 在操作系统文件管理器中打开资产目录或定位指定文件。
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct RevealAssetRequest {
    #[ts(optional = nullable)]
    pub rel_path: Option<SafeRelPath>,
}

/// 系统设置中允许一键在文件管理器中打开的受控本机路径目标。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum SystemPathTarget {
    /// 中央资产母库目录（`ZORNU_HOME`）。
    DataHome,
    /// 当前运行的可执行程序所在目录（并选中程序文件）。
    BinaryLocation,
}

/// 在系统文件管理器中打开受控本机运行路径请求。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct RevealSystemPathRequest {
    pub target: SystemPathTarget,
}

/// 文件管理器打开结果回执（区分真实弹窗成功与隔离桌面受限回退）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct RevealReceipt {
    /// 是否已在用户可见桌面拉起系统文件管理器窗口。
    pub opened: bool,
    /// 目标目录或文件的规范化本机绝对路径。
    pub path: String,
    /// 未能直接拉起窗口时的环境原因说明。
    #[ts(optional = nullable)]
    pub reason: Option<String>,
}

/// 快速编辑已入库资产的名称、简介、角色、分类、受控标签或 `AGENT_GUIDE.md` 文档。
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct AssetMetadataPatch {
    #[ts(optional = nullable)]
    pub name: Option<String>,
    #[ts(optional = nullable)]
    pub summary: Option<String>,
    #[ts(optional = nullable)]
    pub role: Option<AssetRole>,
    #[ts(optional = nullable)]
    pub category: Option<Category>,
    #[ts(optional = nullable)]
    pub tags: Option<Vec<ControlledTag>>,
    #[ts(optional = nullable)]
    pub guide: Option<String>,
}
