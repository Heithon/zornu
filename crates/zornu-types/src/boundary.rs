use std::{fmt, str::FromStr, sync::LazyLock};

use regex_lite::Regex;
use schemars::{JsonSchema, schema_for};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use thiserror::Error;
use ts_rs::TS;

#[derive(Debug, Error)]
pub enum BoundaryError {
    #[error("资产引用必须是 id@SemVer")]
    AssetUid,
    #[error("阶段节点 id 必须是可用作单个目录名的标识，不含空白、前导或尾随点及 @")]
    CheckpointId,
    #[error("标签必须由题材、风格、氛围或特性前缀和非空标签值组成")]
    ControlledTag,
    #[error("色值必须是 #RRGGBB 六位十六进制格式")]
    HexColor,
    #[error("路径必须是包或项目内的有效相对路径")]
    SafeRelPath,
    #[error("归一化坐标必须介于 0 和 1 之间（含端点）")]
    NormalizedCoord,
}

macro_rules! deserialize_scalar {
    ($ty:ty, $wire:ty) => {
        impl<'de> Deserialize<'de> for $ty {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                Self::try_from(<$wire>::deserialize(d)?).map_err(de::Error::custom)
            }
        }
    };
}

macro_rules! string_newtype_traits {
    ($ty:ty) => {
        impl fmt::Display for $ty {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl AsRef<str> for $ty {
            fn as_ref(&self) -> &str {
                self.as_str()
            }
        }

        impl FromStr for $ty {
            type Err = BoundaryError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Self::try_from(s.to_owned())
            }
        }

        deserialize_scalar!($ty, String);
    };
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("valid built-in contract pattern")
}

// Explicit Unicode whitespace keeps the Rust and JSON Schema regex engines in agreement.
const SPACE_OR_CONTROL: &str =
    r"\x00-\x20\x7F-\u00A0\u1680\u2000-\u200A\u2028\u2029\u202F\u205F\u3000";
static ID: LazyLock<String> = LazyLock::new(|| {
    let edge = format!(r#"[^@/\\<>:"|?*.{SPACE_OR_CONTROL}]"#);
    let mid = format!(r#"[^@/\\<>:"|?*{SPACE_OR_CONTROL}]"#);
    format!(r"{edge}(?:{mid}*{edge})?")
});
const NUMBER: &str = r"(?:0|[1-9][0-9]*)";
const PRE_ID: &str = r"(?:0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*)";
static SEMVER: LazyLock<String> = LazyLock::new(|| {
    format!(
        r"{NUMBER}\.{NUMBER}\.{NUMBER}(?:-{PRE_ID}(?:\.{PRE_ID})*)?(?:\+[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*)?"
    )
});

// These Windows names denote devices even with a filename extension.
const DEVICE: &str = r"(?:[Cc][Oo][Nn](?:[Ii][Nn]\$|[Oo][Uu][Tt]\$)?|[Pp][Rr][Nn]|[Aa][Uu][Xx]|[Nn][Uu][Ll]|(?:[Cc][Oo][Mm]|[Ll][Pp][Tt])[1-9¹²³])";
pub(crate) static RESERVED_ID: LazyLock<Regex> =
    LazyLock::new(|| regex(&format!(r"^{DEVICE}(?:[.@]|$)")));
pub(crate) static SAFE_ID: LazyLock<Regex> = LazyLock::new(|| regex(&format!("^{}$", *ID)));
pub(crate) static VERSION: LazyLock<Regex> = LazyLock::new(|| regex(&format!("^{}$", *SEMVER)));
static UID: LazyLock<Regex> = LazyLock::new(|| regex(&format!("^{}@{}$", *ID, *SEMVER)));
static HEX_COLOR: LazyLock<Regex> = LazyLock::new(|| regex("^#[0-9A-Fa-f]{6}$"));

/// 带语义化版本的资产引用，如 mat-biped-robot@1.2.0。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, JsonSchema, TS)]
#[schemars(extend("pattern" = UID.as_str(), "not" = {"pattern": RESERVED_ID.as_str()}))]
#[ts(type = "`${string}@${string}`")]
pub struct AssetUid(String);

impl AssetUid {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn parts(&self) -> (&str, &str) {
        self.0
            .split_once('@')
            .expect("validated AssetUid contains '@'")
    }
}

impl TryFrom<String> for AssetUid {
    type Error = BoundaryError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if UID.is_match(&value) && !RESERVED_ID.is_match(&value) {
            Ok(Self(value))
        } else {
            Err(BoundaryError::AssetUid)
        }
    }
}
string_newtype_traits!(AssetUid);

/// 项目内阶段节点的单个目录安全标识，如 cp_04。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, JsonSchema, TS)]
#[schemars(extend("pattern" = SAFE_ID.as_str(), "not" = {"pattern": RESERVED_ID.as_str()}))]
pub struct CheckpointId(String);

impl CheckpointId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for CheckpointId {
    type Error = BoundaryError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if SAFE_ID.is_match(&value) && !RESERVED_ID.is_match(&value) {
            Ok(Self(value))
        } else {
            Err(BoundaryError::CheckpointId)
        }
    }
}
string_newtype_traits!(CheckpointId);

pub(crate) fn serialize_text<S: Serializer>(value: &str, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(value)
}

pub(crate) mod safe_id {
    pub(crate) use super::serialize_text as serialize;
    use super::*;

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
        let value = String::deserialize(d)?;
        if SAFE_ID.is_match(&value) && !RESERVED_ID.is_match(&value) {
            Ok(value)
        } else {
            Err(de::Error::custom(
                "标识符必须是可用作单个目录名的非空名称，不含空白、前导或尾随点及 @",
            ))
        }
    }
}

