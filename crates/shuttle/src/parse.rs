//! 班车预约 JSON 解析与表单构造（纯函数，单元测试见文件末尾）
//!
//! 协议见 `docs/portal-services-api.md` §3。应答是 `{ e, m, d }`，`e != 0` 为错误，说明在 `m`。

use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use serde_json::Value;

/// 大厅 1 的 8 条线路（`resource_id` → 名称）
pub const ROUTES: &[(u32, &str)] = &[
    (7, "燕园校区→新燕园校区"),
    (4, "新燕园校区→燕园校区"),
    (6, "燕园校区→新燕园校区→200号校区"),
    (2, "200号校区→新燕园校区→燕园校区"),
    (5, "燕园校区→肖家河→西二旗→新燕园校区→200号校区"),
    (3, "200号校区→新燕园校区→西二旗→肖家河→燕园校区"),
    (13, "新燕园校区→200号校区"),
    (14, "200号校区→新燕园校区"),
];

/// 默认查询的两条主线：燕园→新燕园、新燕园→燕园
pub const DEFAULT_ROUTES: [u32; 2] = [7, 4];

pub fn route_name(id: u32) -> &'static str {
    ROUTES
        .iter()
        .find(|(i, _)| *i == id)
        .map_or("未知线路", |(_, n)| n)
}

pub fn check_route(id: u32) -> Result<()> {
    if ROUTES.iter().any(|(i, _)| *i == id) {
        Ok(())
    } else {
        let ids: Vec<String> = ROUTES.iter().map(|(i, _)| i.to_string()).collect();
        bail!("线路只能是 {}（`shuttle routes` 查看）", ids.join("、"))
    }
}

pub fn parse_json(body: &str) -> Result<Value> {
    serde_json::from_str(body).context("响应不是 JSON")
}

/// `e == 0` 返回 `d`，否则返回 `m`
pub fn envelope(body: &str) -> Result<Value> {
    let v = parse_json(body)?;
    let e = v.get("e").and_then(Value::as_i64).unwrap_or(-1);
    if e != 0 {
        let m = v
            .get("m")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("请求失败");
        bail!("班车预约：{m}");
    }
    Ok(v.get("d").cloned().unwrap_or(Value::Null))
}

pub const LAUNCH: &str = "/site/reservation/launch";
pub const CANCEL: &str = "/site/reservation/single-time-cancel";

/// 预约和取消（以及任何非 GET）：掉线后从不自动重发
pub fn is_write(method: &reqwest::Method, path: &str) -> bool {
    pkuinfo_common::replay::is_write_method(method) || path == LAUNCH || path == CANCEL
}

/// e = 10042（请登录）/ 100421（已退出登录）、HTTP 401、跳到登录页 → 会话失效
pub fn session_lost(status: u16, body: &str, location: Option<&str>) -> bool {
    if status == 401 {
        return true;
    }
    if (300..400).contains(&status) {
        return location.is_some_and(|l| l.contains("login") || l.contains("iaaa.pku.edu.cn"));
    }
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.get("e").and_then(Value::as_i64))
        .is_some_and(|e| e == 10042 || e == 100421)
}

fn num(v: Option<&Value>) -> u32 {
    match v {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0) as u32,
        Some(Value::String(s)) => s.parse().unwrap_or(0),
        _ => 0,
    }
}

fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// 一班车
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Departure {
    pub route_id: u32,
    pub route: String,
    /// `YYYY-MM-DD`
    pub date: String,
    /// `HH:mm`
    pub time: String,
    pub time_id: u64,
    pub seats: u32,
    pub total: u32,
}

impl Departure {
    /// 已经发车（`now_date` = `YYYY-MM-DD`，`now_min` = 北京时间当天的分钟数）
    pub fn departed(&self, now_date: &str, now_min: u32) -> bool {
        self.date.as_str() < now_date
            || (self.date == now_date && minutes_of(&self.time).is_some_and(|m| m <= now_min))
    }
}

