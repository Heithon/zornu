//! 资产库、本地多项目阶段看板与多模态精准批注共享的数据契约。

mod asset;
mod boundary;
mod feedback;
mod http;
mod package;
mod project;
mod project_state;
mod runtime;
mod tools;

pub use asset::*;
pub use boundary::{
    AssetUid, BoundaryError, CheckpointId, ControlledTag, HexColor, NormalizedCoord, SafeRelPath,
    TagFacet,
};
pub use feedback::*;
pub use http::*;
pub use package::*;
pub use project::*;
pub use project_state::*;
pub use runtime::*;
pub use tools::*;