pub(crate) mod asset_version {
    pub(crate) use super::serialize_text as serialize;
    use super::*;

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
        let value = String::deserialize(d)?;
        if VERSION.is_match(&value) {
            Ok(value)
        } else {
            Err(de::Error::custom("资产 version 必须使用 SemVer"))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
pub enum TagFacet {
    #[serde(rename = "题材")]
    Domain,
    #[serde(rename = "风格")]
    Style,
    #[serde(rename = "氛围")]
    Mood,
    #[serde(rename = "特性")]
    Spec,
}

static TAG_VALUE: LazyLock<String> = LazyLock::new(|| {
    let edge = format!("[^:{SPACE_OR_CONTROL}]");
    format!(r"{edge}(?:[^:\x00-\x1F\x7F-\x9F\u2028\u2029]*{edge})?")
});
static TAG_TEXT: LazyLock<Regex> = LazyLock::new(|| regex(&format!("^{}$", *TAG_VALUE)));

fn tag_pattern() -> String {
    let schema = schema_for!(TagFacet);
    let names = schema.as_value()["enum"]
        .as_array()
        .expect("TagFacet is a string enum")
        .iter()
        .map(|v| v.as_str().expect("string facet"))
        .collect::<Vec<_>>()
        .join("|");
    format!("^(?:{names}):{}$", *TAG_VALUE)
}

/// 带标准分面的标签，在清单中保存为「分面:标签值」字符串。
#[derive(Debug, Clone, PartialEq, Eq, Hash, JsonSchema, TS)]
#[schemars(with = "String", extend("pattern" = tag_pattern()))]
#[ts(type = "`${TagFacet}:${string}`")]
pub struct ControlledTag {
    facet: TagFacet,
    text: String,
}

impl ControlledTag {
    pub fn facet(&self) -> TagFacet {
        self.facet
    }

    pub fn value(&self) -> &str {
        let (_, value) = self
            .text
            .split_once(':')
            .expect("validated ControlledTag contains ':'");
        value
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl TryFrom<String> for ControlledTag {
    type Error = BoundaryError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let (prefix, value) = text.split_once(':').ok_or(BoundaryError::ControlledTag)?;
        let facet =
            TagFacet::deserialize(de::value::StrDeserializer::<de::value::Error>::new(prefix))
                .map_err(|_| BoundaryError::ControlledTag)?;
        if !TAG_TEXT.is_match(value) {
            return Err(BoundaryError::ControlledTag);
        }
        Ok(Self { facet, text })
    }
}

impl Serialize for ControlledTag {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}
string_newtype_traits!(ControlledTag);

/// 吸管拾取的六位十六进制颜色值，序列化时统一大写为 #RRGGBB。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, JsonSchema, TS)]
#[schemars(extend("pattern" = HEX_COLOR.as_str()))]
#[ts(type = "`#${string}`")]
pub struct HexColor(String);

impl HexColor {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for HexColor {
    type Error = BoundaryError;

    fn try_from(mut value: String) -> Result<Self, Self::Error> {
        if HEX_COLOR.is_match(&value) {
            value.make_ascii_uppercase();
            Ok(Self(value))
        } else {
            Err(BoundaryError::HexColor)
        }
    }
}
string_newtype_traits!(HexColor);

// One portable filename. A final dot or space is ambiguous on Windows.
const COMPONENT: &str = r#"[^/\\<>:"|?*\x00-\x1F\x7F]*[^ ./\\<>:"|?*\x00-\x1F\x7F]"#;
static REL_PATH: LazyLock<Regex> = LazyLock::new(|| {
    regex(&format!(
        r"^(?:\.[/\\]+)*{COMPONENT}(?:[/\\]+(?:\.|{COMPONENT}))*[/\\]*$"
    ))
});
static RESERVED_PATH: LazyLock<Regex> =
    LazyLock::new(|| regex(&format!(r"(?:^|[/\\]){DEVICE} *(?:\.|[/\\]|$)")));

fn normalize_rel_path(value: &str) -> String {
    let is_dir = value.ends_with(['/', '\\']) || value.ends_with("/.") || value.ends_with(r"\.");
    let mut normalized = value
        .split(['/', '\\'])
        .filter(|seg| !seg.is_empty() && *seg != ".")
        .collect::<Vec<_>>()
        .join("/");
    if is_dir {
        normalized.push('/');
    }
    normalized
}

/// 包或项目内的相对路径，折叠冗余分隔符并统一使用正斜杠。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, JsonSchema, TS)]
#[schemars(extend("pattern" = REL_PATH.as_str(), "not" = {"pattern": RESERVED_PATH.as_str()}))]
pub struct SafeRelPath(String);

impl SafeRelPath {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for SafeRelPath {
    type Error = BoundaryError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if !REL_PATH.is_match(&value) || RESERVED_PATH.is_match(&value) {
            return Err(BoundaryError::SafeRelPath);
        }
        Ok(Self(normalize_rel_path(&value)))
    }
}
string_newtype_traits!(SafeRelPath);

/// 图像或视频帧上的归一化坐标（含 0 和 1）。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Serialize, JsonSchema, TS)]
pub struct NormalizedCoord(#[schemars(range(min = 0.0, max = 1.0))] f64);

impl NormalizedCoord {
    pub fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for NormalizedCoord {
    type Error = BoundaryError;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        if (0.0..=1.0).contains(&value) {
            Ok(Self(if value == 0.0 { 0.0 } else { value }))
        } else {
            Err(BoundaryError::NormalizedCoord)
        }
    }
}
deserialize_scalar!(NormalizedCoord, f64);
