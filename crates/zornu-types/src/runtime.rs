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
    Applied,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, TS)]
pub struct UpdateStatus {
    pub state: UpdateState,
    pub current: String,
    #[ts(optional = nullable)]
    pub latest: Option<String>,
}
