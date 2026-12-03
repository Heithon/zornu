use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, de};
use ts_rs::TS;

use crate::{
    AssetUid, CheckpointId, SafeRelPath,
    boundary::{RESERVED_ID, SAFE_ID, safe_id},
};

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "lowercase")]
pub enum ProjectType {
    Video,
    Game,
    Hybrid,
}

/// 项目副本与复制时源摘要的对账结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "lowercase")]
pub enum DriftStatus {
    Clean,
    Modified,
    Missing,
}

/// 一次对账得到的项目副本状态，目录缺失时没有工作摘要。
#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
pub struct ProjectCopyStatus {
    pub uid: AssetUid,
    pub copied_to: SafeRelPath,
    pub source_hash: String,
    #[ts(optional = nullable)]
    pub working_hash: Option<String>,
    pub drift_status: DriftStatus,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum ProjectAsset {
    /// 用户在工作台或 Agent 预先选入项目清单、尚待确认目录并执行物理复制的资产。
    Pending {
        uid: AssetUid,
        #[ts(optional = nullable)]
        note: Option<String>,
    },
    /// 已由 Agent 调用 checkout 物理复制到项目自有目录并记录哈希快照的资产。
    Copied {
        uid: AssetUid,
        copied_to: SafeRelPath,
        source_hash: String,
        #[ts(optional = nullable)]
        note: Option<String>,
    },
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ProjectEntry {
    File {
        id: String,
        label: String,
        target: SafeRelPath,
    },
    Command {
        id: String,
        label: String,
        command: String,
        #[ts(optional = nullable)]
        url: Option<String>,
    },
}

#[derive(Debug, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum DeliverableItem {
    Video {
        id: String,
        title: String,
        path: SafeRelPath,
        #[ts(optional = nullable)]
        fps: Option<f64>,
        #[ts(optional = nullable)]
        duration_sec: Option<f64>,
    },
    Image {
        id: String,
        title: String,
        path: SafeRelPath,
        #[ts(optional = nullable)]
        width: Option<u32>,
        #[ts(optional = nullable)]
        height: Option<u32>,
    },
    Audio {
        id: String,
        title: String,
        path: SafeRelPath,
        #[ts(optional = nullable)]
        duration_sec: Option<f64>,
    },
    #[serde(rename = "3d")]
    Model3d {
        id: String,
        title: String,
        path: SafeRelPath,
    },
    Link {
        id: String,
        title: String,
        url: String,
        #[ts(optional = nullable)]
        entry_id: Option<String>,
    },
}

impl DeliverableItem {
    pub fn id(&self) -> &str {
        match self {
            Self::Video { id, .. }
            | Self::Image { id, .. }
            | Self::Audio { id, .. }
            | Self::Model3d { id, .. }
            | Self::Link { id, .. } => id,
        }
    }
}

pub const DEFAULT_TIMELINE_ID: &str = "main";
pub const DEFAULT_TIMELINE_NAME: &str = "默认时间线";

/// 项目下按具体任务划分的独立阶段时间线。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema, TS)]
pub struct ProjectTimeline {
    /// 时间线稳定标识（如 `"main"` 或 `"tl_..."`）。
    #[schemars(with = "String", extend("pattern" = SAFE_ID.as_str(), "not" = {"pattern": RESERVED_ID.as_str()}))]
    #[ts(as = "String")]
    pub id: String,
    /// 时间线显示名称（对应具体创作任务）。
    pub name: String,
    /// 已完成任务是否归档折叠。
    #[serde(default)]
    pub archived: bool,
}

impl<'de> Deserialize<'de> for ProjectTimeline {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct RawTimeline {
            #[serde(deserialize_with = "safe_id::deserialize")]
            id: String,
            name: String,
            #[serde(default)]
            archived: bool,
        }
        let raw = RawTimeline::deserialize(deserializer)?;
        Ok(Self {
            id: raw.id,
            name: raw.name,
            archived: raw.archived,
        })
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Checkpoint {
    pub id: CheckpointId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub timeline_id: Option<String>,
    #[ts(optional = nullable)]
    pub code: Option<String>,
    pub title: String,
    pub summary: String,
    pub created_at: String,
    #[serde(default)]
    pub starred: bool,
    pub items: Vec<DeliverableItem>,
}

/// 本地项目的索引信息、关联资产清单（含待复制与已复制）、显式启动入口与阶段成果看板清单。
#[derive(Debug, PartialEq, Serialize, JsonSchema, TS)]
pub struct ProjectManifest {
    /// 编辑器使用的 JSON Schema 地址。
    #[serde(rename = "$schema")]
    #[ts(optional = nullable)]
    pub schema: Option<String>,
    /// 项目的稳定标识。
    #[schemars(with = "String", extend("pattern" = SAFE_ID.as_str(), "not" = {"pattern": RESERVED_ID.as_str()}))]
    #[ts(as = "String")]
    pub project_id: String,
    /// 项目在工作台中的显示名称。
    pub name: String,
    /// 视频、游戏或混合项目类型。
    pub project_type: ProjectType,
    /// 项目目标与当前内容的一句话摘要。
    pub summary: String,
    /// 项目选定待复制或已物理复制到项目目录中的资产清单。
    #[serde(default)]
    pub assets: Vec<ProjectAsset>,
    /// 仅在人工点击时触发的外部工程打开或启动入口。
    #[serde(default)]
    pub entries: Vec<ProjectEntry>,
    /// 按具体任务切分的多条阶段时间线（为空时所有历史节点自动归入默认时间线）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub timelines: Vec<ProjectTimeline>,
    /// Agent 按阶段提交的多模态成果节点时间轴列表。
    #[serde(default)]
    pub checkpoints: Vec<Checkpoint>,
}

impl<'de> Deserialize<'de> for ProjectManifest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct ProjectFile {
            #[serde(rename = "$schema")]
            schema: Option<String>,
            #[serde(deserialize_with = "safe_id::deserialize")]
            project_id: String,
            name: String,
            project_type: ProjectType,
            summary: String,
            #[serde(default, deserialize_with = "present")]
            assets: Option<Vec<ProjectAsset>>,
            #[serde(default, deserialize_with = "present")]
            used_assets: Option<Vec<UsedAsset>>,
            #[serde(default)]
            entries: Vec<ProjectEntry>,
            #[serde(default)]
            timelines: Vec<ProjectTimeline>,
            #[serde(default)]
            checkpoints: Vec<Checkpoint>,
        }

