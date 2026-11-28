//! 小北智学 JSON / SSE 解析（纯函数，单元测试见文件末尾）

use anyhow::{anyhow, Context, Result};
use serde::Serialize;
use serde_json::Value;

pub fn parse_json(body: &str) -> Result<Value> {
    serde_json::from_str(body).context("响应不是 JSON")
}

/// `{ error_code, error_msg }` 信封的判定结果
#[derive(Debug, PartialEq)]
pub enum Envelope {
    Ok,
    /// 1003：会话失效
    SessionGone,
    Error(String),
}

pub fn check_envelope(v: &Value) -> Envelope {
    let code = match v.get("error_code") {
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(s)) => s.parse().ok(),
        _ => None,
    };
    match code {
        None | Some(0) => Envelope::Ok,
        Some(1003) => Envelope::SessionGone,
        Some(c) => {
            let msg = v
                .get("error_msg")
                .and_then(Value::as_str)
                .unwrap_or("未知错误");
            Envelope::Error(format!("{msg}（error_code {c}）"))
        }
    }
}

fn id_string(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn text(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// 在响应里找列表：本身是数组，或 `data` / `list` / `items` / 指定键下的数组（可嵌套一层 `data`）
fn find_list<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a Vec<Value>> {
    if let Some(a) = v.as_array() {
        return Some(a);
    }
    for k in keys.iter().chain(["data", "list", "items"].iter()) {
        if let Some(x) = v.get(*k) {
            if let Some(a) = x.as_array() {
                return Some(a);
            }
            if x.is_object() {
                if let Some(a) = find_list(x, keys) {
                    return Some(a);
                }
            }
        }
    }
    None
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Course {
    pub id: String,
    pub name: String,
    pub dept: String,
    pub owner: String,
    pub tags: Vec<String>,
    pub created_at: String,
}

/// `GET /api/course/course_info_list`
pub fn parse_courses(v: &Value) -> Vec<Course> {
    let Some(list) = find_list(v, &["course_info_list", "courses", "course_list"]) else {
        return Vec::new();
    };
    list.iter()
        .map(|c| {
            let tags = match c.get("tags") {
                Some(Value::Array(a)) => a
                    .iter()
                    .filter_map(|t| match t {
                        Value::String(s) => Some(s.clone()),
                        other => other
                            .get("name")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                    })
                    .collect(),
                Some(Value::String(s)) => s
                    .split([',', '，'])
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty())
                    .collect(),
                _ => Vec::new(),
            };
            let name = [
                text(c, "display_name"),
                text(c, "name"),
                text(c, "course_name"),
            ]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or_default();
            Course {
                id: id_string(c.get("id").or_else(|| c.get("course_id"))),
                name,
                dept: text(c, "owner_dept"),
                owner: text(c, "owner_name"),
                tags,
                created_at: text(c, "created_at"),
            }
        })
        .filter(|c| !c.id.is_empty())
        .collect()
}

/// `GET /api/course/course_kb_list` → 知识库 id（原样保留数字 / 字符串类型）
pub fn parse_kb_ids(v: &Value) -> Vec<Value> {
    let Some(list) = find_list(v, &["kb_list", "kbs", "course_kb_list"]) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|kb| match kb {
            Value::Number(_) | Value::String(_) => Some(kb.clone()),
            other => other
                .get("kb_id")
                .or_else(|| other.get("id"))
                .filter(|x| x.is_number() || x.is_string())
                .cloned(),
        })
        .collect()
}

/// `POST /api/add_title` / `/api/course/add_title_with_course_id` → 会话 unique_id
pub fn parse_unique_id(v: &Value) -> Result<String> {
    let id = v
        .get("unique_id")
        .or_else(|| v.pointer("/data/unique_id"))
        .map(|x| id_string(Some(x)))
        .unwrap_or_default();
    if id.is_empty() {
        return Err(anyhow!("新建会话的响应里没有 unique_id"));
    }
    Ok(id)
}

/// 课程 id：纯数字按数字发送，其余按字符串
pub fn course_id_value(id: &str) -> Value {
    match id.trim().parse::<i64>() {
        Ok(n) => Value::from(n),
        Err(_) => Value::from(id.trim()),
    }
}

/// 提问请求体（与网页端一致）
pub fn chat_body(question: &str, unique_id: &str, kb_ids: &[Value], model: &str) -> Value {
    serde_json::json!({
        "messages": [
            { "role": "user", "content": question, "timestamp": null, "feedback": 0, "answer_model": null, "kb": {} },
            { "role": "assistant", "content": "", "timestamp": null, "feedback": 0, "answer_model": model, "kb": {} }
        ],
        "unique_id": unique_id,
        "kb_ids": kb_ids,
        "model": model,
        "task": "answer",
    })
}

/// SSE 解析出的片段
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    /// `<think>` … `</think>` 之间的推理过程
    Think(String),
    /// 正式回答
    Answer(String),
    /// 服务端报错
    Error(String),
    /// `{"end": "end"}`
    End,
}

