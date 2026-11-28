//! 子命令实现。book / cancel 默认只预览，加 `--yes` 才真的预约 / 取消。

use crate::api::Api;
use crate::parse::{self, Departure};
use crate::parse::{CANCEL, LAUNCH};
use anyhow::{bail, Result};
use colored::Colorize;

const GRID: &str = "/site/reservation/resource-info-margin";
const MINE: &str = "/site/reservation/my-list-time";

/// 北京时间现在：(YYYY-MM-DD, 当天分钟数)
fn now_beijing() -> (String, u32) {
    use chrono::Timelike;
    let tz = chrono::FixedOffset::east_opt(8 * 3600).expect("UTC+8");
    let now = chrono::Utc::now().with_timezone(&tz);
    (
        now.format("%Y-%m-%d").to_string(),
        now.hour() * 60 + now.minute(),
    )
}

fn add_days(day: &str, n: i64) -> Result<String> {
    let d = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d")?;
    Ok((d + chrono::Duration::days(n))
        .format("%Y-%m-%d")
        .to_string())
}

pub fn cmd_routes() {
    println!("{}", "班车线路（--route 用左边的编号）".bold().cyan());
    for (id, name) in parse::ROUTES {
        println!("  {id:>3}  {name}");
    }
    println!("  默认查询 7（燕园→新燕园）和 4（新燕园→燕园）；可提前 7 天预约");
}

async fn grid(api: &mut Api, route: u32, from: &str, to: &str) -> Result<Vec<Departure>> {
    let d = api
        .get(
            GRID,
            &[
                ("resource_id", route.to_string()),
                ("start_time", from.to_string()),
                ("end_time", to.to_string()),
            ],
        )
        .await?;
    Ok(parse::parse_grid(&d, route)
        .into_iter()
        .filter(|x| x.date.as_str() >= from && x.date.as_str() <= to)
        .collect())
}

pub async fn cmd_seats(
    routes: &[u32],
    date: Option<&str>,
    days: u32,
    upcoming: bool,
) -> Result<()> {
    let routes: Vec<u32> = if routes.is_empty() {
        parse::DEFAULT_ROUTES.to_vec()
    } else {
        routes.to_vec()
    };
    for r in &routes {
        parse::check_route(*r)?;
    }
    let (today, now_min) = now_beijing();
    let start = date.map_or(today.clone(), str::to_string);
    parse::check_day(&start)?;
    let last = add_days(&start, i64::from(days.max(1)) - 1)?;

    let mut api = Api::new().await?;
    let mut all = Vec::new();
    for r in &routes {
        all.extend(grid(&mut api, *r, &start, &last).await?);
    }
    all.sort_by(|a, b| (&a.date, &a.time, a.route_id).cmp(&(&b.date, &b.time, b.route_id)));

    println!("{} {start} – {last}", "班车余座".bold().cyan());
    let mut shown = 0;
    for d in &all {
        let gone = d.departed(&today, now_min);
        if upcoming && gone {
            continue;
        }
        shown += 1;
        let seats = if gone {
            "已发车".dimmed()
        } else if d.seats == 0 {
            "已约满".red()
        } else {
            format!("余 {} / {}", d.seats, d.total).green()
        };
        println!(
            "  {} {}  {:>2}  {}  {}",
            d.date,
            d.time.bold(),
            d.route_id,
            d.route,
            seats
        );
    }
    if shown == 0 {
        println!("  （这段时间没有班次）");
    }
    println!(
        "{}",
        "预约：shuttle book --route <编号> --date <日期> --time <时间>".dimmed()
    );
    Ok(())
}