        // v0.1.0 stored only checked-out assets, without a state discriminator.
        #[derive(Deserialize)]
        struct UsedAsset {
            uid: AssetUid,
            copied_to: SafeRelPath,
            source_hash: String,
            note: Option<String>,
        }

        // A missing list is optional, but a present list must still be an array.
        fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
            deserializer: D,
        ) -> Result<Option<T>, D::Error> {
            T::deserialize(deserializer).map(Some)
        }

        let file = ProjectFile::deserialize(deserializer)?;
        let assets = match (file.assets, file.used_assets) {
            (Some(_), Some(_)) => {
                return Err(de::Error::custom("清单不能同时包含 assets 和 used_assets"));
            }
            (Some(assets), None) => assets,
            (None, Some(used)) => used
                .into_iter()
                .map(|asset| ProjectAsset::Copied {
                    uid: asset.uid,
                    copied_to: asset.copied_to,
                    source_hash: asset.source_hash,
                    note: asset.note,
                })
                .collect(),
            (None, None) => Vec::new(),
        };
        Ok(Self {
            schema: file.schema,
            project_id: file.project_id,
            name: file.name,
            project_type: file.project_type,
            summary: file.summary,
            assets,
            entries: file.entries,
            timelines: file.timelines,
            checkpoints: file.checkpoints,
        })
    }
}