/// `POST /api/chat` 的 SSE 流解析器
///
/// 每行 `data: {"answer": "…"}`；`<think>` / `</think>` 切换推理与回答，`@#` 表示换行。
/// 没有 `<think>` 时全部视为回答。回答开头的空白会被去掉。
#[derive(Debug, Default)]
pub struct SseParser {
    in_think: bool,
    answer_started: bool,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed_line(&mut self, line: &str) -> Vec<Piece> {
        let line = line.trim_end_matches('\r');
        let Some(data) = line.strip_prefix("data:") else {
            return Vec::new();
        };
        let Ok(v) = serde_json::from_str::<Value>(data.trim_start()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Some(msg) = v.get("error_msg").and_then(Value::as_str) {
            out.push(Piece::Error(msg.to_string()));
        }
        if let Some(chunk) = v.get("answer").and_then(Value::as_str) {
            self.push_chunk(&chunk.replace("@#", "\n"), &mut out);
        }
        if v.get("end").is_some() {
            out.push(Piece::End);
        }
        out
    }

    fn push_chunk(&mut self, mut chunk: &str, out: &mut Vec<Piece>) {
        while !chunk.is_empty() {
            // 推理中只找 `</think>`；回答中找 `<think>`，顺带丢掉多余的 `</think>`
            let found = if self.in_think {
                chunk.find("</think>").map(|i| (i, "</think>", true))
            } else {
                [("<think>", true), ("</think>", false)]
                    .into_iter()
                    .filter_map(|(t, toggle)| chunk.find(t).map(|i| (i, t, toggle)))
                    .min_by_key(|(i, _, _)| *i)
            };
            match found {
                Some((i, tag, toggle)) => {
                    self.emit(&chunk[..i], out);
                    if toggle {
                        self.in_think = !self.in_think;
                    }
                    chunk = &chunk[i + tag.len()..];
                }
                None => {
                    self.emit(chunk, out);
                    chunk = "";
                }
            }
        }
    }

    fn emit(&mut self, s: &str, out: &mut Vec<Piece>) {
        if s.is_empty() {
            return;
        }
        if self.in_think {
            out.push(Piece::Think(s.to_string()));
            return;
        }
        let s = if self.answer_started {
            s
        } else {
            s.trim_start()
        };
        if s.is_empty() {
            return;
        }
        self.answer_started = true;
        out.push(Piece::Answer(s.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn envelopes() {
        assert_eq!(check_envelope(&json!({"error_code": 0})), Envelope::Ok);
        assert_eq!(check_envelope(&json!({"models": []})), Envelope::Ok);
        assert_eq!(
            check_envelope(&json!({"error_code": 1003, "error_msg": "未登录"})),
            Envelope::SessionGone
        );
        assert_eq!(
            check_envelope(&json!({"error_code": 1006, "error_msg": "参数异常: task is invalid"})),
            Envelope::Error("参数异常: task is invalid（error_code 1006）".into())
        );
    }

    #[test]
    fn courses() {
        let v = json!({ "error_code": 0, "error_msg": "", "data": [
            { "id": 12, "display_name": "高等数学（B）", "owner_dept": "数学科学学院", "owner_name": "教师甲",
              "tags": ["数学", "基础课"], "created_at": "2026-09-01 10:00:00" },
            { "id": "c-9", "display_name": " 计算概论 ", "owner_dept": "信息科学技术学院", "owner_name": "教师乙",
              "tags": "编程，入门", "created_at": "" },
            { "display_name": "无 id 课程" }
        ]});
        let cs = parse_courses(&v);
        assert_eq!(cs.len(), 2);
        assert_eq!(cs[0].id, "12");
        assert_eq!(cs[0].name, "高等数学（B）");
        assert_eq!(cs[0].tags, ["数学", "基础课"]);
        assert_eq!(cs[1].id, "c-9");
        assert_eq!(cs[1].name, "计算概论");
        assert_eq!(cs[1].tags, ["编程", "入门"]);
        // 其他包装
        let v = json!({ "course_info_list": [{ "id": 1, "display_name": "A" }] });
        assert_eq!(parse_courses(&v)[0].name, "A");
        let v = json!({ "data": { "list": [{ "id": 2, "display_name": "B" }] } });
        assert_eq!(parse_courses(&v)[0].id, "2");
        assert!(parse_courses(&json!({ "error_code": 0 })).is_empty());
    }

    #[test]
    fn kb_and_unique_id() {
        assert_eq!(
            parse_kb_ids(&json!({ "data": [{ "kb_id": 7, "name": "讲义" }, { "id": "kb-2" }] })),
            vec![json!(7), json!("kb-2")]
        );
        assert!(parse_kb_ids(&json!({ "data": [] })).is_empty());
        assert_eq!(
            parse_unique_id(&json!({ "error_code": 0, "unique_id": "u1" })).unwrap(),
            "u1"
        );
        assert_eq!(
            parse_unique_id(&json!({ "data": { "unique_id": 42 } })).unwrap(),
            "42"
        );
        assert!(parse_unique_id(&json!({ "error_code": 0 })).is_err());
        assert_eq!(course_id_value("12"), json!(12));
        assert_eq!(course_id_value("c-9"), json!("c-9"));
        let body = chat_body("问", "u1", &[json!(7)], "DeepSeek-V4-Flash");
        assert_eq!(body["task"], "answer");
        assert_eq!(body["messages"][1]["answer_model"], "DeepSeek-V4-Flash");
        assert_eq!(body["kb_ids"], json!([7]));
    }

    fn run(lines: &[&str]) -> Vec<Piece> {
        let mut p = SseParser::new();
        lines.iter().flat_map(|l| p.feed_line(l)).collect()
    }

    #[test]
    fn sse_think_then_answer() {
        let pieces = run(&[
            r#"data: {"answer": "<think>"}"#,
            r#"data: {"answer": "用户问北大"}"#,
            r#"data: {"answer": "的历史"}"#,
            r#"data: {"answer": "</think>"}"#,
            r#"data: {"answer": "@#@#北京大学是"}"#,
            r#"data: {"answer": "中国第一所国立综合性大学。@#- 创办于 1898 年"}"#,
            "",
            ": keep-alive",
            r#"data: {"question_timestamp": "2026-11-28 12:00:00"}"#,
            r#"data: {"answer_timestamp": "2026-11-28 12:00:05"}"#,
            r#"data: {"end": "end"}"#,
        ]);
        let think: String = pieces
            .iter()
            .filter_map(|p| match p {
                Piece::Think(s) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        let answer: String = pieces
            .iter()
            .filter_map(|p| match p {
                Piece::Answer(s) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(think, "用户问北大的历史");
        assert_eq!(
            answer,
            "北京大学是中国第一所国立综合性大学。\n- 创办于 1898 年"
        );
        assert_eq!(pieces.last(), Some(&Piece::End));
    }

    #[test]
    fn sse_inline_tags_and_no_think() {
        let pieces = run(&[r#"data:{"answer": "<think>想一想</think>答案"}"#]);
        assert_eq!(
            pieces,
            vec![Piece::Think("想一想".into()), Piece::Answer("答案".into())]
        );
        // 多余的 </think> 被丢掉
        let pieces = run(&[r#"data: {"answer": "</think>@#结论"}"#]);
        assert_eq!(pieces, vec![Piece::Answer("结论".into())]);
        let pieces = run(&[
            r#"data: {"answer": "直接回答"}"#,
            r#"data: {"error_code": 1006, "error_msg": "参数异常"}"#,
            "data: not json",
        ]);
        assert_eq!(
            pieces,
            vec![
                Piece::Answer("直接回答".into()),
                Piece::Error("参数异常".into())
            ]
        );
    }
}
