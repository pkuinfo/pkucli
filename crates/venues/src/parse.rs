//! 智慧场馆：请求签名与 JSON 解析（纯函数，单元测试见文件末尾）

use anyhow::{anyhow, bail, Result};
use base64::Engine;
use md5::{Digest, Md5};
use serde::Serialize;
use serde_json::{Map, Value};

/// 前端固定的 app-key
pub const APP_KEY: &str = "8fceb735082b5a529312040b58ea780b";
/// 签名盐（站点 `window.setSign` 里的常量）
const SIGN_SALT: &str = "c640ca392cd45fb3a55b00a63a86c618";

/// 签名用的值：对象 / 数组 / 空串 / null 跳过，数字和布尔转成字符串
fn sign_value(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// `sign = md5(W + path + Σ(按键排序: key + value) + timestamp + " " + W)`
///
/// `path` 是 `/venue-server` 之后的部分；`data` 是 GET 查询参数（含 `nocache`）或 POST 表单。
pub fn sign(timestamp: i64, path: &str, data: &Map<String, Value>) -> String {
    let mut keys: Vec<&String> = data.keys().collect();
    keys.sort();
    let mut s = String::from(SIGN_SALT);
    s.push_str(path);
    for k in keys {
        if let Some(v) = sign_value(&data[k]) {
            s.push_str(k);
            s.push_str(&v);
        }
    }
    s.push_str(&timestamp.to_string());
    s.push(' ');
    s.push_str(SIGN_SALT);
    let digest = Md5::digest(s.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// 把签名用的参数转成请求用的字符串对（跳过签名时也会被跳过的值）
pub fn form_pairs(data: &Map<String, Value>) -> Vec<(String, String)> {
    data.iter()
        .filter_map(|(k, v)| sign_value(v).map(|s| (k.clone(), s)))
        .collect()
}

/// `{ code, message, data }` 信封
#[derive(Debug, PartialEq)]
pub enum Envelope {
    Ok(Value),
    /// 登录失效
    Unauthorized(String),
    Error(String),
}

pub fn check_envelope(http_status: u16, body: &str) -> Envelope {
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        if http_status == 401 || http_status == 403 {
            return Envelope::Unauthorized(format!("HTTP {http_status}"));
        }
        let head: String = body.chars().take(120).collect();
        return Envelope::Error(format!("HTTP {http_status}，响应不是 JSON：{head}"));
    };
    let code = match v.get("code") {
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(s)) => s.parse().ok(),
        _ => None,
    };
    let message = v
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if http_status == 401 || code == Some(401) || code == Some(403) {
        return Envelope::Unauthorized(message);
    }
    match code {
        Some(200) => Envelope::Ok(v.get("data").cloned().unwrap_or(Value::Null)),
        Some(c) => {
            let msg = if message.is_empty() {
                format!("code {c}")
            } else {
                format!("{message}（code {c}）")
            };
            Envelope::Error(msg)
        }
        None => Envelope::Error(format!("HTTP {http_status}：响应缺少 code")),
    }
}

/// 登录接口里的 `data.token.access_token`
pub fn access_token(data: &Value) -> Result<String> {
    data.pointer("/token/access_token")
        .or_else(|| data.get("access_token"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| anyhow!("登录响应里没有 access_token"))
}

/// JWT 的 `exp`（秒）
pub fn jwt_exp(token: &str) -> Option<i64> {
    let payload = token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .ok()?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    v.get("exp").and_then(Value::as_i64)
}

fn s(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(x)) => x.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn int(v: &Value, key: &str) -> Option<i64> {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(x)) => x.parse().ok(),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CrowdItem {
    pub venue: String,
    pub site: String,
    pub site_id: Option<i64>,
    /// 人数；有的场地只给文字（如「人流量较小」）
    pub count: Option<i64>,
    pub text: String,
}

/// `GET /api/handler/monitor_inside_count`
pub fn parse_crowd(data: &Value) -> Vec<CrowdItem> {
    data.as_array()
        .map(|a| {
            a.iter()
                .map(|x| CrowdItem {
                    venue: s(x, "venueName"),
                    site: s(x, "siteName"),
                    site_id: int(x, "siteId"),
                    count: int(x, "inCount"),
                    text: s(x, "inCount"),
                })
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Sport {
    pub id: i64,
    pub name: String,
}

/// `code_keys?codeKeys=sport_type` 的 `data.sport_type`，或首页 init 的 `sportList`
pub fn parse_sports(data: &Value) -> Vec<Sport> {
    let list = data
        .get("sport_type")
        .or_else(|| data.get("sportList"))
        .or(Some(data))
        .and_then(Value::as_array);
    list.map(|a| {
        a.iter()
            .filter_map(|x| {
                Some(Sport {
                    id: int(x, "id")?,
                    name: s(x, "codename"),
                })
            })
            .filter(|x| !x.name.is_empty())
            .collect()
    })
    .unwrap_or_default()
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Site {
    pub id: i64,
    pub site_name: String,
    pub venue_name: String,
    pub sport: String,
    pub open: String,
    pub close: String,
    pub phone: String,
    pub bookable: bool,
    pub courts: Option<i64>,
}

/// `GET /api/reservation/campus/venue/info?sportType=` 的 `venueSiteInfo: { venueId: [site] }`
pub fn parse_venue_sites(data: &Value) -> Vec<Site> {
    let Some(map) = data.get("venueSiteInfo").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut out: Vec<Site> = map
        .values()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|x| {
            Some(Site {
                id: int(x, "id")?,
                site_name: s(x, "siteName"),
                venue_name: s(x, "venueName"),
                sport: s(x, "sportName"),
                open: s(x, "openStartDate"),
                close: s(x, "openEndDate"),
                phone: s(x, "siteTelephone"),
                bookable: int(x, "isSupportReservation") == Some(1),
                courts: int(x, "spaceCount"),
            })
        })
        .collect();
    out.sort_by(|a, b| a.venue_name.cmp(&b.venue_name).then(a.id.cmp(&b.id)));
    out
}

/// 场地名录里的一项（用于按名字找场地 id）
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SiteRef {
    pub id: i64,
    pub site_name: String,
    pub venue_name: String,
}

impl From<&Site> for SiteRef {
    fn from(s: &Site) -> Self {
        Self {
            id: s.id,
            site_name: s.site_name.clone(),
            venue_name: s.venue_name.clone(),
        }
    }
}

/// 首页 init 的 `venueList[].siteList` + `hotSiteList`（去重）
pub fn parse_site_directory(init: &Value) -> Vec<SiteRef> {
    let mut out: Vec<SiteRef> = Vec::new();
    let mut add = |x: &Value| {
        if let Some(id) = int(x, "siteId").or_else(|| int(x, "id")) {
            if !out.iter().any(|r| r.id == id) {
                out.push(SiteRef {
                    id,
                    site_name: s(x, "siteName"),
                    venue_name: s(x, "venueName"),
                });
            }
        }
    };
    if let Some(venues) = init.get("venueList").and_then(Value::as_array) {
        for v in venues {
            if let Some(sites) = v.get("siteList").and_then(Value::as_array) {
                sites.iter().for_each(&mut add);
            }
        }
    }
    if let Some(hot) = init.get("hotSiteList").and_then(Value::as_array) {
        hot.iter().for_each(&mut add);
    }
    out
}

fn is_subsequence(needle: &str, hay: &str) -> bool {
    let mut it = hay.chars();
    !needle.is_empty() && needle.chars().all(|c| it.any(|h| h == c))
}

/// 按 id 或名字找场地。名字可以是「羽毛球场」「邱德拔 羽毛球」「五四羽毛球馆」等
pub fn resolve_site(sites: &[SiteRef], query: &str) -> Result<Option<SiteRef>> {
    let q = query.trim();
    if let Ok(id) = q.parse::<i64>() {
        return Ok(Some(sites.iter().find(|s| s.id == id).cloned().unwrap_or(
            SiteRef {
                id,
                site_name: String::new(),
                venue_name: String::new(),
            },
        )));
    }
    let words: Vec<&str> = q.split_whitespace().collect();
    let compact: String = words.concat();
    let full = |s: &SiteRef| format!("{}{}", s.venue_name, s.site_name);
    // 精确：场地名或「场馆+场地」
    let exact: Vec<&SiteRef> = sites
        .iter()
        .filter(|s| s.site_name == compact || full(s) == compact)
        .collect();
    // 其次：每个词都出现在「场馆+场地」里；再次：按顺序出现的字（「邱德拔羽毛球」）
    let contains: Vec<&SiteRef> = sites
        .iter()
        .filter(|s| {
            let f = full(s);
            words.iter().all(|w| f.contains(w))
        })
        .collect();
    let hits: Vec<&SiteRef> = if !exact.is_empty() {
        exact
    } else if !contains.is_empty() {
        contains
    } else {
        sites
            .iter()
            .filter(|s| is_subsequence(&compact, &full(s)))
            .collect()
    };
    match hits.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some((*one).clone())),
        many => bail!(
            "「{q}」匹配到多个场地：{}。请写得更具体，或直接用 id",
            many.iter()
                .map(|s| format!("{} {}（{}）", s.venue_name, s.site_name, s.id))
                .collect::<Vec<_>>()
                .join("、")
        ),
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TimeSlot {
    pub id: String,
    pub begin: String,
    pub end: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Court {
    pub name: String,
    /// 与 `DayGrid::slots` 一一对应的 reservationStatus（1 = 可约，4 = 已售）
    pub status: Vec<Option<i64>>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DayGrid {
    pub site_name: String,
    pub venue_name: String,
    /// 当前可查看的日期
    pub dates: Vec<String>,
    pub date: String,
    /// 这一天是否在返回的数据里
    pub has_date: bool,
    pub slots: Vec<TimeSlot>,
    pub courts: Vec<Court>,
    /// 每天几点开放新的一天
    pub reservation_hour: Option<i64>,
    pub advance_days: Option<i64>,
    pub max_buddies: Option<i64>,
}

pub const STATUS_FREE: i64 = 1;

impl DayGrid {
    /// 每个空闲时段 → 空闲场地名
    pub fn free_by_slot(&self) -> Vec<(&TimeSlot, Vec<&str>)> {
        self.slots
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                let courts = self
                    .courts
                    .iter()
                    .filter(|c| c.status.get(i).copied().flatten() == Some(STATUS_FREE))
                    .map(|c| c.name.as_str())
                    .collect();
                (slot, courts)
            })
            .filter(|(_, c): &(&TimeSlot, Vec<&str>)| !c.is_empty())
            .collect()
    }
}

/// `GET /api/reservation/day/info`
pub fn parse_day_info(data: &Value, date: &str) -> DayGrid {
    let slots: Vec<TimeSlot> = data
        .get("spaceTimeInfo")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|x| TimeSlot {
                    id: s(x, "id"),
                    begin: s(x, "beginTime"),
                    end: s(x, "endTime"),
                })
                .filter(|t| !t.id.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let dates: Vec<String> = data
        .get("reservationDateList")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let day = data
        .get("reservationDateSpaceInfo")
        .and_then(|m| m.get(date))
        .and_then(Value::as_array);
    let courts = day
        .map(|courts| {
            courts
                .iter()
                .map(|c| {
                    let mut name = s(c, "spaceName");
                    let status = slots
                        .iter()
                        .map(|slot| {
                            let cell = c.get(&slot.id)?;
                            if name.is_empty() {
                                name = s(cell, "spaceName");
                            }
                            int(cell, "reservationStatus")
                        })
                        .collect();
                    Court { name, status }
                })
                .collect()
        })
        .unwrap_or_default();
    let param = data.get("siteParam").cloned().unwrap_or(Value::Null);
    DayGrid {
        site_name: s(&param, "siteName"),
        venue_name: s(&param, "venueName"),
        dates,
        date: date.to_string(),
        has_date: day.is_some(),
        slots,
        courts,
        reservation_hour: int(&param, "reservationHour"),
        advance_days: int(data, "advanceReservationDays"),
        max_buddies: int(&param, "buddyNumMax"),
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Notice {
    pub id: String,
    pub title: String,
    pub date: String,
    pub text: String,
}

/// 极简 HTML → 文本（通知正文）
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut tag = String::new();
    for ch in html.chars() {
        match ch {
            '<' => {
                in_tag = true;
                tag.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                let t = tag.trim_start_matches('/').to_ascii_lowercase();
                let name = t.split_whitespace().next().unwrap_or("");
                if matches!(name, "p" | "br" | "br/" | "li" | "div" | "tr") {
                    out.push('\n');
                }
            }
            _ if in_tag => tag.push(ch),
            _ => out.push(ch),
        }
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&");
    out.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// 首页 init 的 `articleList`
pub fn parse_notices(init: &Value) -> Vec<Notice> {
    init.get("articleList")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|x| {
                    let content = html_to_text(&s(x, "content"));
                    let text = if content.is_empty() {
                        s(x, "shortContent")
                    } else {
                        content
                    };
                    Notice {
                        id: s(x, "id"),
                        title: s(x, "title"),
                        date: s(x, "gmtCreate"),
                        text,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Order {
    pub id: String,
    pub place: String,
    pub time: String,
    pub status: String,
    pub fee: String,
}

fn first(v: &Value, keys: &[&str]) -> String {
    keys.iter()
        .map(|k| s(v, k))
        .find(|x| !x.is_empty())
        .unwrap_or_default()
}

/// `GET /api/orders/mine`（没有抓到有订单的样本，字段名按同一平台的命名猜测，宽松解析）
pub fn parse_orders(data: &Value) -> (Vec<Order>, Option<i64>) {
    let list = if data.is_array() {
        data.as_array()
    } else {
        ["content", "list", "records", "rows", "data"]
            .iter()
            .find_map(|k| data.get(*k).and_then(Value::as_array))
    };
    let total = ["totalElements", "total", "totalCount"]
        .iter()
        .find_map(|k| int(data, k));
    let orders = list
        .map(|a| {
            a.iter()
                .map(|x| {
                    let place = [
                        first(x, &["venueName"]),
                        first(x, &["siteName"]),
                        first(x, &["spaceName"]),
                    ]
                    .into_iter()
                    .filter(|p| !p.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                    let start = first(
                        x,
                        &["startDate", "beginTime", "reservationDate", "orderDate"],
                    );
                    let end = first(x, &["endDate", "endTime"]);
                    let time = match (start.is_empty(), end.is_empty()) {
                        (false, false) => {
                            // 同一天的结束时间只留时分
                            let end_short = match end.get(11..) {
                                Some(t) if end.get(..10) == start.get(..10) => t.to_string(),
                                _ => end.clone(),
                            };
                            format!("{start} – {end_short}")
                        }
                        (false, true) => start,
                        _ => first(x, &["gmtCreate", "createTime"]),
                    };
                    Order {
                        id: first(x, &["tradeNo", "orderNo", "orderId", "id"]),
                        place: if place.is_empty() {
                            first(x, &["orderName", "sportTypeName"])
                        } else {
                            place
                        },
                        time,
                        status: first(
                            x,
                            &[
                                "orderStatusName",
                                "statusName",
                                "orderStatusStr",
                                "orderStatus",
                                "status",
                            ],
                        ),
                        fee: first(x, &["orderFee", "totalFee", "payFee"]),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    (orders, total)
}

/// 网页端预约地址
pub fn booking_url(site_id: i64) -> String {
    format!("https://epe.pku.edu.cn/venue/venue-reservation/{site_id}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture(name: &str) -> Value {
        let path = format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn data(name: &str) -> Value {
        match check_envelope(200, &fixture(name).to_string()) {
            Envelope::Ok(d) => d,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn sign_vector() {
        // 与站点 window.setSign 对照过的向量
        let d = json!({ "b": "y", "a": 1, "n": null, "o": { "z": 1 } });
        assert_eq!(
            sign(123, "/api/x", d.as_object().unwrap()),
            "6c3b51e194dc6f04b83191557cbfdf01"
        );
        // 空串也跳过
        let d2 = json!({ "b": "y", "a": 1, "e": "" });
        assert_eq!(
            sign(123, "/api/x", d2.as_object().unwrap()),
            "6c3b51e194dc6f04b83191557cbfdf01"
        );
        let pairs = form_pairs(d.as_object().unwrap());
        assert_eq!(
            pairs,
            vec![("a".into(), "1".into()), ("b".into(), "y".into())]
        );
    }

    #[test]
    fn envelopes_and_tokens() {
        assert_eq!(
            check_envelope(200, r#"{"code":200,"data":[1],"message":"OK"}"#),
            Envelope::Ok(json!([1]))
        );
        assert!(matches!(
            check_envelope(200, r#"{"code":401,"message":"token失效"}"#),
            Envelope::Unauthorized(_)
        ));
        assert!(matches!(
            check_envelope(401, "<html>"),
            Envelope::Unauthorized(_)
        ));
        assert_eq!(
            check_envelope(200, r#"{"code":500,"message":"系统繁忙"}"#),
            Envelope::Error("系统繁忙（code 500）".into())
        );
        assert_eq!(
            access_token(&json!({ "token": { "access_token": "abc" } })).unwrap(),
            "abc"
        );
        assert!(access_token(&json!({})).is_err());
        // header.{"exp":1795900000}.sig
        let payload =
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(r#"{"exp":1795900000}"#);
        assert_eq!(jwt_exp(&format!("x.{payload}.y")), Some(1795900000));
        assert_eq!(jwt_exp("garbage"), None);
    }

    #[test]
    fn crowd_fixture() {
        let c = parse_crowd(&data("crowd.json"));
        assert_eq!(c.len(), 4);
        assert_eq!(c[0].venue, "五四体育中心");
        assert_eq!(c[0].site, "室外区域");
        assert_eq!(c[0].count, Some(126));
        let text = parse_crowd(
            &json!([{ "venueName": "第一体育馆", "siteName": "游泳馆", "inCount": "人流量较小" }]),
        );
        assert_eq!(text[0].count, None);
        assert_eq!(text[0].text, "人流量较小");
    }

    #[test]
    fn sports_and_sites() {
        let init = data("init.json");
        let sports = parse_sports(&init);
        assert_eq!(
            sports[0],
            Sport {
                id: 153,
                name: "篮球".into()
            }
        );
        assert!(sports.iter().any(|s| s.id == 156 && s.name == "羽毛球"));
        let codes = json!({ "sport_type": [{ "id": 177, "codename": "网球" }] });
        assert_eq!(parse_sports(&codes)[0].name, "网球");

        let sites = parse_venue_sites(&data("sports.json"));
        assert_eq!(sites.len(), 2);
        let qdb = sites.iter().find(|s| s.id == 60).unwrap();
        assert_eq!(qdb.site_name, "羽毛球场");
        assert_eq!(qdb.venue_name, "邱德拔体育馆");
        assert!(qdb.bookable);
        assert_eq!(qdb.courts, Some(12));
        assert_eq!((qdb.open.as_str(), qdb.close.as_str()), ("06:50", "23:00"));
        let ws = sites.iter().find(|s| s.id == 86).unwrap();
        assert_eq!(ws.phone, "010-62756521");
    }

    #[test]
    fn site_resolution() {
        let dir = parse_site_directory(&data("init.json"));
        assert!(dir.iter().any(|s| s.id == 60 && s.site_name == "羽毛球场"));
        // 不重复
        assert_eq!(dir.iter().filter(|s| s.id == 60).count(), 1);
        assert_eq!(
            resolve_site(&dir, "60").unwrap().unwrap().site_name,
            "羽毛球场"
        );
        assert_eq!(resolve_site(&dir, "999").unwrap().unwrap().id, 999);
        assert_eq!(resolve_site(&dir, "羽毛球场").unwrap().unwrap().id, 60);
        assert_eq!(resolve_site(&dir, "五四 羽毛球").unwrap().unwrap().id, 86);
        assert_eq!(resolve_site(&dir, "邱德拔羽毛球").unwrap().unwrap().id, 60);
        let err = resolve_site(&dir, "羽毛球").unwrap_err().to_string();
        assert!(err.contains("多个"), "{err}");
        assert!(resolve_site(&dir, "冰球场").unwrap().is_none());
    }

    #[test]
    fn day_grid_fixture() {
        let g = parse_day_info(&data("dayinfo.json"), "2026-11-28");
        assert!(g.has_date);
        assert_eq!(g.site_name, "羽毛球场");
        assert_eq!(g.venue_name, "邱德拔体育馆");
        assert_eq!(g.dates, ["2026-11-28"]);
        assert_eq!(g.slots.len(), 15);
        assert_eq!(
            (g.slots[0].begin.as_str(), g.slots[0].end.as_str()),
            ("08:00", "09:00")
        );
        assert_eq!(g.courts.len(), 3);
        assert_eq!(g.courts[0].name, "1号");
        assert!(g.courts[0].status.iter().all(|s| *s == Some(4)));
        assert_eq!(g.courts[2].name, "12号");
        assert_eq!(g.courts[2].status[0], Some(2));
        assert_eq!(g.courts[2].status[11], Some(1));
        assert_eq!(g.reservation_hour, Some(12));
        assert_eq!(g.advance_days, Some(4));
        let free = g.free_by_slot();
        assert_eq!(free.len(), 2);
        assert_eq!(free[0].0.begin, "19:00");
        assert_eq!(free[0].1, ["12号"]);
        assert_eq!(free[1].0.begin, "21:00");

        let other = parse_day_info(&data("dayinfo.json"), "2026-11-29");
        assert!(!other.has_date);
        assert!(other.courts.is_empty());
    }

    #[test]
    fn notices_fixture() {
        let n = parse_notices(&data("init.json"));
        assert_eq!(n.len(), 2);
        assert!(n[0].title.contains("邱德拔羽毛球"));
        assert_eq!(n[0].date, "2026-10-30 11:15:46");
        assert!(n[0].text.contains("22:00-23:00 羽毛球场地暂停开放"));
        assert!(!n[0].text.contains('<'));
        assert_eq!(html_to_text("<p>a&nbsp;b</p><p>c</p>"), "a b\nc");
    }

    #[test]
    fn orders_shapes() {
        let v = json!({ "content": [{
            "tradeNo": "T1", "venueName": "邱德拔体育馆", "siteName": "羽毛球场", "spaceName": "3号",
            "startDate": "2026-11-29 19:00", "endDate": "2026-11-29 20:00", "orderStatusName": "已支付", "orderFee": 20
        }], "totalElements": 1 });
        let (orders, total) = parse_orders(&v);
        assert_eq!(total, Some(1));
        assert_eq!(orders[0].id, "T1");
        assert_eq!(orders[0].place, "邱德拔体育馆 羽毛球场 3号");
        assert_eq!(orders[0].time, "2026-11-29 19:00 – 20:00");
        assert_eq!(orders[0].status, "已支付");
        assert_eq!(orders[0].fee, "20");
        let (empty, _) = parse_orders(&json!({ "content": [], "totalElements": 0 }));
        assert!(empty.is_empty());
        assert_eq!(
            booking_url(60),
            "https://epe.pku.edu.cn/venue/venue-reservation/60"
        );
    }
}
