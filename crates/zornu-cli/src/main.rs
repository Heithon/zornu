use std::{collections::BTreeMap, fs, net::Ipv4Addr, path::PathBuf};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use zornu_core::db;
use zornu_server::{AppState, mcp};
use zornu_types::{
    AssetUid, CheckoutRequest, ConnectorCall, ConnectorRequest, ControlledTag, DefineCredential,
    InspectRequest, ProjectIndexRequest, ProjectPushRequest, PromptCredential, PullFeedbackRequest,
    RegisterRequest, SafeRelPath, SearchRequest, TagsRequest, ToolCall,
};

#[derive(Parser)]
#[command(name = "zornu", version, about = "ZORNU 本地数字创作资产工作台")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 启动本机 HTTP 工作台。
    Serve {
        #[arg(long, default_value_t = 4260)]
        port: u16,
    },
    /// 通过标准输入输出启动 MCP 会话。
    Mcp,
    /// 检索资产摘要，可组合关键词、标准标签与分面。
    Search {
        query: Option<String>,
        #[arg(long)]
        role: Option<String>,
        #[arg(long)]
        form: Option<String>,
        #[arg(long)]
        modality: Option<String>,
        #[arg(long)]
        category: Option<String>,
        #[arg(long = "tag")]
        tags: Vec<ControlledTag>,
        /// JSON 分面数组，也可使用 @文件。
        #[arg(long, value_parser=json_arg)]
        filters: Option<Value>,
        #[arg(long, value_parser=["any","all"])]
        match_mode: Option<String>,
        #[arg(long)]
        limit: Option<u32>,
        #[arg(long)]
        offset: Option<u32>,
    },
    /// 查看 L1 清单或 L2 使用指南。
    Inspect {
        uid: AssetUid,
        #[arg(long, default_value="L1",value_parser=["L1","L2"])]
        level: String,
    },
    /// 列出标准标签。
    Tags {
        #[arg(long)]
        facet: Option<String>,
    },
    /// 校验资产目录并登记到本机资产库。
    Register { folder_path: String },
    /// 物理复制资产到已注册或已有清单的项目。
    Checkout {
        asset_uid: AssetUid,
        #[arg(long)]
        project_dir: String,
        #[arg(long)]
        dest_rel_path: SafeRelPath,
        #[arg(long)]
        note: Option<String>,
        #[arg(long)]
        force: bool,
    },
    /// 初始化或索引外部项目目录。
    Project {
        project_dir: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long,value_parser=["video","game","hybrid"])]
        project_type: Option<String>,
    },
    /// 推送阶段成果。items 和 entries 接受 JSON 数组或 @文件。
    Push {
        project_dir: String,
        #[arg(long)]
        timeline: Option<String>,
        #[arg(long)]
        title: String,
        #[arg(long)]
        summary: String,
        #[arg(long,value_parser=json_arg)]
        items: Value,
        #[arg(long,value_parser=json_arg)]
        entries: Option<Value>,
    },
    /// 拉取项目批注，可指定阶段并标记解决。
    Feedback {
        project_dir: String,
        #[arg(long)]
        checkpoint_id: Option<zornu_types::CheckpointId>,
        #[arg(long)]
        mark_resolved: bool,
    },
    /// 隔离执行连接器并将结果写入项目相对路径。
    Call {
        asset_uid: AssetUid,
        #[arg(long)]
        project_dir: String,
        #[arg(long)]
        output: SafeRelPath,
        #[arg(long,default_value="{}",value_parser=json_arg)]
        params: Value,
    },
    /// 管理外部服务定义或打开本机凭据录入页。
    Cred {
        #[command(subcommand)]
        action: CredentialCommand,
    },
    /// 检查新版本或校验下载包并替换当前二进制。
    Update {
        #[arg(long)]
        check: bool,
    },
}

#[derive(Subcommand)]
enum CredentialCommand {
    /// 登记非敏感字段与握手定义，接受 JSON 或 @文件。
    Define {
        #[arg(value_parser=json_arg)]
        definition: Value,
    },
    /// 通过本机浏览器录入系统密钥库。
    Prompt { provider: String },
}

