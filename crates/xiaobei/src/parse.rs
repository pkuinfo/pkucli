//! 小北 JSON 解析（纯函数，单元测试见文件末尾）

use anyhow::{anyhow, Context, Result};
use serde::Serialize;
use serde_json::Value;

pub fn parse_json(body: &str) -> Result<Value> {
    serde_json::from_str(body).context("响应不是 JSON")
}

/// 错误响应 `{"code":"INVALID_TOKEN","data":{"msg":"…"}}` 里的说明
pub fn error_message(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    let msg = v
        .pointer("/data/msg")
        .or_else(|| v.get("message"))
        .or_else(|| v.get("msg"))
        .and_then(Value::as_str);
    let code = v.get("code").and_then(Value::as_str);
    match (code, msg) {
        (Some(c), Some(m)) => Some(format!("{c}: {m}")),
        (None, Some(m)) => Some(m.to_string()),
        (Some(c), None) => Some(c.to_string()),
        _ => None,
    }
}

fn str_at<'a>(v: &'a Value, path: &str) -> Option<&'a str> {
    v.pointer(path)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

/// 新建会话 → (conversation id, main thread id)
pub fn parse_conversation(v: &Value) -> Result<(String, String)> {
    let id = str_at(v, "/item/id").ok_or_else(|| anyhow!("新建会话的响应里没有 id"))?;
    let thread = str_at(v, "/item/mainThreadId")
        .or_else(|| str_at(v, "/thread/threadId"))
        .ok_or_else(|| anyhow!("新建会话的响应里没有 mainThreadId"))?;
    Ok((id.to_string(), thread.to_string()))
}

/// 提交提问 → turn id（`202 {status: "accepted", turnId}`）
pub fn parse_turn_accepted(v: &Value) -> Result<String> {
    let status = str_at(v, "/status").unwrap_or_default();
    if !status.is_empty() && status != "accepted" {
        return Err(anyhow!("小北没有接受这次提问（status = {status}）"));
    }
    str_at(v, "/turnId")
        .map(str::to_string)
        .ok_or_else(|| anyhow!("提问响应里没有 turnId"))
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Source {
    pub title: String,
    pub url: String,
    /// 被引用的段落（第一段）
    pub excerpt: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TurnState {
    /// 还在生成
    Running,
    /// 已完成：Markdown 正文 + 引用来源
    Done {
        answer: String,
        sources: Vec<Source>,
    },
    /// 出错 / 被取消
    Failed(String),
}

/// `content` 可能是字符串，也可能是 `[{type:"text", text}]` 片段
fn content_text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| match p {
                Value::String(s) => Some(s.clone()),
                other => other
                    .get("text")
                    .or_else(|| other.get("content"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
            })
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

fn failure_text(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => other
            .get("message")
            .or_else(|| other.get("msg"))
            .or_else(|| other.get("reason"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| Some(other.to_string())),
    }
}

/// `GET /_api/chat/threads/<thread>/history`：找到 `turn_id` 那一轮（找不到时用最后一轮）的状态
pub fn parse_history(v: &Value, turn_id: &str) -> Result<TurnState> {
    let turns = v
        .get("turns")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("history 响应里没有 turns"))?;
    let Some(turn) = turns
        .iter()
        .find(|t| t.get("id").and_then(Value::as_str) == Some(turn_id))
        .or_else(|| turns.last())
    else {
        // 提问刚被接受，history 还没写入这一轮
        return Ok(TurnState::Running);
    };
    let status = turn.get("status").and_then(Value::as_str).unwrap_or("");
    match status {
        "running" | "queued" | "pending" | "" => return Ok(TurnState::Running),
        "completed" => {}
        other => {
            let why = failure_text(turn.get("failure")).unwrap_or_else(|| other.to_string());
            return Ok(TurnState::Failed(why));
        }
    }

    let items = v
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let item = match turn.get("assistantItemId").and_then(Value::as_str) {
        Some(id) => items
            .iter()
            .find(|i| i.get("id").and_then(Value::as_str) == Some(id)),
        None => items
            .iter()
            .rev()
            .find(|i| i.get("type").and_then(Value::as_str) == Some("agentMessage")),
    };
    let Some(item) = item else {
        return Ok(TurnState::Failed("小北没有给出回答".to_string()));
    };

    let sources = item
        .get("sourceLinks")
        .and_then(Value::as_array)
        .map(|links| {
            links
                .iter()
                .map(|l| Source {
                    title: l
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    url: l
                        .get("target")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    excerpt: l
                        .pointer("/evidence/0/content")
                        .and_then(Value::as_str)
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty()),
                })
                .filter(|s| !s.url.is_empty() || !s.title.is_empty())
                .collect()
        })
        .unwrap_or_default();

    Ok(TurnState::Done {
        answer: content_text(item.get("content")).trim().to_string(),
        sources,
    })
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PresetGroup {
    pub category: String,
    pub questions: Vec<String>,
}

fn question_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Object(_) => ["question", "content", "text", "prompt", "title"]
            .iter()
            .find_map(|k| v.get(*k).and_then(Value::as_str))
            .map(str::to_string),
        _ => None,
    }
    .map(|s| s.trim().to_string())
    .filter(|s| !s.is_empty())
}

