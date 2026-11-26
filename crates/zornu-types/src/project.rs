use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "lowercase")]
pub enum ProjectType {
    Video,
    Game,
    Hybrid,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum ProjectAsset {
    /// 用户在工作台或 Agent 预先选入项目清单、尚待确认目录并执行物理复制的资产。
    Pending {
        uid: String,
        #[ts(optional = nullable)]
        note: Option<String>,
    },
    /// 已由 Agent 调用 checkout 物理复制到项目自有目录并记录哈希快照的资产。
    Copied {
        uid: String,
        copied_to: String,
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
        target: String,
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
        path: String,
        #[ts(optional = nullable)]
        fps: Option<f64>,
        #[ts(optional = nullable)]
        duration_sec: Option<f64>,
    },
    Image {
        id: String,
        title: String,
        path: String,
        #[ts(optional = nullable)]
        width: Option<u32>,
        #[ts(optional = nullable)]
        height: Option<u32>,
    },
    Audio {
        id: String,
        title: String,
        path: String,
        #[ts(optional = nullable)]
        duration_sec: Option<f64>,
    },
    #[serde(rename = "3d")]
    Model3d {
        id: String,
        title: String,
        path: String,
    },
    Link {
        id: String,
        title: String,
        url: String,
        #[ts(optional = nullable)]
        entry_id: Option<String>,
    },
}

#[derive(Debug, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Checkpoint {
    pub id: String,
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
#[derive(Debug, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct ProjectManifest {
    /// 编辑器使用的 JSON Schema 地址。
    #[serde(rename = "$schema")]
    #[ts(optional = nullable)]
    pub schema: Option<String>,
    /// 项目的稳定标识。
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
    /// Agent 按阶段提交的多模态成果节点时间轴列表。
    #[serde(default)]
    pub checkpoints: Vec<Checkpoint>,
}
