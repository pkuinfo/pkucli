//! 子命令实现

use crate::api::Api;
use crate::parse::{self, Course, Piece};
use anyhow::{bail, Context, Result};
use colored::Colorize;
use serde_json::json;
use std::io::Write;

async fn course_list(api: &mut Api, permission: &str) -> Result<Vec<Course>> {
    let v = api
        .get(
            "/api/course/course_info_list",
            &[
                ("permission_type", permission.to_string()),
                ("add_pm", "1".to_string()),
            ],
        )
        .await?;
    Ok(parse::parse_courses(&v))
}

fn print_courses(title: &str, list: &[Course]) {
    println!("{}", format!("{title}（{}）", list.len()).bold());
    if list.is_empty() {
        println!("  {}", "（无）".dimmed());
        return;
    }
    for c in list {
        let mut meta = Vec::new();
        if !c.dept.is_empty() {
            meta.push(c.dept.clone());
        }
        if !c.owner.is_empty() {
            meta.push(c.owner.clone());
        }
        if !c.tags.is_empty() {
            meta.push(c.tags.join("/"));
        }
        println!(
            "  {:>6}  {}  {}",
            c.id.cyan(),
            c.name.bold(),
            meta.join(" · ").dimmed()
        );
    }
}

pub async fn cmd_courses(public: bool) -> Result<()> {
    let mut api = Api::new()?;
    let mine = course_list(&mut api, "student").await?;
    print_courses("我加入的课程", &mine);
    let assisting = course_list(&mut api, "assistant").await?;
    if !assisting.is_empty() {
        println!();
        print_courses("我担任助教的课程", &assisting);
    }
    if public {
        println!();
        let open = course_list(&mut api, "forbidden").await?;
        print_courses("可加入的公开课程", &open);
    } else {
        println!();
        println!(
            "{}",
            "加 --public 查看可加入的公开课程；`zhixue join <id> --yes` 加入".dimmed()
        );
    }
    Ok(())
}

pub async fn cmd_join(id: &str, join: bool, yes: bool) -> Result<()> {
    let mut api = Api::new()?;
    let (pool, action, path) = if join {
        ("forbidden", "加入", "/api/course/join_course")
    } else {
        ("student", "退出", "/api/course/exit_course")
    };
    let list = course_list(&mut api, pool).await?;
    let course = list.iter().find(|c| c.id == id);
    match course {
        Some(c) => println!(
            "{} {}（{}）",
            format!("将{action}课程:").bold(),
            c.name,
            c.id
        ),
        None => {
            let hint = if join {
                "不在可加入的公开课程里（可能已加入或 id 有误）"
            } else {
                "不在我加入的课程里"
            };
            bail!("课程 {id} {hint}，请用 `zhixue courses --public` 核对");
        }
    }
    if !yes {
        println!(
            "{}",
            format!("仅预览，未{action}。确认后加 --yes 重新运行。").yellow()
        );
        return Ok(());
    }
    api.post(path, &json!({ "course_id": parse::course_id_value(id) }))
        .await?;
    println!("{} 已{action}", "✓".green());
    Ok(())
}

pub struct AskArgs<'a> {
    pub question: &'a str,
    pub course: Option<&'a str>,
    pub model: &'a str,
    pub think: bool,
    pub keep: bool,
}

pub async fn cmd_ask(args: AskArgs<'_>) -> Result<()> {
    let question = args.question.trim();
    if question.is_empty() {
        bail!("问题不能为空");
    }
    let mut api = Api::new()?;
    let title: String = question.chars().take(30).collect();

    let (created, kb_ids) = match args.course {
        Some(cid) => {
            let v = api
                .get(
                    "/api/course/course_kb_list",
                    &[("course_id", cid.to_string())],
                )
                .await?;
            let kbs = parse::parse_kb_ids(&v);
            if kbs.is_empty() {
                eprintln!(
                    "{} 课程 {cid} 没有可用的知识库（未加入该课程？可先 `zhixue join {cid}`）",
                    "[warn]".yellow()
                );
            }
            let created = api
                .post(
                    "/api/course/add_title_with_course_id",
                    &json!({ "course_id": parse::course_id_value(cid), "title": title, "type": "kb" }),
                )
                .await?;
            (created, kbs)
        }
        None => {
            let created = api
                .post(
                    "/api/add_title",
                    &json!({ "title": title, "type": "plain" }),
                )
                .await?;
            (created, Vec::new())
        }
    };
    let unique_id = parse::parse_unique_id(&created)?;

    let result = stream_answer(&mut api, question, &unique_id, &kb_ids, &args).await;

    if args.keep {
        println!(
            "{}",
            format!("会话已保留在小北智学历史中（{unique_id}）").dimmed()
        );
    } else if let Err(e) = api
        .post("/api/delete_title", &json!({ "unique_id": unique_id }))
        .await
    {
        eprintln!("{} 删除小北智学会话失败：{e:#}", "[warn]".yellow());
    }
    result
}

async fn stream_answer(
    api: &mut Api,
    question: &str,
    unique_id: &str,
    kb_ids: &[serde_json::Value],
    args: &AskArgs<'_>,
) -> Result<()> {
    let body = parse::chat_body(question, unique_id, kb_ids, args.model);
    let mut resp = api.chat_stream(&body).await?;
    let mut parser = parse::SseParser::new();
    let mut buf: Vec<u8> = Vec::new();
    let mut stdout = std::io::stdout();
    let mut thinking_shown = false;
    let mut answered = false;
    let mut error: Option<String> = None;

    'outer: while let Some(chunk) = resp.chunk().await.context("读取回答流失败")? {
        buf.extend_from_slice(&chunk);
        while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line);
            for piece in parser.feed_line(line.trim_end_matches('\n')) {
                match piece {
                    Piece::Think(t) => {
                        if args.think {
                            if !thinking_shown {
                                println!("{}", "【思考】".dimmed());
                                thinking_shown = true;
                            }
                            print!("{}", t.dimmed());
                        }
                    }
                    Piece::Answer(a) => {
                        if thinking_shown && !answered {
                            println!();
                            println!("{}", "【回答】".dimmed());
                        }
                        answered = true;
                        print!("{a}");
                    }
                    Piece::Error(e) => error = Some(e),
                    Piece::End => break 'outer,
                }
                stdout.flush().ok();
            }
        }
    }
    println!();
    if let Some(e) = error {
        bail!("小北智学回答出错：{e}");
    }
    if !answered {
        bail!("小北智学没有给出回答");
    }
    Ok(())
}

pub async fn cmd_models() -> Result<()> {
    let mut api = Api::new()?;
    let v = api.get("/api/get_models", &[]).await?;
    let models = v
        .get("models")
        .or_else(|| v.pointer("/data/models"))
        .and_then(|m| m.as_array())
        .cloned()
        .unwrap_or_default();
    for m in models {
        if let Some(name) = m.as_str() {
            println!("{name}");
        }
    }
    Ok(())
}
