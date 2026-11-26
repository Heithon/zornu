use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{AssetUid, CheckpointId, DeliverableItem, ProjectEntry};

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