/// `HH:mm` → 分钟数
pub fn minutes_of(t: &str) -> Option<u32> {
    let (h, m) = t.split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// 补零成 `HH:mm`（`7:00` → `07:00`）
pub fn norm_time(t: &str) -> Result<String> {
    let m = minutes_of(t.trim()).ok_or_else(|| anyhow!("时间要写成 HH:mm，如 07:00"))?;
    Ok(format!("{:02}:{:02}", m / 60, m % 60))
}

/// `YYYY-MM-DD`，且是真实存在的日期
pub fn check_day(d: &str) -> Result<()> {
    chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d")
        .ok()
        .filter(|x| x.format("%Y-%m-%d").to_string() == d)
        .map(|_| ())
        .ok_or_else(|| anyhow!("日期要写成 YYYY-MM-DD"))
}

/// `resource-info-margin` 的 `d`：`d["7"]` 是班次格子列表；`total == 0` 表示那天没有这班车
pub fn parse_grid(d: &Value, route_id: u32) -> Vec<Departure> {
    d.get(route_id.to_string())
        .and_then(Value::as_array)
        .map(|cells| {
            cells
                .iter()
                .filter_map(|c| {
                    let row = c.get("row")?;
                    let total = num(row.get("total"));
                    (total > 0).then(|| Departure {
                        route_id,
                        route: route_name(route_id).to_string(),
                        date: text(c.get("date")),
                        time: text(c.get("yaxis")),
                        time_id: c.get("time_id").and_then(Value::as_u64).unwrap_or(0),
                        seats: num(row.get("margin")),
                        total,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 预约表单 `POST /site/reservation/launch`（班车线路 is_verify = 0，不需要验证码）
pub fn launch_form(dep: &Departure) -> Vec<(&'static str, String)> {
    // 页面的 JSON.stringify 键序：date, period, sub_resource_id
    let data = format!(
        r#"[{{"date":"{}","period":{},"sub_resource_id":0}}]"#,
        dep.date, dep.time_id
    );
    vec![
        ("resource_id", dep.route_id.to_string()),
        ("code", String::new()),
        ("remarks", String::new()),
        ("data", data),
        ("position_data", String::new()),
    ]
}

#[derive(Debug, Clone, PartialEq)]
pub struct Launched {
    pub appointment_id: String,
}

/// `launch` 的应答。e = 2 要额外验证，`jump_list == 1` 表示有未完成的申请
pub fn parse_launch(body: &str) -> Result<Launched> {
    let v = parse_json(body)?;
    let e = v.get("e").and_then(Value::as_i64).unwrap_or(-1);
    let m = v.get("m").and_then(Value::as_str).unwrap_or_default();
    match e {
        0 => {}
        2 => bail!("班车预约需要额外验证（手机令牌/验证码），请到办事大厅网页完成预约"),
        _ => bail!("班车预约：{}", if m.is_empty() { "预约失败" } else { m }),
    }
    let d = v.get("d").cloned().unwrap_or(Value::Null);
    if num(d.get("jump_list")) == 1 {
        bail!("您选择的资源中包含未完成申请的预约，请先在办事大厅完成或取消后再预约");
    }
    Ok(Launched {
        appointment_id: text(d.get("appointment_id")),
    })
}

/// 我的预约里的一行（字段名随服务端，原样保留 `raw`）
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Booking {
    pub id: String,
    /// 可取消的时段 id（`hall_appointment_data_id` 或 `period_list[].data_id`）
    pub data_ids: Vec<String>,
    pub raw: Value,
}

pub fn parse_bookings(d: &Value) -> (u64, Vec<Booking>) {
    let rows: Vec<Booking> = d
        .get("data")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|r| Booking {
                    id: text(r.get("id")),
                    data_ids: data_ids(r),
                    raw: r.clone(),
                })
                .collect()
        })
        .unwrap_or_default();
    let total = d
        .get("total")
        .and_then(Value::as_u64)
        .unwrap_or(rows.len() as u64);
    (total, rows)
}

fn data_ids(row: &Value) -> Vec<String> {
    let mut ids: Vec<String> = row
        .get("period_list")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|p| text(p.get("data_id")))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if ids.is_empty() {
        let one = text(row.get("hall_appointment_data_id"));
        if !one.is_empty() {
            ids.push(one);
        }
    }
    ids
}

/// 一行里值得显示的字段（名字、日期时间、状态），服务端的字段名不固定，按常见名字找
pub fn booking_summary(b: &Booking) -> String {
    const KEYS: &[&str] = &[
        "resource_name",
        "name",
        "title",
        "date",
        "time",
        "start_time",
        "end_time",
        "status_name",
        "status_text",
    ];
    let parts: Vec<String> = KEYS
        .iter()
        .map(|k| text(b.raw.get(*k)))
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        b.raw.to_string()
    } else {
        parts.join("  ")
    }
}

/// 取消表单：`appointment_id` 加 `data_id[0]=…&data_id[1]=…`
pub fn cancel_form(appointment_id: &str, data_ids: &[String]) -> Vec<(String, String)> {
    let mut form = vec![("appointment_id".to_string(), appointment_id.to_string())];
    for (i, id) in data_ids.iter().enumerate() {
        form.push((format!("data_id[{i}]"), id.clone()));
    }
    form
}

/// 取消只允许针对自己预约列表里的一条
pub fn check_appointment_id(id: &str) -> Result<()> {
    if (1..=12).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()) {
        Ok(())
    } else {
        bail!("预约编号应是数字（`shuttle mine` 里的 id）")
    }
}

/// 从预约列表里找出这条预约要取消的时段；`only` 非空时只取其中指定的
pub fn pick_cancel_ids(rows: &[Booking], id: &str, only: &[String]) -> Result<Vec<String>> {
    let row = rows
        .iter()
        .find(|b| b.id == id)
        .ok_or_else(|| anyhow!("这条预约不在你的预约记录里（`shuttle mine`）"))?;
    if row.data_ids.is_empty() {
        bail!("这条预约里找不到可取消的时段 id");
    }
    if only.is_empty() {
        return Ok(row.data_ids.clone());
    }
    for o in only {
        if !row.data_ids.contains(o) {
            bail!(
                "时段 {o} 不属于这条预约（可选：{}）",
                row.data_ids.join("、")
            );
        }
    }
    Ok(only.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fx(name: &str) -> String {
        std::fs::read_to_string(format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    #[test]
    fn envelope_ok_and_error() {
        let d = envelope(&fx("margin.json")).unwrap();
        assert!(d.get("7").is_some());
        let e = envelope(r#"{"e":1,"m":"预约已满","d":null}"#).unwrap_err();
        assert!(e.to_string().contains("预约已满"));
    }

    #[test]
    fn session_loss() {
        assert!(session_lost(401, "", None));
        assert!(session_lost(200, r#"{"e":10042,"m":"请登录"}"#, None));
        assert!(session_lost(200, r#"{"e":100421}"#, None));
        assert!(session_lost(
            302,
            "",
            Some("https://iaaa.pku.edu.cn/iaaa/oauth.jsp")
        ));
        assert!(!session_lost(302, "", Some("/v2/reserve/hallView")));
        assert!(!session_lost(200, r#"{"e":0,"d":{}}"#, None));
        assert!(!session_lost(200, "<html>", None));
        // 普通错误（验证码、名额）不是掉线
        assert!(!session_lost(200, r#"{"e":1,"m":"验证码已过期"}"#, None));
        assert!(!session_lost(302, "", Some("/site/reservation/captcha")));
    }

    #[test]
    fn bookings_and_cancels_are_writes() {
        use reqwest::Method;
        assert!(is_write(&Method::POST, LAUNCH));
        assert!(is_write(&Method::POST, CANCEL));
        assert!(is_write(&Method::GET, LAUNCH));
        assert!(is_write(&Method::GET, CANCEL));
        assert!(!is_write(
            &Method::GET,
            "/site/reservation/resource-info-margin"
        ));
        assert!(!is_write(&Method::GET, "/site/reservation/my-list-time"));
    }

    #[test]
    fn grid_skips_departures_that_do_not_run() {
        let d = envelope(&fx("margin.json")).unwrap();
        let deps = parse_grid(&d, 7);
        assert_eq!(deps.len(), 1);
        let dep = &deps[0];
        assert_eq!(dep.date, "2026-11-28");
        assert_eq!(dep.time, "07:00");
        assert_eq!(dep.time_id, 39);
        assert_eq!((dep.seats, dep.total), (895, 900));
        assert_eq!(dep.route, "燕园校区→新燕园校区");
        assert!(parse_grid(&d, 4).is_empty());
    }

    #[test]
    fn departed_compares_beijing_clock() {
        let dep = Departure {
            route_id: 7,
            route: String::new(),
            date: "2026-11-28".into(),
            time: "07:00".into(),
            time_id: 39,
            seats: 1,
            total: 1,
        };
        assert!(dep.departed("2026-11-28", 7 * 60));
        assert!(!dep.departed("2026-11-28", 6 * 60 + 59));
        assert!(dep.departed("2026-11-29", 0));
        assert!(!dep.departed("2026-11-27", 23 * 60));
    }

    #[test]
    fn launch_form_matches_page() {
        let dep = parse_grid(&envelope(&fx("margin.json")).unwrap(), 7).remove(0);
        let form = launch_form(&dep);
        let get = |k: &str| form.iter().find(|(n, _)| *n == k).unwrap().1.clone();
        assert_eq!(get("resource_id"), "7");
        assert_eq!(
            get("data"),
            r#"[{"date":"2026-11-28","period":39,"sub_resource_id":0}]"#
        );
        assert_eq!(get("code"), "");
        assert_eq!(get("position_data"), "");
        assert!(serde_json::from_str::<Value>(&get("data")).is_ok());
    }

    #[test]
    fn launch_answers() {
        let ok = parse_launch(r#"{"e":0,"m":"操作成功","d":{"appointment_id":123456}}"#).unwrap();
        assert_eq!(ok.appointment_id, "123456");
        let two = parse_launch(r#"{"e":2,"m":"需要验证"}"#).unwrap_err();
        assert!(two.to_string().contains("额外验证"));
        let full = parse_launch(r#"{"e":1,"m":"已约满"}"#).unwrap_err();
        assert!(full.to_string().contains("已约满"));
        let jump = parse_launch(r#"{"e":0,"d":{"jump_list":1}}"#).unwrap_err();
        assert!(jump.to_string().contains("未完成申请"));
    }

    #[test]
    fn bookings_and_cancel_ids() {
        let (total, rows) = parse_bookings(&envelope(&fx("mine-empty.json")).unwrap());
        assert_eq!((total, rows.len()), (0, 0));

        let d = json!({"total":2,"data":[
            {"id":501,"hall_appointment_data_id":9001,"resource_name":"燕园校区→新燕园校区","date":"2026-11-29"},
            {"id":502,"period_list":[{"data_id":9101},{"data_id":9102}]}
        ]});
        let (total, rows) = parse_bookings(&d);
        assert_eq!(total, 2);
        assert_eq!(rows[0].id, "501");
        assert_eq!(rows[0].data_ids, vec!["9001"]);
        assert_eq!(rows[1].data_ids, vec!["9101", "9102"]);
        assert!(booking_summary(&rows[0]).contains("燕园校区→新燕园校区"));

        assert_eq!(pick_cancel_ids(&rows, "501", &[]).unwrap(), vec!["9001"]);
        assert_eq!(
            pick_cancel_ids(&rows, "502", &["9102".to_string()]).unwrap(),
            vec!["9102"]
        );
        assert!(pick_cancel_ids(&rows, "502", &["1".to_string()]).is_err());
        assert!(pick_cancel_ids(&rows, "999", &[]).is_err());
    }

    #[test]
    fn cancel_form_uses_indexed_data_ids() {
        let form = cancel_form("501", &["9101".into(), "9102".into()]);
        assert_eq!(
            form,
            vec![
                ("appointment_id".to_string(), "501".to_string()),
                ("data_id[0]".to_string(), "9101".to_string()),
                ("data_id[1]".to_string(), "9102".to_string()),
            ]
        );
        assert!(check_appointment_id("501").is_ok());
        assert!(check_appointment_id("5x").is_err());
        assert!(check_appointment_id("").is_err());
    }

    #[test]
    fn input_checks() {
        assert!(check_route(7).is_ok());
        assert!(check_route(8).is_err());
        assert_eq!(norm_time("7:00").unwrap(), "07:00");
        assert!(norm_time("25:00").is_err());
        assert!(check_day("2026-11-28").is_ok());
        assert!(check_day("2026-02-30").is_err());
        assert!(check_day("2026-1-5").is_err());
    }
}
