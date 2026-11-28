use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::{
    AssetUid, ControlledTag, SafeRelPath,
    boundary::{RESERVED_ID, SAFE_ID, VERSION, asset_version, safe_id},
};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema, TS,
)]
#[serde(rename_all = "lowercase")]
pub enum AssetRole {
    Material,
    Template,
    Skill,
    Generator,
    Controller,
    Tool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "lowercase")]
pub enum AssetForm {
    Solid,
    Kit,
    Blueprint,
    Preset,
    Connector,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "lowercase")]
pub enum Modality {
    #[serde(rename = "3d")]
    Model3d,
    #[serde(rename = "2d")]
    Image2d,
    Audio,
    Video,
    Code,
    Doc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub enum Category {
    #[serde(rename = "角色与物体")]
    Characters,
    #[serde(rename = "环境与材质")]
    Environment,
    #[serde(rename = "动作与表演")]
    Motion,
    #[serde(rename = "镜头与视觉")]
    Visuals,
    #[serde(rename = "声音与文字")]
    Sound,
    #[serde(rename = "制作与工具")]
    Production,
}

/// 资产检索返回的 L0 摘要，标签已经归并到索引词表。
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct AssetSummary {
    pub id: String,
    pub version: String,
    pub name: String,
    pub role: AssetRole,
    pub form: AssetForm,
    pub modality: Modality,
    pub category: Category,
    pub tags: Vec<ControlledTag>,
    pub summary: String,
    pub project_count: u32,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct AssetFile {
    pub path: SafeRelPath,
    pub blake3: String,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Requirements {
    pub runtimes: Vec<String>,
    pub env_os: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Auth {
    pub provider: String,
    #[serde(default)]
    pub env_map: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(untagged)]
pub enum HostSlot {
    Node(String),
    Nodes(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct SpatialProfile {
    pub unit_scale: f64,
    pub up_axis: String,
    pub forward_axis: String,
    pub ground_offset: f64,
    #[ts(optional = nullable)]
    pub host_slots: Option<BTreeMap<String, HostSlot>>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Parameter {
    #[serde(rename = "type")]
    pub kind: String,
    pub default: Value,
    #[ts(optional = nullable)]
    pub min: Option<f64>,
    #[ts(optional = nullable)]
    pub max: Option<f64>,
    #[ts(optional = nullable)]
    pub step: Option<f64>,
    #[ts(optional = nullable)]
    pub unit: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum Driver {
    UvScript,
    BlenderPython,
    NodeScript,
    Binary,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Execution {
    pub driver: Driver,
    pub entry: SafeRelPath,
    #[ts(optional = nullable)]
    pub timeout_sec: Option<u32>,
}

/// 自包含标准资产包的元数据、空间规格与连接器调用约定。
#[derive(Debug, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct AssetManifest {
    /// 编辑器使用的 JSON Schema 地址。
    #[serde(rename = "$schema")]
    #[ts(optional = nullable)]
    pub schema: Option<String>,
    /// 跨版本稳定的资产标识。
    #[serde(with = "safe_id")]
    #[schemars(with = "String", extend("pattern" = SAFE_ID.as_str(), "not" = {"pattern": RESERVED_ID.as_str()}))]
    #[ts(as = "String")]
    pub id: String,
    /// 当前资产语义化版本。
    #[serde(with = "asset_version")]
    #[schemars(with = "String", extend("pattern" = VERSION.as_str()))]
    #[ts(as = "String")]
    pub version: String,
    /// 资产在工作台中的显示名称。
    pub name: String,
    /// 资产在创作流程中的功能角色（含工作流模板与 AI 技能）。
    pub role: AssetRole,
    /// 自包含包内载荷形态。
    pub form: AssetForm,
    /// 主要文件格式类别。
    pub modality: Modality,
    /// 资产所属的六大分类。
    pub category: Category,
    /// 题材、风格、氛围与特性四维分面标签。
    pub tags: Vec<ControlledTag>,
    /// 检索列表展示的一句话摘要。
    pub summary: String,
    /// 预设关联的父资产或派生来源 `id@version`。
    #[ts(optional = nullable)]
    pub parent_uid: Option<AssetUid>,
    /// 3D 资产的坐标系、贴地偏移与骨骼节点映射。
    #[ts(optional = nullable)]
    pub spatial_profile: Option<SpatialProfile>,
    /// 外部运行时与操作系统要求。
    #[ts(optional = nullable)]
    pub requirements: Option<Requirements>,
    /// 云端连接器依赖的系统密钥服务标识与环境变量映射。
    #[ts(optional = nullable)]
    pub auth: Option<Auth>,
    /// 云端连接器调用参数定义（常规资产无需配置）。
    #[ts(optional = nullable)]
    pub params: Option<BTreeMap<String, Parameter>>,
    /// 云端连接器由后端隔离注入密钥执行时的脚本配置。
    #[ts(optional = nullable)]
    pub execution: Option<Execution>,
    /// 包内文件相对路径与 BLAKE3 摘要。
    pub files: Vec<AssetFile>,
}