fn group_name(v: &Value) -> String {
    ["category", "name", "title", "label", "type"]
        .iter()
        .find_map(|k| v.get(*k).and_then(Value::as_str))
        .unwrap_or_default()
        .to_string()
}

fn child_list(v: &Value) -> Option<&Vec<Value>> {
    ["questions", "items", "list", "children", "presetQuestions"]
        .iter()
        .find_map(|k| v.get(*k).and_then(Value::as_array))
}

fn push(groups: &mut Vec<PresetGroup>, category: String, q: String) {
    match groups.iter_mut().find(|g| g.category == category) {
        Some(g) => g.questions.push(q),
        None => groups.push(PresetGroup {
            category,
            questions: vec![q],
        }),
    }
}

/// `GET /_api/preset-questions`：按分类整理预设问题
///
/// 结构没有抓包样本，兼容几种常见形状：`{items|categories|data: [...]}`、分类对象里带
/// `questions` 数组、扁平的 `[{category, question}]`，以及 `{分类: [问题]}`。
pub fn parse_presets(v: &Value) -> Vec<PresetGroup> {
    let mut groups = Vec::new();
    let list = match v {
        Value::Array(a) => Some(a),
        Value::Object(_) => ["items", "categories", "data", "list", "groups"]
            .iter()
            .find_map(|k| v.get(*k).and_then(Value::as_array)),
        _ => None,
    };
    let Some(list) = list else {
        if let Some(inner) = v.get("data").filter(|d| d.is_object()) {
            return parse_presets(inner);
        }
        // {分类: [问题]}
        if let Value::Object(map) = v {
            for (k, val) in map {
                if let Some(arr) = val.as_array() {
                    for q in arr.iter().filter_map(question_text) {
                        push(&mut groups, k.clone(), q);
                    }
                }
            }
        }
        return groups;
    };
    for el in list {
        if let Some(children) = child_list(el) {
            let name = group_name(el);
            for q in children.iter().filter_map(question_text) {
                push(&mut groups, name.clone(), q);
            }
        } else if let Some(q) = question_text(el) {
            let category = el
                .get("category")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            push(&mut groups, category, q);
        }
    }
    groups
}

/// 知识库里的 14 类文档（与网页端提问时一致）
pub const DOCUMENT_TYPES: [&str; 14] = [
    "保卫部",
    "国际合作部",
    "图书馆",
    "学生手册",
    "房地产管理部",
    "招生简章",
    "教师手册",
    "文档",
    "新燕园校区",
    "档案办",
    "研究生手册",
    "计算中心",
    "财务部",
    "通用QA",
];

pub const KNOWLEDGE_BASE_ID: &str = "d3d6e2714e2f4ffeba49be20043ce93c";

/// 提问请求体（与网页端一致）
pub fn turn_body(prompt: &str, client_message_id: &str) -> Value {
    serde_json::json!({
        "prompt": prompt,
        "clientMessageId": client_message_id,
        "agentType": "general",
        "knowledgeScopes": [{
            "knowledgeBaseId": KNOWLEDGE_BASE_ID,
            "documentTypes": DOCUMENT_TYPES,
        }],
        "selectedDocuments": [],
        "selectedCommands": [],
        "uploadedFiles": [],
        "preferredDeployType": "cloud",
        "thinkingControl": { "mode": "effort", "effort": "high" },
        "mode": "default",
    })
}

