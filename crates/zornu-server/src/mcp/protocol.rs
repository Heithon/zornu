use schemars::{JsonSchema, Schema, schema_for};
use serde_json::{Value, json};
use zornu_types::{
    CheckoutRequest, ConnectorRequest, InspectRequest, ProjectIndexRequest, ProjectPushRequest,
    PullFeedbackRequest, RegisterRequest, SearchRequest, TagsRequest, ToolCall,
};

pub(super) const VERSION: &str = "2025-11-25";
pub(super) const SUPPORTED: &[&str] = &[VERSION, "2025-06-18", "2025-03-26", "2024-11-05"];

struct Tool {
    name: &'static str,
    description: &'static str,
    schema: fn() -> Schema,
}

fn object_schema<T: JsonSchema>() -> Schema {
    let mut schema = schema_for!(T);
    schema.insert("type".into(), "object".into());
    schema
}

const TOOLS: [Tool; 9] = [
    Tool {
        name: "zornu_asset_search",
        description: "检索资产 L0 摘要，支持分面、标签与分页。",
        schema: object_schema::<SearchRequest>,
    },
    Tool {
        name: "zornu_asset_inspect",
        description: "读取指定资产版本的 L1 清单或 L2 使用指南。",
        schema: object_schema::<InspectRequest>,
    },
    Tool {
        name: "zornu_tags_list",
        description: "查询标准标签，可限定分面。",
        schema: object_schema::<TagsRequest>,
    },
    Tool {
        name: "zornu_asset_register",
        description: "校验自包含资产目录并入库。",
        schema: object_schema::<RegisterRequest>,
    },
    Tool {
        name: "zornu_asset_checkout",
        description: "将指定资产版本物理复制进项目并对账。",
        schema: object_schema::<CheckoutRequest>,
    },
    Tool {
        name: "zornu_project_index",
        description: "初始化或注册外部项目，读取阶段和资产状态。",
        schema: object_schema::<ProjectIndexRequest>,
    },
    Tool {
        name: "zornu_project_push",
        description: "根据当前任务选择已有时间线或按新任务名创建独立时间线并推送阶段成果，推送后须明确告知用户所推送的时间线名称。",
        schema: object_schema::<ProjectPushRequest>,
    },
    Tool {
        name: "zornu_project_pull_feedback",
        description: "拉取项目或阶段的批注，可将匹配项标记解决。",
        schema: object_schema::<PullFeedbackRequest>,
    },
    Tool {
        name: "zornu_connector_call",
        description: "在项目中隔离调用连接器，或定义服务、唤起本机密钥录入。",
        schema: object_schema::<ConnectorRequest>,
    },
];

pub(super) fn response(id: Value, key: &str, body: Value) -> Value {
    Value::Object(serde_json::Map::from_iter([
        ("jsonrpc".into(), "2.0".into()),
        ("id".into(), id),
        (key.into(), body),
    ]))
}

pub(super) fn error(id: Value, code: i32, message: &str) -> Value {
    response(id, "error", json!({"code":code,"message":message}))
}

pub(super) fn tool_result(value: &Value) -> Value {
    let text = match value.as_str() {
        Some(s) => s.to_owned(),
        None => value.to_string(),
    };
    json!({"content":[{"type":"text","text":text}],"structuredContent":{"result":value}})
}

pub(super) enum Message {
    Initialize { id: Value, version: &'static str },
    Call { id: Value, tool: Box<ToolCall> },
    Cancel(Value),
    Reply(Value),
    Notification,
}

fn valid_id(id: &Value) -> bool {
    id.is_string() || id.is_i64() || id.is_u64()
}

pub(super) fn parse(body: &[u8]) -> Message {
    let Ok(mut request) = serde_json::from_slice::<Value>(body) else {
        return Message::Reply(error(Value::Null, -32700, "Parse error"));
    };
    let id = request.get_mut("id").map(Value::take);
    if request["jsonrpc"] != "2.0" || id.as_ref().is_some_and(|id| !valid_id(id)) {
        return Message::Reply(error(Value::Null, -32600, "Invalid request"));
    }
    let method = request.get_mut("method").map(Value::take);
    let params = request
        .get_mut("params")
        .map(Value::take)
        .unwrap_or(Value::Null);
    let Some(method) = method.as_ref().and_then(Value::as_str) else {
        if id.is_some() && (request.get("result").is_some() || request.get("error").is_some()) {
            return Message::Notification;
        }
        return Message::Reply(error(id.unwrap_or(Value::Null), -32600, "Invalid request"));
    };
    let Some(id) = id else {
        if method == "notifications/cancelled" && valid_id(&params["requestId"]) {
            return Message::Cancel(params["requestId"].clone());
        }
        return Message::Notification;
    };
    match method {
        "initialize" => match params["protocolVersion"].as_str() {
            Some(version)
                if params["capabilities"].is_object() && params["clientInfo"].is_object() =>
            {
                let selected = SUPPORTED
                    .iter()
                    .copied()
                    .find(|v| *v == version)
                    .unwrap_or(VERSION);
                Message::Initialize {
                    id,
                    version: selected,
                }
            }
            _ => Message::Reply(error(id, -32602, "Invalid initialize parameters")),
        },
        "ping" => Message::Reply(response(id, "result", json!({}))),
        "tools/list" if params["cursor"].is_null() => {
            let tools: Vec<_> = TOOLS.iter().map(|tool| json!({"name":tool.name,"description":tool.description,"inputSchema":(tool.schema)()})).collect();
            Message::Reply(response(id, "result", json!({"tools":tools})))
        }
        "tools/list" => Message::Reply(error(id, -32602, "Unknown cursor")),
        "tools/call" => {
            let Some(name) = params["name"].as_str() else {
                return Message::Reply(error(id, -32602, "Missing tool name"));
            };
            if !TOOLS.iter().any(|tool| tool.name == name) {
                return Message::Reply(error(id, -32602, "Unknown tool"));
            }
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match serde_json::from_value(json!({"name":name,"arguments":args})) {
                Ok(tool) => Message::Call {
                    id,
                    tool: Box::new(tool),
                },
                Err(_) => {
                    Message::Reply(error(id, -32602, "Arguments do not match the tool schema"))
                }
            }
        }
        _ => Message::Reply(error(id, -32601, "Method not found")),
    }
}

pub(super) fn initialized(id: Value, version: &str) -> Value {
    response(
        id,
        "result",
        json!({"protocolVersion":version,"capabilities":{"tools":{}},"serverInfo":{"name":"zornu","version":env!("CARGO_PKG_VERSION")}}),
    )
}