/// 自己的预约（最多取 5 页，每页 50 条）
async fn own_bookings(api: &mut Api) -> Result<(u64, Vec<parse::Booking>)> {
    let mut rows = Vec::new();
    let mut total = 0;
    for p in 1..=5 {
        let d = api
            .get(
                MINE,
                &[
                    ("p", p.to_string()),
                    ("page_size", "50".into()),
                    ("status", String::new()),
                    ("sort_time", "true".into()),
                    ("sort", String::new()),
                    ("date_sta", String::new()),
                    ("date_end", String::new()),
                ],
            )
            .await?;
        let (t, page) = parse::parse_bookings(&d);
        total = t;
        let n = page.len();
        rows.extend(page);
        if n < 50 {
            break;
        }
    }
    Ok((total, rows))
}

pub async fn cmd_mine(limit: usize, json: bool) -> Result<()> {
    let mut api = Api::new().await?;
    let (total, rows) = own_bookings(&mut api).await?;
    if json {
        let raw: Vec<_> = rows
            .iter()
            .take(limit)
            .map(|b| pkuinfo_common::replay::scrub_secrets(&b.raw))
            .collect();
        println!("{}", serde_json::to_string_pretty(&raw)?);
        return Ok(());
    }
    println!("{} 共 {total} 条", "我的班车预约".bold().cyan());
    if rows.is_empty() {
        println!("  （没有预约）");
    }
    for b in rows.iter().take(limit) {
        println!(
            "  {}  {}",
            parse::booking_summary(b),
            format!("id {}", b.id).dimmed()
        );
    }
    Ok(())
}

pub async fn cmd_book(route: u32, date: &str, time: &str, yes: bool) -> Result<()> {
    parse::check_route(route)?;
    parse::check_day(date)?;
    let time = parse::norm_time(time)?;
    let mut api = Api::new().await?;

    // 先看座位表：这班车要存在、有座、还没发车
    let deps = grid(&mut api, route, date, date).await?;
    let Some(dep) = deps.into_iter().find(|d| d.date == date && d.time == time) else {
        bail!("{} {date} {time} 没有这班车", parse::route_name(route));
    };
    let (today, now_min) = now_beijing();
    if dep.departed(&today, now_min) {
        bail!("{date} {time} 的车已经发出");
    }
    if dep.seats == 0 {
        bail!("{date} {time} 已约满");
    }

    println!("{}", "班车预约".bold().cyan());
    println!("  线路  {}（{}）", dep.route, dep.route_id);
    println!("  发车  {} {}", dep.date, dep.time);
    println!("  余座  {} / {}", dep.seats, dep.total);
    if !yes {
        println!(
            "\n{} 这只是预览，没有预约。确认无误后加 --yes（免费；乘车扫码签到，5 次未签到将不能预约）",
            "[预览]".yellow()
        );
        return Ok(());
    }
    let text = api.post_form(LAUNCH, &own_form(&dep)).await?;
    let launched = parse::parse_launch(&text)?;
    println!(
        "{} 已预约（预约编号 {}）。乘车时在班车预约系统扫码签到",
        "[done]".green().bold(),
        launched.appointment_id
    );
    Ok(())
}

fn own_form(dep: &Departure) -> Vec<(String, String)> {
    parse::launch_form(dep)
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect()
}

pub async fn cmd_cancel(appointment_id: &str, data_ids: &[String], yes: bool) -> Result<()> {
    parse::check_appointment_id(appointment_id)?;
    let mut api = Api::new().await?;
    // 只取消自己预约列表里的预约
    let (_, rows) = own_bookings(&mut api).await?;
    let ids = parse::pick_cancel_ids(&rows, appointment_id, data_ids)?;
    if let Some(b) = rows.iter().find(|b| b.id == appointment_id) {
        println!("  {}", parse::booking_summary(b));
    }
    println!("  取消 {} 个时段（{}）", ids.len(), ids.join("、"));
    if !yes {
        println!(
            "\n{} 这只是预览，没有取消。加 --yes 取消",
            "[预览]".yellow()
        );
        return Ok(());
    }
    let text = api
        .post_form(CANCEL, &parse::cancel_form(appointment_id, &ids))
        .await?;
    parse::envelope(&text)?;
    println!("{} 已取消", "[done]".green().bold());
    Ok(())
}
