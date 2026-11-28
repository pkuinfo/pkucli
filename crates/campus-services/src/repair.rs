//! `repair` 子命令：我要报修（校园环境与后勤报修平台）

use crate::api::{Api, Body};
use crate::parse::{self, RepairForm};
use crate::session::REPAIR;
use anyhow::{bail, Context, Result};
use colored::Colorize;
use std::path::Path;

const LIST: &str = "/bxsp2020/ctrl/sheet/retrPrivateSheets.do";
const PROFILE_FILE: &str = "profile.json";

/// 上次提交用的报修人姓名（接口需要姓名，CLI 没有别的地方能取到）
fn load_name(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(PROFILE_FILE)).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v.get("name")
        .and_then(|n| n.as_str())
        .filter(|n| !n.is_empty())
        .map(str::to_string)
}

fn save_name(dir: &Path, name: &str) -> Result<()> {
    std::fs::write(
        dir.join(PROFILE_FILE),
        serde_json::to_vec_pretty(&serde_json::json!({ "name": name }))?,
    )
    .context("保存报修人姓名失败")
}

pub async fn cmd_list(status: &str, limit: usize, json: bool) -> Result<()> {
    parse::check_status(status)?;
    let mut api = Api::new(&REPAIR).await?;
    // personId 永远是当前会话的学号：服务端对任何 personId 都会作答
    let Some(person) = api.person_id.clone() else {
        bail!("会话里没有学号（二维码登录拿不到）。请用 `repair login -p` 密码登录");
    };
    let text = api
        .post(LIST, &parse::list_query(&person, status), Body::Empty)
        .await?;
    let v = parse::check_success(&text, "报修系统")?;
    let (total, rows) = parse::parse_sheets(&v);
    if json {
        let raw: Vec<_> = rows
            .iter()
            .take(limit)
            .map(|s| pkuinfo_common::replay::scrub_secrets(&s.raw))
            .collect();
        println!("{}", serde_json::to_string_pretty(&raw)?);
        return Ok(());
    }
    println!("{} 共 {total} 条", "我的报修".bold().cyan());
    if rows.is_empty() {
        println!("  （没有报修记录）");
    }
    for s in rows.iter().take(limit) {
        println!("  {}", s.summary);
    }
    Ok(())
}

pub struct SubmitArgs<'a> {
    pub phone: &'a str,
    pub other_phone: &'a str,
    pub address: &'a str,
    pub content: &'a str,
    pub name: Option<&'a str>,
    pub yes: bool,
}

pub async fn cmd_submit(args: SubmitArgs<'_>) -> Result<()> {
    let form = RepairForm {
        cellphone: args.phone.trim().to_string(),
        contactphone: args.other_phone.trim().to_string(),
        address: args.address.trim().to_string(),
        content: args.content.trim().to_string(),
    };
    parse::validate_form(&form)?;

    let mut api = Api::new(&REPAIR).await?;
    // 报修人的学号一律取自会话
    let Some(person) = api.person_id.clone() else {
        bail!("会话里没有学号（二维码登录拿不到）。请用 `repair login -p` 密码登录");
    };
    let name = match args.name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => n.to_string(),
        None => load_name(api.config_dir())
            .ok_or_else(|| anyhow::anyhow!("需要报修人姓名（--name），提交一次后会记住"))?,
    };

    println!("{}", "提交报修".bold().cyan());
    println!("  报修人  {name}（学号取自登录会话）");
    println!("  手机    {}", form.cellphone);
    if !form.contactphone.is_empty() {
        println!("  备用    {}", form.contactphone);
    }
    println!("  地址    {}", form.address);
    println!(
        "  问题    {}（{} 字）",
        form.content,
        form.content.chars().count()
    );
    if !args.yes {
        println!(
            "\n{} 这只是预览，没有提交。确认无误后加 --yes：会真的向后勤报修平台提交一张报修单",
            "[预览]".yellow()
        );
        return Ok(());
    }

    let fields = parse::multipart_fields(&form, &person, &name);
    let text = api
        .post(parse::REPAIR_SUBMIT, &[], Body::Multipart(&fields))
        .await?;
    parse::check_success(&text, "报修系统")?;
    save_name(api.config_dir(), &name)?;
    println!(
        "{} 已提交报修单。用 `repair list` 查看处理进度",
        "[done]".green().bold()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_roundtrip() {
        let dir = std::env::temp_dir().join(format!("pku-repair-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(load_name(&dir), None);
        save_name(&dir, "张三").unwrap();
        assert_eq!(load_name(&dir).as_deref(), Some("张三"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
