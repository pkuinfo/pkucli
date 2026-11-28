//! 子命令实现

use crate::api::{Api, CATALOG};
use crate::display;
use crate::parse::{self, meal_label};
use anyhow::{bail, Result};
use colored::Colorize;
use reqwest::Method;
use serde_json::json;

pub struct MenuArgs<'a> {
    pub query: Option<&'a str>,
    pub meal: Option<&'a str>,
    pub canteen: Option<&'a str>,
    pub honored: bool,
    pub sort: Option<&'a str>,
    pub limit: u32,
    pub offset: u32,
    pub date: Option<&'a str>,
}

async fn canteens(api: &mut Api, q: Option<&str>) -> Result<Vec<parse::Canteen>> {
    let mut query = vec![("with_availability", "true".to_string())];
    if let Some(q) = q {
        query.push(("q", q.to_string()));
    }
    let v = api.get(&format!("{CATALOG}/canteens"), &query).await?;
    parse::parse_canteens(v)
}

pub async fn cmd_menu(args: MenuArgs<'_>) -> Result<()> {
    let mut api = Api::new().await?;
    let mut query: Vec<(&str, String)> = vec![
        ("limit", args.limit.to_string()),
        ("offset", args.offset.to_string()),
    ];
    if let Some(d) = args.date {
        query.push(("date", d.to_string()));
    }
    if let Some(m) = args.meal {
        query.push(("meal", m.to_string()));
    }
    if let Some(q) = args.query {
        query.push(("query", q.to_string()));
    }
    let mut canteen_name = None;
    if let Some(name) = args.canteen {
        // 接口只认 canteenKey，名字先换成 key
        let list = canteens(&mut api, None).await?;
        let c = parse::resolve_canteen(&list, name)?;
        query.push(("canteen", c.canteen_key.clone()));
        canteen_name = Some(c.name.clone());
    }
    if args.honored {
        query.push(("honored_only", "true".to_string()));
    }
    if let Some(s) = args.sort {
        query.push(("sort", s.to_string()));
    }

    let v = api.get(&format!("{CATALOG}/menus"), &query).await?;
    let menu = parse::parse_menu(v)?;

    let mut title = format!("{} 菜单", menu.date);
    if let Some(m) = args.meal {
        title.push_str(&format!(" · {}", meal_label(m)));
    }
    if let Some(c) = &canteen_name {
        title.push_str(&format!(" · {c}"));
    }
    println!(
        "{}  {}",
        title.bold(),
        format!("共 {} 道，显示 {}", menu.total, menu.items.len()).dimmed()
    );
    if menu.source_status != "available" && !menu.source_status.is_empty() {
        let note = if menu.source_note.is_empty() {
            menu.source_status.clone()
        } else {
            menu.source_note.clone()
        };
        println!("{}", format!("数据源状态：{note}").yellow());
    }
    display::print_dishes(&menu.items);
    if let Some(next) = menu.next_offset {
        println!(
            "{}",
            format!("还有更多：加 --offset {next} 查看下一页").dimmed()
        );
    }
    Ok(())
}

pub async fn cmd_recommend(exclude: &[String]) -> Result<()> {
    let mut api = Api::new().await?;
    let mut query = Vec::new();
    if !exclude.is_empty() {
        query.push(("exclude", exclude.join(",")));
    }
    let v = api
        .get(&format!("{CATALOG}/recommendations/now"), &query)
        .await?;
    let r = parse::parse_recommendations(v)?;
    let meal = r.meal.as_deref().map(meal_label).unwrap_or("当前");
    println!("{}", format!("今日推荐 · {meal}").bold());
    display::print_dishes(&r.items);
    Ok(())
}

pub async fn cmd_canteens(q: Option<&str>, open_only: bool) -> Result<()> {
    let mut api = Api::new().await?;
    let mut list = canteens(&mut api, q).await?;
    if open_only {
        list.retain(|c| c.is_open() == Some(true));
    }
    if list.is_empty() {
        println!("{}", "（没有符合条件的食堂）".dimmed());
        return Ok(());
    }
    display::print_canteens(&list);
    Ok(())
}

pub async fn cmd_dish(key: &str) -> Result<()> {
    let mut api = Api::new().await?;
    let dish = fetch_dish(&mut api, key).await?;
    display::print_dish_detail(&dish);
    Ok(())
}

async fn fetch_dish(api: &mut Api, key: &str) -> Result<parse::Dish> {
    if key.is_empty()
        || !key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        bail!("菜品 key 不合法：{key}");
    }
    let v = api.get(&format!("{CATALOG}/recipes/{key}"), &[]).await?;
    parse::parse_dish(v)
}

pub async fn cmd_top(month: Option<&str>) -> Result<()> {
    let mut api = Api::new().await?;
    let mut query = Vec::new();
    if let Some(m) = month {
        query.push(("month", m.to_string()));
    }
    let v = api
        .get(&format!("{CATALOG}/leaderboard/monthly"), &query)
        .await?;
    display::print_leaderboard(&parse::parse_leaderboard(v)?);
    Ok(())
}

pub async fn cmd_favorites() -> Result<()> {
    let mut api = Api::new().await?;
    let v = api.get("/_api/fanxb/favorites", &[]).await?;
    let favs = parse::parse_favorites(v)?;
    println!("{}", format!("我的收藏（{}）", favs.len()).bold());
    display::print_dishes(&favs);
    Ok(())
}

fn preview_hint(action: &str) {
    println!(
        "{}",
        format!("仅预览，未{action}。确认无误后加 --yes 重新运行。").yellow()
    );
}

pub async fn cmd_fav(add: bool, key: &str, yes: bool) -> Result<()> {
    let mut api = Api::new().await?;
    let dish = fetch_dish(&mut api, key).await?;
    let action = if add { "收藏" } else { "取消收藏" };
    println!(
        "{} {}（{}）",
        format!("将{action}:").bold(),
        dish.name,
        dish.canteen
    );
    if !yes {
        preview_hint(action);
        return Ok(());
    }
    if add {
        api.send(
            Method::POST,
            "/_api/fanxb/favorites",
            &[],
            Some(&json!({ "recipe_key": key })),
        )
        .await?;
    } else {
        api.send(
            Method::DELETE,
            &format!("/_api/fanxb/favorites/{key}"),
            &[],
            None,
        )
        .await?;
    }
    println!("{} 已{action}", "✓".green());
    Ok(())
}

pub async fn cmd_rate(key: &str, rating: u8, yes: bool) -> Result<()> {
    if !(1..=5).contains(&rating) {
        bail!("评分必须是 1–5");
    }
    let mut api = Api::new().await?;
    let dish = fetch_dish(&mut api, key).await?;
    println!(
        "{} {}（{}）{} 星",
        "将评分:".bold(),
        dish.name,
        dish.canteen,
        rating
    );
    if let Some(old) = dish.interaction.my_rating {
        println!("  原评分 {old:.0} 星");
    }
    if !yes {
        preview_hint("评分");
        return Ok(());
    }
    api.send(
        Method::PUT,
        &format!("/_api/fanxb/reactions/{key}"),
        &[],
        Some(&json!({ "kind": "rating", "rating": rating })),
    )
    .await?;
    println!("{} 已评 {rating} 星", "✓".green());
    Ok(())
}
