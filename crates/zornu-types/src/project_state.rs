use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{CheckpointId, FeedbackAnchor, ProjectCopyStatus, ProjectManifest, SafeRelPath};

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum DirectoryStatus {
    Online,
    Missing,
}

/// 最近一次成功读取的项目清单及其本机索引状态。
#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
pub struct ProjectSnapshot {
    pub manifest: ProjectManifest,
    pub workspace_dir: String,
    pub dir_status: DirectoryStatus,
    #[ts(optional = nullable)]
    pub unread_checkpoint_id: Option<CheckpointId>,
    pub asset_statuses: Vec<ProjectCopyStatus>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "lowercase")]
pub enum FeedbackStatus {
    Open,
    Resolved,
}

/// 双图相对路径可随项目迁移，绝对路径供本机 Agent 直接读取。
#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
pub struct FeedbackNote {
    pub id: String,
    pub project_id: String,
    pub checkpoint_id: CheckpointId,
    pub item_id: String,
    pub seq_num: u32,
    pub anchor: FeedbackAnchor,
    pub note: String,
    pub status: FeedbackStatus,
    pub created_at: String,
    #[ts(optional = nullable)]
    pub raw_snapshot_rel: Option<SafeRelPath>,
    #[ts(optional = nullable)]
    pub marked_snapshot_rel: Option<SafeRelPath>,
    #[ts(optional = nullable)]
    pub raw_snapshot_path: Option<String>,
    #[ts(optional = nullable)]
    pub marked_snapshot_path: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
pub struct ProjectFeedback {
    pub workspace_dir: String,
    pub feedback: Vec<FeedbackNote>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProjectEvent {
    ProjectUpdated {
        project_id: String,
    },
    CheckpointPushed {
        project_id: String,
        checkpoint_id: CheckpointId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        timeline_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        timeline_name: Option<String>,
        #[ts(optional = nullable)]
        code: Option<String>,
        title: String,
    },
    FeedbackChanged {
        project_id: String,
        #[ts(optional = nullable)]
        checkpoint_id: Option<CheckpointId>,
    },
    ProjectIndexError {
        #[ts(optional = nullable)]
        project_id: Option<String>,
        message: String,
    },
}
