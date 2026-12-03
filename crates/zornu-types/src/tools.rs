use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    AssetForm, AssetRole, AssetUid, Category, CheckpointId, ControlledTag, DeliverableItem,
    Modality, ProjectEntry, ProjectType, SafeRelPath, TagFacet,
};

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum Selection<T> {
    Is(T),
    Any(Vec<T>),
    All(Vec<T>),
    Exclude(Vec<T>),
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum AssetFilter {
    Role(Selection<AssetRole>),
    Form(Selection<AssetForm>),
    Modality(Selection<Modality>),
    Category(Selection<Category>),
    Tags(Selection<ControlledTag>),
    ProjectUse(Selection<bool>),
}

#[derive(Debug, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum MatchMode {
    #[default]
    All,
    Any,
}

#[derive(Debug, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct SearchRequest {
    #[ts(optional = nullable)]
    pub query: Option<String>,
    #[ts(optional = nullable)]
    pub role: Option<AssetRole>,
    #[ts(optional = nullable)]
    pub form: Option<AssetForm>,
    #[ts(optional = nullable)]
    pub modality: Option<Modality>,
    #[ts(optional = nullable)]
    pub category: Option<Category>,
    #[ts(optional = nullable)]
    pub tags: Option<Vec<ControlledTag>>,
    #[ts(optional = nullable)]
    pub filters: Option<Vec<AssetFilter>>,
    #[ts(optional = nullable)]
    pub match_mode: Option<MatchMode>,
    #[ts(optional = nullable)]
    pub limit: Option<u32>,
    #[ts(optional = nullable)]
    pub offset: Option<u32>,
}

#[derive(Debug, Default, Serialize, Deserialize, JsonSchema, TS)]
pub enum InspectLevel {
    #[default]
    L1,
    L2,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct InspectRequest {
    pub uid: AssetUid,
    #[ts(optional = nullable)]
    pub level: Option<InspectLevel>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct TagsRequest {
    #[ts(optional = nullable)]
    pub facet: Option<TagFacet>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct RegisterRequest {
    pub folder_path: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct CheckoutRequest {
    pub project_dir: String,
    pub asset_uid: AssetUid,
    pub dest_rel_path: SafeRelPath,
    #[ts(optional = nullable)]
    pub note: Option<String>,
    #[ts(optional = nullable)]
    pub force: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
pub struct CheckoutReceipt {
    pub uid: AssetUid,
    pub copied_to: SafeRelPath,
    pub source_hash: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ProjectIndexRequest {
    pub project_dir: String,
    #[ts(optional = nullable)]
    pub name: Option<String>,
    #[ts(optional = nullable)]
    pub project_type: Option<ProjectType>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ProjectPushRequest {
    pub project_dir: String,
    /// 目标时间线 ID 或任务时间线名称；匹配已有时间线或自动按该名称新建任务时间线，省略时归入默认活跃时间线。
    #[ts(optional = nullable)]
    pub timeline: Option<String>,
    pub title: String,
    pub summary: String,
    pub items: Vec<DeliverableItem>,
    #[ts(optional = nullable)]
    pub entries: Option<Vec<ProjectEntry>>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct PullFeedbackRequest {
    pub project_dir: String,
    #[ts(optional = nullable)]
    pub checkpoint_id: Option<CheckpointId>,
    #[ts(optional = nullable)]
    pub mark_resolved: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct CredentialHandshake {
    pub url: String,
    pub field: String,
    pub header: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct CredentialDefinition {
    pub provider: String,
    pub display_name: String,
    pub fields: Vec<String>,
    #[ts(optional = nullable)]
    pub handshake: Option<CredentialHandshake>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ConnectorRequest {
    Call(ConnectorCall),
    CredDefine(DefineCredential),
    CredPrompt(PromptCredential),
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ConnectorCall {
    pub project_dir: String,
    pub asset_uid: AssetUid,
    #[serde(default)]
    #[ts(as = "Option<_>", optional)]
    pub params: BTreeMap<String, serde_json::Value>,
    pub output: SafeRelPath,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct DefineCredential {
    pub definition: CredentialDefinition,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct PromptCredential {
    pub provider: String,
}

/// REST、CLI 与两种 MCP 传输共用的九个操作。
#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "name", content = "arguments")]
pub enum ToolCall {
    #[serde(rename = "zornu_asset_search")]
    Search(SearchRequest),
    #[serde(rename = "zornu_asset_inspect")]
    Inspect(InspectRequest),
    #[serde(rename = "zornu_tags_list")]
    TagsList(TagsRequest),
    #[serde(rename = "zornu_asset_register")]
    Register(RegisterRequest),
    #[serde(rename = "zornu_asset_checkout")]
    Checkout(CheckoutRequest),
    #[serde(rename = "zornu_project_index")]
    ProjectIndex(ProjectIndexRequest),
    #[serde(rename = "zornu_project_push")]
    ProjectPush(ProjectPushRequest),
    #[serde(rename = "zornu_project_pull_feedback")]
    PullFeedback(PullFeedbackRequest),
    #[serde(rename = "zornu_connector_call")]
    Connector(ConnectorRequest),
}
