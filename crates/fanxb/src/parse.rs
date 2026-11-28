//! 饭小北 JSON 解析（纯函数，单元测试见文件末尾）

use anyhow::{anyhow, bail, Context, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// 递归去掉对象里值为 null 的字段，让 `#[serde(default)]` 统一处理缺失和 null
fn strip_nulls(v: &mut Value) {
    match v {
        Value::Object(map) => {
            map.retain(|_, x| !x.is_null());
            map.values_mut().for_each(strip_nulls);
        }
        Value::Array(list) => list.iter_mut().for_each(strip_nulls),
        _ => {}
    }
}

fn from_value<T: DeserializeOwned>(mut v: Value, what: &str) -> Result<T> {
    strip_nulls(&mut v);
    serde_json::from_value(v).with_context(|| format!("解析{what}失败"))
}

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

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Honor {
    pub title: String,
    pub years: Vec<i64>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Interaction {
    pub favorited: bool,
    pub my_rating: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Community {
    pub rating_count: u64,
    /// 评分人数不够时为 None（`display_allowed = false`）
    pub average_rating: Option<f64>,
    pub favorite_count: u64,
    pub display_allowed: bool,
    pub distribution: BTreeMap<String, u64>,
}

/// 一道菜
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Dish {
    pub recipe_key: String,
    pub name: String,
    pub canteen: String,
    pub canteen_key: String,
    pub stall: String,
    pub meal_types: Vec<String>,
    /// 菜品属性：meal_type、meat_veg、cuisine、spiciness、taste、nutrition …
    pub attributes: BTreeMap<String, Vec<String>>,
    pub honors: Vec<Honor>,
    pub interaction: Interaction,
    pub community: Community,
}

impl Dish {
    pub fn attr(&self, key: &str) -> &[String] {
        self.attributes.get(key).map(Vec::as_slice).unwrap_or(&[])
    }
}

/// `GET /menus`
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Menu {
    pub date: String,
    pub meal: Option<String>,
    pub total: u64,
    pub next_offset: Option<u64>,
    pub source_status: String,
    pub source_note: String,
    pub items: Vec<Dish>,
}

/// `GET /recommendations/now`
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Recommendations {
    pub date: String,
    pub meal: Option<String>,
    pub items: Vec<Dish>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Crowd {
    /// low / medium / high
    pub level: String,
    pub occupied: u64,
    pub total: u64,
    pub captured_at: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Window {
    pub meal: String,
    pub meal_label: String,
    pub start: String,
    pub end: String,
    pub area: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Area {
    pub label: String,
    pub windows: Vec<Window>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Opening {
    /// open / closed
    pub state: String,
    pub current: Option<Window>,
    pub next: Option<Window>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Hours {
    pub areas: Vec<Area>,
    pub notes: Vec<String>,
    pub opening: Opening,
}

/// 食堂
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Canteen {
    pub canteen_key: String,
    pub name: String,
    pub status: String,
    pub crowd: Option<Crowd>,
    pub hours: Option<Hours>,
    pub menu_status: String,
    pub has_menu_today: bool,
}

impl Canteen {
    pub fn is_open(&self) -> Option<bool> {
        self.hours.as_ref().map(|h| h.opening.state == "open")
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct LeaderItem {
    pub rank: u64,
    pub recipe_key: String,
    pub name: String,
    pub canteen: String,
    pub average: Option<f64>,
    pub rating_count: u64,
}

/// `GET /leaderboard/monthly`
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Leaderboard {
    pub month: String,
    pub min_raters: u64,
    pub items: Vec<LeaderItem>,
    /// 榜单为空时的说明
    pub reason: Option<String>,
}

pub fn parse_menu(v: Value) -> Result<Menu> {
    from_value(v, "菜单")
}

pub fn parse_recommendations(v: Value) -> Result<Recommendations> {
    from_value(v, "推荐")
}

pub fn parse_leaderboard(v: Value) -> Result<Leaderboard> {
    from_value(v, "月度榜单")
}

pub fn parse_canteens(v: Value) -> Result<Vec<Canteen>> {
    let items = v
        .get("items")
        .cloned()
        .ok_or_else(|| anyhow!("食堂列表缺少 items"))?;
    from_value(items, "食堂列表")
}

/// `GET /recipes/<key>`：一道菜（兼容 `{item: Dish}` / `{recipe: Dish}` 包装）
pub fn parse_dish(v: Value) -> Result<Dish> {
    let inner = ["item", "recipe", "data"]
        .iter()
        .find_map(|k| v.get(*k).filter(|x| x.is_object()).cloned())
        .unwrap_or(v);
    let dish: Dish = from_value(inner, "菜品")?;
    if dish.recipe_key.is_empty() && dish.name.is_empty() {
        bail!("响应里没有菜品信息");
    }
    Ok(dish)
}

/// `GET /_api/fanxb/favorites` → `{items}`；每项可能是 Dish，也可能是 `{recipe_key, recipe: Dish}`
pub fn parse_favorites(v: Value) -> Result<Vec<Dish>> {
    let items = v
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    items
        .into_iter()
        .map(|item| {
            let key = item
                .get("recipe_key")
                .and_then(Value::as_str)
                .map(str::to_string);
            let inner = ["recipe", "dish", "item"]
                .iter()
                .find_map(|k| item.get(*k).filter(|x| x.is_object()).cloned())
                .unwrap_or(item);
            let mut dish: Dish = from_value(inner, "收藏")?;
            if dish.recipe_key.is_empty() {
                dish.recipe_key = key.unwrap_or_default();
            }
            Ok(dish)
        })
        .collect()
}

/// 按名字（或 canteenKey）找食堂：先精确匹配，再包含匹配；多个候选时报错
pub fn resolve_canteen<'a>(canteens: &'a [Canteen], query: &str) -> Result<&'a Canteen> {
    let q = query.trim();
    if let Some(c) = canteens.iter().find(|c| c.name == q || c.canteen_key == q) {
        return Ok(c);
    }
    let hits: Vec<&Canteen> = canteens.iter().filter(|c| c.name.contains(q)).collect();
    match hits.as_slice() {
        [] => bail!(
            "没有名为「{q}」的食堂。可选：{}",
            canteens
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>()
                .join("、")
        ),
        [one] => Ok(one),
        many => bail!(
            "「{q}」匹配到多个食堂：{}，请写全名",
            many.iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>()
                .join("、")
        ),
    }
}

/// 餐次英文 → 中文
pub fn meal_label(meal: &str) -> &str {
    match meal {
        "breakfast" => "早餐",
        "lunch" => "午餐",
        "dinner" => "晚餐",
        other => other,
    }
}

/// 拥挤度 → 中文
pub fn crowd_label(level: &str) -> &str {
    match level {
        "low" => "空闲",
        "medium" => "适中",
        "high" => "拥挤",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Value {
        let path = format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        let s = std::fs::read_to_string(&path).unwrap();
        serde_json::from_str(&s).unwrap()
    }

    #[test]
    fn menu_fixture() {
        let m = parse_menu(fixture("menus.json")).unwrap();
        assert_eq!(m.date, "2026-11-28");
        assert_eq!(m.meal, None);
        assert_eq!(m.total, 3093);
        assert_eq!(m.next_offset, Some(60));
        assert_eq!(m.items.len(), 3);
        let d = &m.items[0];
        assert_eq!(d.recipe_key, "B_iFifPnfPKSVYghTUc6q");
        assert_eq!(d.name, "鸡汤馄饨面");
        assert_eq!(d.canteen, "农园一层");
        assert_eq!(d.stall, "面条水饺");
        assert_eq!(d.attr("meat_veg"), ["荤"]);
        assert_eq!(d.attr("nonexistent"), [] as [String; 0]);
        assert_eq!(d.honors[0].title, "十佳菜肴");
        assert_eq!(d.honors[0].years, [2023]);
        assert_eq!(d.community.rating_count, 16);
        assert_eq!(d.community.average_rating, Some(4.8));
        assert_eq!(d.community.favorite_count, 9);
        assert!(!d.interaction.favorited);
        assert_eq!(d.interaction.my_rating, None);
        assert!(m.items[2].interaction.favorited);
        assert_eq!(m.items[2].interaction.my_rating, Some(4.0));
    }

    #[test]
    fn recommendations_fixture() {
        let r = parse_recommendations(fixture("recs.json")).unwrap();
        assert_eq!(r.meal.as_deref(), Some("dinner"));
        assert_eq!(r.items.len(), 2);
        assert_eq!(r.items[0].name, "百香果煎鸡排");
        assert_eq!(r.items[0].meal_types, ["dinner"]);
        // 评分人数不够：不显示平均分
        assert_eq!(r.items[0].community.average_rating, None);
        assert!(!r.items[0].community.display_allowed);
    }

    #[test]
    fn canteens_fixture() {
        let cs = parse_canteens(fixture("canteens.json")).unwrap();
        assert_eq!(cs.len(), 4);
        let z = &cs[0];
        assert_eq!(z.name, "中关园食堂");
        assert_eq!(z.canteen_key, "VqnAGV6a9RDd05z9XROKD");
        let crowd = z.crowd.as_ref().unwrap();
        assert_eq!(
            (crowd.level.as_str(), crowd.occupied, crowd.total),
            ("low", 18, 214)
        );
        assert_eq!(z.is_open(), Some(false));
        let hours = z.hours.as_ref().unwrap();
        assert_eq!(hours.areas[0].windows.len(), 3);
        assert_eq!(hours.areas[0].windows[1].start, "10:50");

        let t = &cs[1];
        assert_eq!(t.name, "佟园食堂");
        assert_eq!(t.is_open(), Some(true));
        let cur = t.hours.as_ref().unwrap().opening.current.as_ref().unwrap();
        assert_eq!(
            (cur.meal_label.as_str(), cur.end.as_str()),
            ("晚餐", "22:00")
        );
        assert_eq!(t.hours.as_ref().unwrap().notes.len(), 1);

        assert_eq!(cs[2].hours.as_ref().unwrap().areas.len(), 2);

        // crowd / hours 为 null
        let y = &cs[3];
        assert_eq!(y.name, "艺园一层");
        assert!(y.crowd.is_none() && y.hours.is_none());
        assert_eq!(y.is_open(), None);
        assert!(y.has_menu_today);
    }

    #[test]
    fn canteen_resolution() {
        let cs = parse_canteens(fixture("canteens.json")).unwrap();
        assert_eq!(resolve_canteen(&cs, "佟园").unwrap().name, "佟园食堂");
        assert_eq!(resolve_canteen(&cs, "艺园一层").unwrap().name, "艺园一层");
        assert_eq!(
            resolve_canteen(&cs, "VqnAGV6a9RDd05z9XROKD").unwrap().name,
            "中关园食堂"
        );
        let err = resolve_canteen(&cs, "食堂").unwrap_err().to_string();
        assert!(err.contains("多个"), "{err}");
        let err = resolve_canteen(&cs, "学一").unwrap_err().to_string();
        assert!(err.contains("没有名为"), "{err}");
    }

    #[test]
    fn dish_wrappers() {
        let raw = fixture("menus.json")["items"][0].clone();
        assert_eq!(parse_dish(raw.clone()).unwrap().name, "鸡汤馄饨面");
        let wrapped = serde_json::json!({ "item": raw });
        assert_eq!(parse_dish(wrapped).unwrap().name, "鸡汤馄饨面");
        assert!(parse_dish(serde_json::json!({})).is_err());
    }

    #[test]
    fn favorites_shapes() {
        let raw = fixture("menus.json")["items"][1].clone();
        let v = serde_json::json!({ "items": [
            raw,
            { "recipe_key": "K2", "created_at": "2026-11-28", "recipe": { "name": "宫保鸡丁", "canteen": "学五食堂" } }
        ]});
        let favs = parse_favorites(v).unwrap();
        assert_eq!(favs.len(), 2);
        assert_eq!(favs[0].name, "肉蛋堡");
        assert_eq!(favs[1].recipe_key, "K2");
        assert_eq!(favs[1].name, "宫保鸡丁");
        assert!(parse_favorites(serde_json::json!({ "items": [] }))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn leaderboard_shape() {
        let v = serde_json::json!({
            "month": "2026-11", "min_raters": 20,
            "champion": { "rank": 1, "name": "鸡汤馄饨面" },
            "items": [
                { "rank": 1, "recipe_key": "A", "name": "鸡汤馄饨面", "canteen": "农园一层", "average": 4.8, "rating_count": 26 },
                { "rank": 2, "recipe_key": "B", "name": "肉蛋堡", "canteen": "家园一层", "average": null, "rating_count": 21 }
            ],
            "reason": null
        });
        let lb = parse_leaderboard(v).unwrap();
        assert_eq!(lb.month, "2026-11");
        assert_eq!(lb.items.len(), 2);
        assert_eq!(lb.items[0].average, Some(4.8));
        assert_eq!(lb.items[1].average, None);
        assert!(lb.reason.is_none());
    }

    #[test]
    fn errors_and_labels() {
        let body = r#"{"code":"INVALID_TOKEN","data":{"msg":"Invalid token"}}"#;
        assert_eq!(
            error_message(body).as_deref(),
            Some("INVALID_TOKEN: Invalid token")
        );
        assert_eq!(error_message("<html>"), None);
        assert_eq!(meal_label("lunch"), "午餐");
        assert_eq!(crowd_label("high"), "拥挤");
    }
}