/// 随机 UUID v4（clientMessageId / Idempotency-Key）
pub fn uuid_v4(bytes: [u8; 16]) -> String {
    let mut b = bytes;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Value {
        let path = format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn conversation_and_turn() {
        let (id, thread) = parse_conversation(&fixture("conversation.json")).unwrap();
        assert_eq!(id, "conv_mx0bpssp73n8pe");
        assert_eq!(thread, "subagent_ff8b2851db61416a8c26266a8867ab67");
        let turn = parse_turn_accepted(&fixture("turn.json")).unwrap();
        assert_eq!(turn, "turn:4cc55c6b361e4de6b1bfa32599a5a0c9");
        assert!(parse_turn_accepted(&serde_json::json!({"status": "rejected"})).is_err());
        assert!(parse_conversation(&serde_json::json!({})).is_err());
    }

    // history 样本是按文档构造的（抓包时没有保存完成后的 history）
    #[test]
    fn history_running_and_done() {
        let turn = "turn:4cc55c6b361e4de6b1bfa32599a5a0c9";
        assert_eq!(
            parse_history(&fixture("history-running.json"), turn).unwrap(),
            TurnState::Running
        );
        let TurnState::Done { answer, sources } =
            parse_history(&fixture("history-done.json"), turn).unwrap()
        else {
            panic!("expected Done");
        };
        assert!(answer.starts_with("北大校内的打印"));
        assert!(answer.contains("**图书馆**"));
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[0].title, "图书馆服务指南");
        assert_eq!(sources[0].url, "https://www.lib.pku.edu.cn/example");
        assert_eq!(
            sources[0].excerpt.as_deref(),
            Some("东楼一层设有自助打印复印设备")
        );
        assert_eq!(sources[1].excerpt, None);
        // 还没有这一轮
        assert_eq!(
            parse_history(&serde_json::json!({"turns": [], "items": []}), turn).unwrap(),
            TurnState::Running
        );
    }

    #[test]
    fn history_failed_and_parts() {
        let v = serde_json::json!({
            "turns": [{ "id": "t1", "status": "errored", "failure": { "message": "模型超时" } }],
            "items": []
        });
        assert_eq!(
            parse_history(&v, "t1").unwrap(),
            TurnState::Failed("模型超时".into())
        );
        let v = serde_json::json!({
            "turns": [{ "id": "t1", "status": "completed", "assistantItemId": "a" }],
            "items": [{ "id": "a", "type": "agentMessage", "content": [{ "type": "text", "text": "你好" }, "！"] }]
        });
        assert_eq!(
            parse_history(&v, "t1").unwrap(),
            TurnState::Done {
                answer: "你好！".into(),
                sources: vec![]
            }
        );
    }

    #[test]
    fn preset_shapes() {
        let nested = serde_json::json!({ "items": [
            { "category": "学习", "questions": ["图书馆几点开门？", { "question": "怎么借书？" }] },
            { "name": "生活", "questions": [{ "content": "校园卡丢了怎么办？" }] }
        ]});
        let g = parse_presets(&nested);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].category, "学习");
        assert_eq!(g[0].questions, ["图书馆几点开门？", "怎么借书？"]);
        assert_eq!(g[1].questions, ["校园卡丢了怎么办？"]);

        let flat = serde_json::json!([
            { "category": "学习", "question": "A" },
            { "category": "生活", "question": "B" },
            { "category": "学习", "question": "C" }
        ]);
        let g = parse_presets(&flat);
        assert_eq!(g[0].questions, ["A", "C"]);
        assert_eq!(g[1].questions, ["B"]);

        let map = serde_json::json!({ "data": { "学习": ["A"], "生活": ["B", "C"] } });
        let g = parse_presets(&map);
        assert_eq!(g.len(), 2);
        assert!(parse_presets(&serde_json::json!(null)).is_empty());
    }

    #[test]
    fn uuid_format_and_body() {
        let id = uuid_v4([0xff; 16]);
        assert_eq!(id, "ffffffff-ffff-4fff-bfff-ffffffffffff");
        let body = turn_body("问题", &id);
        assert_eq!(body["prompt"], "问题");
        assert_eq!(
            body["knowledgeScopes"][0]["documentTypes"]
                .as_array()
                .unwrap()
                .len(),
            14
        );
        assert_eq!(
            error_message(r#"{"code":"INVALID_TOKEN","data":{"msg":"Authentication required"}}"#)
                .as_deref(),
            Some("INVALID_TOKEN: Authentication required")
        );
    }
}
