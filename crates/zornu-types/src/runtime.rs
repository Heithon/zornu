use crate::SafeRelPath;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum CredentialStatus {
    Unconfigured,
    Configured,
    Verified,
    Invalid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct CredentialReceipt {
    pub status: CredentialStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum EntryState {
    Running,
    Stopped,
    Opened,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
pub struct EntryReceipt {
    pub entry_id: String,
    pub state: EntryState,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
pub struct ConnectorReceipt {
    pub output: SafeRelPath,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum UpdateState {
    Disabled,
    Offline,
    Current,
    Available,
    /// 磁盘上的程序已替换，当前服务等待重启。
    Applied,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct UpdateStatus {
    pub state: UpdateState,
    /// 当前正在运行的程序版本，直至重启才会改变。
    pub current: String,
    /// 查询到的发布版本。处于 applied 时为已安装、待重启的版本。
    #[ts(optional = nullable)]
    pub latest: Option<String>,
}
