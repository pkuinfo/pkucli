//! 子命令实现（只读；预约本身由用户在浏览器里完成）

use crate::api::Api;
use crate::parse::{self, DayGrid, Site, SiteRef, Sport, STATUS_FREE};
use anyhow::{bail, Result};
use colored::Colorize;

const INIT_PATH: &str = "/api/front/website/init";

fn today_beijing() -> String {
    let tz = chrono::FixedOffset::east_opt(8 * 3600).expect("UTC+8");
    chrono::Utc::now()
        .with_timezone(&tz)
        .format("%Y-%m-%d")
        .to_string()
}

/// 终端显示宽度（CJK 记 2）
fn width(s: &str) -> usize {
    s.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum()
}

fn pad(s: &str, w: usize) -> String {
    let n = width(s);
    format!("{s}{}", " ".repeat(w.saturating_sub(n)))
}

async fn init(api: &mut Api, articles: usize) -> Result<serde_json::Value> {
    let size = articles.to_string();
    api.get(
        INIT_PATH,
        &[("catalogSite", "0"), ("articleSize", size.as_str())],
    )
    .await
}

async fn sports(api: &mut Api) -> Result<Vec<Sport>> {
    let v = api
        .get(
            "/api/front/website/codes/code_keys",
            &[("codeKeys", "sport_type")],
        )
        .await?;
    Ok(parse::parse_sports(&v))
}

async fn sites_for(api: &mut Api, sport: i64) -> Result<Vec<Site>> {
    let id = sport.to_string();
    let v = api
        .get(
            "/api/reservation/campus/venue/info",
            &[("sportType", id.as_str())],
        )
        .await?;
    Ok(parse::parse_venue_sites(&v))
}

/// 名字 / id → 场地。先查首页名录，找不到再遍历各运动项目的可预约场地
async fn resolve(api: &mut Api, query: &str) -> Result<SiteRef> {
    let dir = parse::parse_site_directory(&init(api, 1).await?);
    if let Some(s) = parse::resolve_site(&dir, query)? {
        return Ok(s);
    }
    let mut all: Vec<SiteRef> = Vec::new();
    for sport in sports(api).await? {
        for s in sites_for(api, sport.id).await? {
            if !all.iter().any(|x| x.id == s.id) {
                all.push(SiteRef::from(&s));
            }
        }
    }
    match parse::resolve_site(&all, query)? {
        Some(s) => Ok(s),
        None => bail!("没有找到场地「{query}」，可用 `venues sports` 查看场地和 id"),
    }
}

pub async fn cmd_crowd() -> Result<()> {
    let mut api = Api::new().await?;
    let v = api.get("/api/handler/monitor_inside_count", &[]).await?;
    let list = parse::parse_crowd(&v);
    if list.is_empty() {
        println!("{}", "（暂无人流数据）".dimmed());
        return Ok(());
    }
    println!("{}", "场馆实时在场人数".bold());
    for c in list {
        let count = match c.count {
            Some(n) => format!("{n} 人").yellow().to_string(),
            None => c.text.dimmed().to_string(),
        };
        println!(
            "  {}  {}",
            pad(&format!("{} {}", c.venue, c.site), 32),
            count
        );
    }
    Ok(())
}

pub async fn cmd_sports(filter: Option<&str>) -> Result<()> {
    let mut api = Api::new().await?;
    let all = sports(&mut api).await?;
    let chosen: Vec<&Sport> = match filter {
        Some(f) => {
            let hits: Vec<&Sport> = all
                .iter()
                .filter(|s| s.name.contains(f) || s.id.to_string() == f)
                .collect();
            if hits.is_empty() {
                bail!(
                    "没有运动项目「{f}」。可选：{}",
                    all.iter()
                        .map(|s| s.name.as_str())
                        .collect::<Vec<_>>()
                        .join("、")
                );
            }
            hits
        }
        None => all.iter().collect(),
    };
    for sport in chosen {
        let sites = sites_for(&mut api, sport.id).await?;
        println!(
            "{} {}",
            sport.name.bold().cyan(),
            format!("({})", sport.id).dimmed()
        );
        if sites.is_empty() {
            println!("  {}", "（没有可在线预约的场地）".dimmed());
            continue;
        }
        for s in sites {
            let mut meta = vec![format!("{}–{}", s.open, s.close)];
            if let Some(n) = s.courts {
                meta.push(format!("{n} 片"));
            }
            if !s.phone.is_empty() {
                meta.push(s.phone.clone());
            }
            if !s.bookable {
                meta.push("不可在线预约".to_string());
            }
            println!(
                "  {:>4}  {}  {}",
                s.id.to_string().cyan(),
                pad(&format!("{} {}", s.venue_name, s.site_name), 30),
                meta.join(" · ").dimmed()
            );
        }
    }
    Ok(())
}

