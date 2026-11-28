//! `people` 子命令：人员查询（姓名、单位、类别；学生账号看不到联系方式）

use crate::api::{Api, Body};
use crate::parse::{self, Dept};
use crate::session::PEOPLE;
use anyhow::{bail, Result};
use colored::Colorize;

const DEPTS: &str = "/publicQuery/ctrl/common/util/retrDeptList.do";
const QUERY: &str = "/publicQuery/ctrl/common/personQuery/query.do";

async fn depts(api: &mut Api) -> Result<Vec<Dept>> {
    let text = api.get(DEPTS).await?;
    Ok(parse::parse_depts(&parse::check_success(
        &text,
        "人员查询",
    )?))
}

pub async fn cmd_units(filter: Option<&str>) -> Result<()> {
    let mut api = Api::new(&PEOPLE).await?;
    let all = depts(&mut api).await?;
    let list = parse::filter_depts(&all, filter.unwrap_or(""));
    println!("{} 共 {} 个", "单位".bold().cyan(), list.len());
    for d in list {
        if d.abbr.is_empty() {
            println!("  {}  {}", d.id.dimmed(), d.name);
        } else {
            println!("  {}  {}（{}）", d.id.dimmed(), d.name, d.abbr);
        }
    }
    Ok(())
}

pub async fn cmd_search(
    name: Option<&str>,
    unit: Option<&str>,
    category: Option<&str>,
    limit: usize,
) -> Result<()> {
    let name = name.map(str::trim).unwrap_or_default();
    let unit = unit.map(str::trim).unwrap_or_default();
    if name.is_empty() && unit.is_empty() {
        bail!("要给出姓名或单位（--unit）");
    }
    if let Some(c) = category {
        parse::check_category(c)?;
    }
    let mut api = Api::new(&PEOPLE).await?;
    let dept = if unit.is_empty() {
        None
    } else {
        let all = depts(&mut api).await?;
        let found = parse::pick_dept(&all, unit).cloned().ok_or_else(|| {
            anyhow::anyhow!("没有找到叫「{unit}」的单位，用 `people units {unit}` 看看")
        })?;
        Some(found)
    };
    let body = parse::query_body(name, dept.as_ref(), category.unwrap_or(""))?;
    let text = api.post(QUERY, &[], Body::Json(&body)).await?;
    let v = parse::check_success(&text, "人员查询")?;
    let (total, rows) = parse::parse_people(&v);

    println!(
        "{} 共 {total} 人{}",
        "人员查询".bold().cyan(),
        dept.as_ref()
            .map(|d| format!("（{}）", d.name))
            .unwrap_or_default()
    );
    for p in rows.iter().take(limit) {
        println!("  {}  {}  {}", p.name.bold(), p.unit, p.category.dimmed());
    }
    if total as usize > limit.min(rows.len()) {
        println!(
            "  … 只显示前 {} 个，加条件（姓名、--unit、--category）缩小范围",
            limit.min(rows.len())
        );
    }
    println!(
        "{}",
        "学生账号只能看到姓名、单位和类别，看不到联系方式".dimmed()
    );
    Ok(())
}
