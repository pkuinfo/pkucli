//! 子命令实现

use crate::api::Api;
use crate::parse::{self, TurnState};
use anyhow::{bail, Result};
use colored::Colorize;
use reqwest::Method;
use serde_json::json;
use std::time::{Duration, Instant};

const POLL_INTERVAL: Duration = Duration::from_secs(2);

pub async fn cmd_ask(question: &str, keep: bool, timeout_secs: u64) -> Result<()> {
    let question = question.trim();
    if question.is_empty() {
        bail!("问题不能为空");
    }
    let mut api = Api::new().await?;

    let v = api
        .send(
            Method::POST,
            "/_api/chat/conversations",
            &[],
            Some(&json!({ "initialName": question })),
            &[],
        )
        .await?;
    let (conv_id, thread) = parse::parse_conversation(&v)?;

    let result = ask_in_thread(&mut api, &thread, question, timeout_secs).await;

    if keep {
        println!(
            "{}",
            format!("会话已保留在小北历史中（{conv_id}）").dimmed()
        );
    } else if let Err(e) = api
        .send(
            Method::DELETE,
            &format!("/_api/chat/conversations/{conv_id}"),
            &[],
            None,
            &[],
        )
        .await
    {
        eprintln!("{} 删除小北会话失败：{e:#}", "[warn]".yellow());
    }
    result
}

async fn ask_in_thread(
    api: &mut Api,
    thread: &str,
    question: &str,
    timeout_secs: u64,
) -> Result<()> {
    let client_id = parse::uuid_v4(rand::random());
    let v = api
        .send(
            Method::POST,
            &format!("/_api/chat/threads/{thread}/turns"),
            &[],
            Some(&parse::turn_body(question, &client_id)),
            &[("Idempotency-Key", client_id.clone())],
        )
        .await?;
    let turn_id = parse::parse_turn_accepted(&v)?;

    eprintln!(
        "{} 小北正在检索知识库并作答（通常 20–40 秒）...",
        "[…]".cyan()
    );
    let started = Instant::now();
    let deadline = Duration::from_secs(timeout_secs);
    loop {
        tokio::time::sleep(POLL_INTERVAL).await;
        let v = api
            .get(&format!("/_api/chat/threads/{thread}/history"), &[])
            .await?;
        match parse::parse_history(&v, &turn_id)? {
            TurnState::Running => {
                if started.elapsed() >= deadline {
                    bail!("等待小北回答超时（{timeout_secs} 秒）");
                }
            }
            TurnState::Failed(why) => bail!("小北回答失败：{why}"),
            TurnState::Done { answer, sources } => {
                println!("{answer}");
                if !sources.is_empty() {
                    println!();
                    println!("{}", "参考来源".bold());
                    for (i, s) in sources.iter().enumerate() {
                        let title = if s.title.is_empty() {
                            "（无标题）"
                        } else {
                            &s.title
                        };
                        println!("{:>2}. {}  {}", i + 1, title, s.url.cyan());
                        if let Some(ex) = &s.excerpt {
                            let short: String = ex.chars().take(80).collect();
                            let more = if ex.chars().count() > 80 { "…" } else { "" };
                            println!("    {}", format!("{short}{more}").dimmed());
                        }
                    }
                }
                return Ok(());
            }
        }
    }
}

pub async fn cmd_presets() -> Result<()> {
    let mut api = Api::new().await?;
    let v = api.get("/_api/preset-questions", &[]).await?;
    let groups = parse::parse_presets(&v);
    if groups.is_empty() {
        println!("{}", "（没有预设问题）".dimmed());
        return Ok(());
    }
    for g in groups {
        let name = if g.category.is_empty() {
            "其他"
        } else {
            &g.category
        };
        println!("{}", name.bold().cyan());
        for q in g.questions {
            println!("  • {q}");
        }
    }
    Ok(())
}
