//! 隔离进程与启动监管层：外部运行时探测、云端连接器密钥隔离调用、项目显式启动入口托管、进程树清理与日志脱敏。
pub mod launcher;
pub mod runtime;
pub mod sandbox;
mod scrubber;
mod supervisor;

use thiserror::Error;

pub type Result<T> = std::result::Result<T, WorkerError>;

#[derive(Debug, Error)]
pub enum WorkerError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("该资产没有可调用的连接器执行入口")]
    NotConnector,
    #[error("连接器参数不符合资产声明")]
    Parameters,
    #[error("目标必须位于已注册项目内")]
    Workspace,
    #[error("文件入口仅可打开普通文档或素材，执行程序或脚本请声明为明文 command 入口")]
    FileEntry,
    #[error("进程已取消或超时")]
    Cancelled,
    #[error("连接器运行失败 ({status})：{stderr}")]
    Failed {
        status: std::process::ExitStatus,
        stderr: String,
    },
    #[error("连接器生成的产物包含凭据")]
    SecretInOutput,
    #[error("进程托管状态不可用")]
    Unavailable,
}