fn print_grid(g: &DayGrid, site_id: i64) {
    let title = format!("{} {}  {}", g.venue_name, g.site_name, g.date);
    println!("{}", title.bold());
    if !g.dates.is_empty() {
        let hour = g
            .reservation_hour
            .map(|h| format!("，每天 {h}:00 开放新的一天"))
            .unwrap_or_default();
        println!(
            "{}",
            format!("可查看日期：{}{hour}", g.dates.join(" ")).dimmed()
        );
    }
    if !g.has_date || g.courts.is_empty() {
        println!("{}", "这一天还没有开放预约（或不在可查看日期内）".yellow());
        return;
    }
    let name_w = g
        .courts
        .iter()
        .map(|c| width(&c.name))
        .max()
        .unwrap_or(4)
        .max(4)
        + 1;
    let header: String = g
        .slots
        .iter()
        .map(|s| format!("{:<3}", s.begin.get(..2).unwrap_or(&s.begin)))
        .collect();
    println!("{}{}", pad("", name_w), header.dimmed());
    for c in &g.courts {
        let cells: String = c
            .status
            .iter()
            .map(|st| match st {
                Some(STATUS_FREE) => format!("{:<3}", "○").green().bold().to_string(),
                Some(4) => format!("{:<3}", "×").red().to_string(),
                _ => format!("{:<3}", "-").dimmed().to_string(),
            })
            .collect();
        println!("{}{}", pad(&c.name, name_w), cells);
    }
    println!(
        "{}",
        "○ 可预约  × 已约满  - 不可约（已过时段 / 保留 / 锁定）".dimmed()
    );

    let free = g.free_by_slot();
    println!();
    if free.is_empty() {
        println!("{}", "这一天没有空闲场地。".yellow());
    } else {
        println!("{}", "空闲时段".bold());
        for (slot, courts) in free {
            println!(
                "  {}–{}  {}",
                slot.begin,
                slot.end,
                courts.join("、").green()
            );
        }
    }
    println!();
    println!(
        "{} {}",
        "预约请在浏览器完成（需要验证码，CLI 不代办）：".dimmed(),
        parse::booking_url(site_id).cyan()
    );
}

pub async fn cmd_slots(site: &str, date: Option<&str>) -> Result<()> {
    let mut api = Api::new().await?;
    let s = resolve(&mut api, site).await?;
    let date = date.map(str::to_string).unwrap_or_else(today_beijing);
    let id = s.id.to_string();
    let v = api
        .get(
            "/api/reservation/day/info",
            &[
                ("venueSiteId", id.as_str()),
                ("searchDate", date.as_str()),
                ("hasReserveInfo", "1"),
            ],
        )
        .await?;
    let mut grid = parse::parse_day_info(&v, &date);
    if grid.site_name.is_empty() {
        grid.site_name = s.site_name.clone();
        grid.venue_name = s.venue_name.clone();
    }
    print_grid(&grid, s.id);
    Ok(())
}

pub async fn cmd_orders(page: u32, size: u32) -> Result<()> {
    let mut api = Api::new().await?;
    let p = page.saturating_sub(1).to_string();
    let n = size.to_string();
    let v = api
        .get(
            "/api/orders/mine",
            &[("page", p.as_str()), ("size", n.as_str())],
        )
        .await?;
    let (orders, total) = parse::parse_orders(&v);
    let total = total.map(|t| format!("，共 {t} 条")).unwrap_or_default();
    println!("{}", format!("我的预约（第 {page} 页{total}）").bold());
    if orders.is_empty() {
        println!("  {}", "（没有预约记录）".dimmed());
        return Ok(());
    }
    for o in orders {
        let fee = if o.fee.is_empty() {
            String::new()
        } else {
            format!("  ¥{}", o.fee)
        };
        println!(
            "  {}  {}  {}{}  {}",
            o.time,
            o.place.bold(),
            o.status.yellow(),
            fee,
            o.id.dimmed()
        );
    }
    Ok(())
}

pub async fn cmd_notices(limit: usize, full: bool) -> Result<()> {
    let mut api = Api::new().await?;
    let notices = parse::parse_notices(&init(&mut api, limit).await?);
    if notices.is_empty() {
        println!("{}", "（暂无通知）".dimmed());
        return Ok(());
    }
    for n in notices {
        println!(
            "{}  {}",
            n.date.get(..10).unwrap_or(&n.date).dimmed(),
            n.title.bold()
        );
        if full {
            for line in n.text.lines() {
                println!("    {line}");
            }
            println!();
        }
    }
    Ok(())
}

pub async fn cmd_open(site: &str) -> Result<()> {
    let (id, label) = match site.trim().parse::<i64>() {
        Ok(id) => (id, String::new()),
        Err(_) => {
            let mut api = Api::new().await?;
            let s = resolve(&mut api, site).await?;
            (s.id, format!("{} {}", s.venue_name, s.site_name))
        }
    };
    if !label.is_empty() {
        println!("{}", label.bold());
    }
    println!("{}", parse::booking_url(id));
    println!(
        "{}",
        "在浏览器中打开并登录后选择场地和时段；提交需要点选验证码，由你本人完成。".dimmed()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_renders() {
        let path = format!("{}/fixtures/dayinfo.json", env!("CARGO_MANIFEST_DIR"));
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let grid = parse::parse_day_info(&v["data"], "2026-11-28");
        print_grid(&grid, 60);
        assert_eq!(pad("12号", 6), "12号  ");
        assert_eq!(width("羽毛球a"), 7);
    }
}