fn json_arg(input: &str) -> Result<Value, String> {
    let text = match input.strip_prefix('@') {
        Some(file) => fs::read_to_string(file).map_err(|e| e.to_string())?,
        None => input.to_owned(),
    };
    serde_json::from_str(&text)
        .map_err(|e| format!("JSON 无效（行 {}，列 {}）", e.line(), e.column()))
}

fn print_result(value: &Value) -> Result<()> {
    if let Some(text) = value.as_str() {
        println!("{text}");
    } else {
        println!("{}", serde_json::to_string_pretty(value)?);
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let command = Cli::parse().command;
    let home = db::data_home()?;
    let tool = match command {
        Command::Serve { port } => {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
                .await
                .with_context(|| format!("无法监听 127.0.0.1:{port}"))?;
            return zornu_server::serve(listener, home).await;
        }
        Command::Mcp => return mcp::run_stdio(AppState::local(home)?).await,
        Command::Update { check } => return update(home, check).await,
        Command::Search {
            query,
            role,
            form,
            modality,
            category,
            tags,
            filters,
            match_mode,
            limit,
            offset,
        } => ToolCall::Search(serde_json::from_value::<SearchRequest>(
            json!({ "query":query,"role":role,"form":form,"modality":modality,"category":category,"tags":tags,"filters":filters,"match_mode":match_mode,"limit":limit,"offset":offset }),
        )?),
        Command::Inspect { uid, level } => ToolCall::Inspect(InspectRequest {
            uid,
            level: Some(serde_json::from_value(json!(level))?),
        }),
        Command::Tags { facet } => ToolCall::TagsList(TagsRequest {
            facet: serde_json::from_value(json!(facet))?,
        }),
        Command::Register { folder_path } => ToolCall::Register(RegisterRequest { folder_path }),
        Command::Checkout {
            project_dir,
            asset_uid,
            dest_rel_path,
            note,
            force,
        } => ToolCall::Checkout(CheckoutRequest {
            project_dir,
            asset_uid,
            dest_rel_path,
            note,
            force: Some(force),
        }),
        Command::Project {
            project_dir,
            name,
            project_type,
        } => ToolCall::ProjectIndex(ProjectIndexRequest {
            project_dir,
            name,
            project_type: serde_json::from_value(json!(project_type))?,
        }),
        Command::Push {
            project_dir,
            timeline,
            title,
            summary,
            items,
            entries,
        } => ToolCall::ProjectPush(ProjectPushRequest {
            project_dir,
            timeline,
            title,
            summary,
            items: serde_json::from_value(items)?,
            entries: entries.map(serde_json::from_value).transpose()?,
        }),
        Command::Feedback {
            project_dir,
            checkpoint_id,
            mark_resolved,
        } => ToolCall::PullFeedback(PullFeedbackRequest {
            project_dir,
            checkpoint_id,
            mark_resolved: Some(mark_resolved),
        }),
        Command::Call {
            project_dir,
            asset_uid,
            params,
            output,
        } => ToolCall::Connector(ConnectorRequest::Call(ConnectorCall {
            project_dir,
            asset_uid,
            params: serde_json::from_value::<BTreeMap<String, Value>>(params)?,
            output,
        })),
        Command::Cred { action } => ToolCall::Connector(match action {
            CredentialCommand::Define { definition } => {
                ConnectorRequest::CredDefine(DefineCredential {
                    definition: serde_json::from_value(definition)
                        .map_err(|_| anyhow::anyhow!("凭据服务定义无效"))?,
                })
            }
            CredentialCommand::Prompt { provider } => {
                ConnectorRequest::CredPrompt(PromptCredential { provider })
            }
        }),
    };
    print_result(&mcp::call(&AppState::local(home)?, tool).await?)
}

async fn update(home: PathBuf, check: bool) -> Result<()> {
    let updater = zornu_core::updater::Updater::new(&home)?;
    let status = if check {
        updater.check(false).await?
    } else {
        updater.apply().await?
    };
    print_result(&serde_json::to_value(status)?)
}
