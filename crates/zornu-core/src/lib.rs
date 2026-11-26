//! 核心领域与持久化层：SQLite 索引、自包含资产包存储、项目物理复制对账、多项目监听、多模态批注与系统密钥库。

pub mod checkout;
pub mod db;
pub mod feedback;
pub mod indexer;
pub mod project_files;
pub mod store;
mod tree;
pub mod updater;
pub mod vault;
