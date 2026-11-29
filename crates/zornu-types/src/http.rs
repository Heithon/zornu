use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    AssetForm, AssetRole, AssetUid, Auth, Category, CheckpointId, ControlledTag, DeliverableItem,
    Driver, Modality, ProjectEntry, SpatialProfile,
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
    pub title: String,
    pub summary: String,
    pub items: Vec<DeliverableItem>,
    #[ts(optional = nullable)]
    pub entries: Option<Vec<ProjectEntry>>,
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
