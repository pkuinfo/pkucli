//! 终端输出

use crate::parse::{crowd_label, meal_label, Canteen, Dish, Leaderboard};
use colored::Colorize;

fn rating_text(d: &Dish) -> String {
    let c = &d.community;
    match c.average_rating {
        Some(avg) => format!("★{avg:.1}（{} 人）", c.rating_count),
        None if c.rating_count > 0 => format!("评分人数不足（{} 人）", c.rating_count),
        None => "暂无评分".to_string(),
    }
}

fn honors_text(d: &Dish) -> String {
    d.honors
        .iter()
        .map(|h| {
            let years: Vec<String> = h.years.iter().map(i64::to_string).collect();
            if years.is_empty() {
                h.title.clone()
            } else {
                format!("{} {}", h.title, years.join("/"))
            }
        })
        .collect::<Vec<_>>()
        .join("，")
}

fn tags(d: &Dish) -> String {
    let mut out: Vec<String> = Vec::new();
    for key in ["meat_veg", "spiciness", "taste", "cuisine", "dish_type"] {
        let v = d.attr(key);
        if !v.is_empty() {
            out.push(v.join("/"));
        }
    }
    out.join(" · ")
}

/// 一行菜名 + 一行地点 / 标签
pub fn print_dish_line(idx: usize, d: &Dish) {
    let mut head = format!("{:>3}. {}", idx, d.name.bold());
    head.push_str(&format!("  {}", rating_text(d).yellow()));
    if d.community.favorite_count > 0 {
        head.push_str(&format!("  ♥{}", d.community.favorite_count));
    }
    let honors = honors_text(d);
    if !honors.is_empty() {
        head.push_str(&format!("  {}", format!("[{honors}]").magenta()));
    }
    if d.interaction.favorited {
        head.push_str(&format!("  {}", "已收藏".green()));
    }
    if let Some(r) = d.interaction.my_rating {
        head.push_str(&format!("  {}", format!("我评 {r:.0}").green()));
    }
    println!("{head}");
    let place = if d.stall.is_empty() {
        d.canteen.clone()
    } else {
        format!("{} · {}", d.canteen, d.stall)
    };
    let t = tags(d);
    let mut sub = format!("     {}", place.cyan());
    if !t.is_empty() {
        sub.push_str(&format!("  {}", t.dimmed()));
    }
    sub.push_str(&format!("  {}", d.recipe_key.dimmed()));
    println!("{sub}");
}

pub fn print_dishes(dishes: &[Dish]) {
    if dishes.is_empty() {
        println!("{}", "（没有符合条件的菜）".dimmed());
        return;
    }
    for (i, d) in dishes.iter().enumerate() {
        print_dish_line(i + 1, d);
    }
}

pub fn print_dish_detail(d: &Dish) {
    println!("{}", d.name.bold().cyan());
    println!("  食堂     {}", d.canteen);
    if !d.stall.is_empty() {
        println!("  档口     {}", d.stall);
    }
    println!("  评分     {}", rating_text(d));
    if d.community.display_allowed && !d.community.distribution.is_empty() {
        let dist: Vec<String> = (1..=5)
            .rev()
            .map(|s| {
                let n = d
                    .community
                    .distribution
                    .get(&s.to_string())
                    .copied()
                    .unwrap_or(0);
                format!("{s}星 {n}")
            })
            .collect();
        println!("  分布     {}", dist.join("  "));
    }
    println!("  收藏     {} 人", d.community.favorite_count);
    let honors = honors_text(d);
    if !honors.is_empty() {
        println!("  荣誉     {}", honors.magenta());
    }
    let labels = [
        ("meal_type", "餐次"),
        ("meat_veg", "荤素"),
        ("cuisine", "菜系"),
        ("spiciness", "辣度"),
        ("taste", "口味"),
        ("dish_type", "类型"),
        ("ingredient_type", "食材"),
        ("nutrition", "营养"),
        ("portion_size", "份量"),
        ("special", "特色"),
    ];
    for (key, label) in labels {
        let v = d.attr(key);
        if !v.is_empty() {
            println!("  {label}     {}", v.join("、"));
        }
    }
    if d.interaction.favorited {
        println!("  {}", "你已收藏".green());
    }
    if let Some(r) = d.interaction.my_rating {
        println!("  {}", format!("你的评分 {r:.0} 星").green());
    }
    println!("  key      {}", d.recipe_key.dimmed());
}

pub fn print_canteens(list: &[Canteen]) {
    for c in list {
        let open = match c.is_open() {
            Some(true) => "营业中".green().to_string(),
            Some(false) => "未营业".dimmed().to_string(),
            None => "时间未知".dimmed().to_string(),
        };
        let crowd = match &c.crowd {
            Some(cr) if cr.total > 0 => {
                let label = crowd_label(&cr.level);
                let text = format!("{label} {}/{}", cr.occupied, cr.total);
                match cr.level.as_str() {
                    "high" => text.red().to_string(),
                    "medium" => text.yellow().to_string(),
                    _ => text.green().to_string(),
                }
            }
            _ => "无人流数据".dimmed().to_string(),
        };
        let menu = if c.has_menu_today {
            String::new()
        } else {
            format!("  {}", "今日无菜单".dimmed())
        };
        println!("{}  {open}  {crowd}{menu}", c.name.bold());
        if let Some(h) = &c.hours {
            if let Some(cur) = &h.opening.current {
                println!("    当前 {} {}–{}", cur.meal_label, cur.start, cur.end);
            } else if let Some(next) = &h.opening.next {
                println!("    下一餐 {} {}–{}", next.meal_label, next.start, next.end);
            }
            for a in &h.areas {
                let windows: Vec<String> = a
                    .windows
                    .iter()
                    .map(|w| {
                        let label = if w.meal_label.is_empty() {
                            meal_label(&w.meal).to_string()
                        } else {
                            w.meal_label.clone()
                        };
                        format!("{label} {}–{}", w.start, w.end)
                    })
                    .collect();
                if windows.is_empty() {
                    continue;
                }
                let area = if a.label.is_empty() {
                    String::new()
                } else {
                    format!("{}：", a.label)
                };
                println!("    {}{}", area, windows.join("  ").dimmed());
            }
            for n in &h.notes {
                println!("    {}", format!("注：{n}").dimmed());
            }
        }
    }
}

pub fn print_leaderboard(lb: &Leaderboard) {
    println!(
        "{} {}（至少 {} 人评分才上榜）",
        "月度榜单".bold(),
        lb.month,
        lb.min_raters
    );
    if lb.items.is_empty() {
        let why = lb.reason.as_deref().unwrap_or("暂无上榜菜品");
        println!("{}", why.dimmed());
        return;
    }
    for it in &lb.items {
        let avg = it
            .average
            .map(|a| format!("★{a:.2}"))
            .unwrap_or_else(|| "—".to_string());
        println!(
            "{:>3}. {}  {}（{} 人）  {}  {}",
            it.rank,
            it.name.bold(),
            avg.yellow(),
            it.rating_count,
            it.canteen.cyan(),
            it.recipe_key.dimmed()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn fixture(name: &str) -> serde_json::Value {
        let path = format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn renders_fixtures() {
        let menu = parse::parse_menu(fixture("menus.json")).unwrap();
        print_dishes(&menu.items);
        print_dish_detail(&menu.items[0]);
        print_canteens(&parse::parse_canteens(fixture("canteens.json")).unwrap());
        print_dishes(&[]);
    }
}
