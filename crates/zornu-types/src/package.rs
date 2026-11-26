use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::AssetUid;

/// 可选的 dependencies.lock，锁定需要随包分享的资产版本和宿主运行时要求。
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct DependencyLock {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<AssetUid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runtimes: Vec<String>,
}

/// 一个资产版本及其完整目录的 BLAKE3 摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct PackageReceipt {
    pub uid: AssetUid,
    #[schemars(extend("pattern" = "^[0-9a-f]{64}$"))]
    pub content_hash: String,
}

/// .zornu.zip 根目录的 bundle.json，列出主资产和归档实际携带的版本。
#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
pub struct PackageBundle {
    pub root: AssetUid,
    pub packages: Vec<PackageReceipt>,
}

/// 换机导入结果。凭据只报告需要配置的服务标识。
#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
pub struct ImportReport {
    pub bundle: PackageBundle,
    pub missing_assets: Vec<AssetUid>,
    pub missing_runtimes: Vec<String>,
    pub missing_providers: Vec<String>,
}
