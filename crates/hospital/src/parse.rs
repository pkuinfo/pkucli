//! 校医院 JSON 解析与请求参数构造（纯函数，单元测试见文件末尾）
//!
//! 协议见 `docs/portal-services-api.md` §4。i看牙的应答是 `{ Head: { ErrorNo, ErrorStr }, Data }`，
//! 报告系统的是 `{ success, rows, msg }`。每个请求的查询参数照抄官网页面里的写法。

use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use serde_json::Value;

pub fn parse_json(body: &str) -> Result<Value> {
    serde_json::from_str(body).context("响应不是 JSON")
}

fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn clean(v: Option<&Value>) -> String {
    let s = text(v);
    let s = s.trim();
    if s == "null" || s == "undefined" {
        String::new()
    } else {
        s.to_string()
    }
}

// ─── i看牙：会话 ──────────────────────────────────────────

/// `/api/api/accounts/validate` 返回的用户资料（`sessionKey` 就是门户 token）
#[derive(Debug, Clone, PartialEq)]
pub struct DentalSession {
    pub session_key: String,
    pub uid: String,
    pub name: String,
    pub phone: String,
    /// `children1..3`，没有的为空串（儿童口腔用孩子的名字预约）
    pub children: [String; 3],
}

pub fn parse_validate(body: &str) -> Result<DentalSession> {
    let v = parse_json(body).context("i看牙登录响应无法解析")?;
    let ok = text(v.get("errCode")) == "0";
    let user = v.get("user").filter(|u| u.is_object());
    let Some(user) = user.filter(|_| ok) else {
        let msg = clean(v.get("errMsg"));
        bail!(
            "{}",
            if msg.is_empty() {
                "i看牙登录失败"
            } else {
                &msg
            }
        );
    };
    let session_key = clean(user.get("token"));
    let uid = clean(user.get("userid"));
    if session_key.is_empty() || uid.is_empty() {
        bail!("i看牙登录失败：未拿到凭证");
    }
    Ok(DentalSession {
        session_key,
        uid,
        name: clean(user.get("username")),
        phone: clean(user.get("phone")),
        children: [
            clean(user.get("children1")),
            clean(user.get("children2")),
            clean(user.get("children3")),
        ],
    })
}

/// 预约（Upload）和取消（UpdateAppt）：掉线后从不自动重发
pub fn is_dental_write(op: &str) -> bool {
    matches!(op, "Upload" | "UpdateAppt")
}

/// 掉线：HTTP 401、页面都会先检查的 `message` 应答（ASP.NET 自己的错误叫 `Message`），
/// 或错误头里在说登录 / 会话
pub fn dental_lost(status: u16, body: &str) -> bool {
    if status == 401 {
        return true;
    }
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return false;
    };
    if !v.is_object() {
        return false;
    }
    if v.get("Head").is_none() && (v.get("message").is_some() || v.get("Message").is_some()) {
        return true;
    }
    let no = text(v.pointer("/Head/ErrorNo"));
    if no.is_empty() || no == "0" {
        return false;
    }
    let why = text(v.pointer("/Head/ErrorStr")).to_lowercase();
    // 「验证码已过期 / 失效」之类说的是码，不是登录
    if ["验证码", "校验码", "动态码", "短信", "令牌码"]
        .iter()
        .any(|k| why.contains(k))
    {
        return false;
    }
    ["登录", "过期", "失效", "会话", "session", "token", "授权"]
        .iter()
        .any(|k| why.contains(k))
}

/// i看牙应答 → `Data`；`ErrorNo != 0` 时返回 `ErrorStr`
pub fn dental_data(body: &str) -> Result<Value> {
    let v = parse_json(body).context("i看牙没有正常响应")?;
    if let Some(m) = v.get("message").or_else(|| v.get("Message")) {
        if v.get("Head").is_none() {
            bail!("i看牙：{}", m.as_str().unwrap_or("请求失败"));
        }
    }
    let no = text(v.pointer("/Head/ErrorNo"));
    if !no.is_empty() && no != "0" {
        let why = text(v.pointer("/Head/ErrorStr"));
        bail!("i看牙：{}", if why.is_empty() { "请求失败" } else { &why });
    }
    Ok(v.get("Data").cloned().unwrap_or(Value::Null))
}

// ─── i看牙：请求参数（照抄页面） ──────────────────────────

pub type Query = Vec<(&'static str, String)>;

fn id_param(v: u64) -> String {
    v.to_string()
}

/// 预约项目的名字（GetNeeds 的 value → 页面里的名字）
pub fn need_name(need: u64) -> String {
    match need {
        19 => "洁治(洗牙)",
        20 => "牙周系统治疗",
        21 => "充填治疗(补牙)",
        22 => "根管治疗(治牙)",
        23 => "修复治疗(镶牙)",
        24 => "种植修复(种牙)",
        25 => "正畸初诊咨询",
        26 => "拔牙",
        28 => "正畸(保持器)",
        29 => "儿童口腔(15岁以下)",
        other => return format!("项目 {other}"),
    }
    .to_string()
}

pub const CHILD_NEED: u64 = 29;

pub fn need_note(need: u64) -> Option<&'static str> {
    match need {
        25 => Some("仅限正畸咨询，正畸复诊请拨打 62754203 预约（正畸所有项目均为自费项目）"),
        26 => Some("如服用某些特殊药物，请先致电 62754203 咨询"),
        29 => Some("儿童口腔退号需提前 4 小时"),
        _ => None,
    }
}

pub const RULES: &str = "每周只能预约一个初诊号；下周同一天的号每天 09:00 放出；退号需在就诊前 4 小时以上；爽约将暂停一个月的网上预约。";

/// Sappt.html：`GetNeeds?sessionKey=&uid=`
pub fn q_needs(s: &DentalSession) -> Query {
    vec![
        ("sessionKey", s.session_key.clone()),
        ("uid", s.uid.clone()),
    ]
}

/// SapptDtl.html：`GetDoctor?sessionKey=&need=&uid=`
pub fn q_doctors(s: &DentalSession, need: u64) -> Query {
    vec![
        ("sessionKey", s.session_key.clone()),
        ("need", id_param(need)),
        ("uid", s.uid.clone()),
    ]
}

/// SapptDtl.html：`GetYyrq?sessionKey=&uid=&need=&doctor=`
pub fn q_slots(s: &DentalSession, need: u64, doctor: u64) -> Query {
    vec![
        ("sessionKey", s.session_key.clone()),
        ("uid", s.uid.clone()),
        ("need", id_param(need)),
        ("doctor", id_param(doctor)),
    ]
}

/// List.html：`GetApptList?sessionKey=&uid=`
pub fn q_appts(s: &DentalSession) -> Query {
    q_needs(s)
}

/// SapptDtl.html：`Upload?sessionKey=&id=&name=&yyxh=&phone=`。
/// `name` 默认是本人；儿童口腔（29）用选中的孩子（`child` 1–3）的名字。手机号不在资料里时页面会拦住
pub fn q_book(s: &DentalSession, need: u64, yyxh: u64, child: Option<u8>) -> Result<Query> {
    if s.phone.is_empty() {
        bail!("i看牙个人资料里没有手机号：请先在 i看牙 网页的「我的」里填写联系方式");
    }
    let name = match child {
        Some(c) => {
            if need != CHILD_NEED {
                bail!("只有儿童口腔（29）可以给孩子预约");
            }
            if !(1..=3).contains(&c) {
                bail!("--child 只能是 1、2 或 3");
            }
            let n = &s.children[usize::from(c) - 1];
            if n.is_empty() {
                bail!("请在 i看牙 的「我的」里添加儿童资料");
            }
            n.clone()
        }
        None => {
            if need == CHILD_NEED {
                bail!("儿童口腔要指定为哪个孩子预约（--child 1–3，见 `hospital departments`）");
            }
            s.name.clone()
        }
    };
    if name.is_empty() {
        bail!("i看牙个人资料里没有姓名");
    }
    Ok(vec![
        ("sessionKey", s.session_key.clone()),
        ("id", s.uid.clone()),
        ("name", name),
        ("yyxh", id_param(yyxh)),
        ("phone", s.phone.clone()),
    ])
}

/// List.html：`UpdateAppt?sessionKey=&uid=&yyxh=`
pub fn q_cancel(s: &DentalSession, yyxh: u64) -> Query {
    vec![
        ("sessionKey", s.session_key.clone()),
        ("uid", s.uid.clone()),
        ("yyxh", id_param(yyxh)),
    ]
}

// ─── i看牙：应答 ──────────────────────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Project {
    pub need: u64,
    pub name: String,
    pub bookable: bool,
    pub status: String,
    pub note: Option<&'static str>,
}

/// `GetNeeds`：每行两个项目
pub fn parse_needs(data: &Value) -> Vec<Project> {
    let mut out = Vec::new();
    for row in data
        .get("Needs")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        for (v, t, o) in [("value", "text", "Online"), ("value2", "text2", "Online2")] {
            let need = text(row.get(v)).parse::<u64>().unwrap_or(0);
            if need == 0 {
                continue;
            }
            let status = text(row.get(o));
            out.push(Project {
                need,
                name: text(row.get(t)),
                bookable: status == "可预约",
                status,
                note: need_note(need),
            });
        }
    }
    out.sort_by_key(|p| p.need);
    out
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Doctor {
    pub doctor: u64,
    pub name: String,
    pub dept: String,
    pub left: u32,
    pub fee: Option<f64>,
    pub profile: String,
}

/// `GetDoctor`：`text` 形如 `颌面外科-<姓名>\t余号-12`，`memo` 形如 `医事服务费-30元`
pub fn parse_doctors(data: &Value) -> Vec<Doctor> {
    data.get("Doctor")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|d| {
                    let t = text(d.get("text"));
                    let head = t.split('\t').next().unwrap_or_default();
                    let (dept, name) = head.split_once('-').unwrap_or(("", head));
                    Doctor {
                        doctor: text(d.get("value")).parse().unwrap_or(0),
                        name: name.trim().to_string(),
                        dept: dept.trim().to_string(),
                        left: t
                            .split_once("余号-")
                            .map(|(_, r)| {
                                r.chars()
                                    .take_while(char::is_ascii_digit)
                                    .collect::<String>()
                            })
                            .and_then(|n| n.parse().ok())
                            .unwrap_or(0),
                        fee: fee_of(&text(d.get("memo"))),
                        profile: text(d.get("profile")),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `医事服务费-30元` → 30
fn fee_of(memo: &str) -> Option<f64> {
    let before = memo.split_once('元')?.0;
    let digits: String = before
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    digits.parse().ok()
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Slot {
    pub yyxh: u64,
    /// `YYYY-MM-DD`
    pub date: String,
    pub time: String,
    pub weekday: String,
}

/// 页面只给 `MM-DD`：已过去半年以上的月份算作明年
pub fn slot_year(month: u32, now_year: i32, now_month: u32) -> i32 {
    now_year + i32::from((month as i32) < now_month as i32 - 6)
}

/// `GetYyrq`：`text` 形如 `12-01 08:00\t星期二`，`value` 是预约序号（yyxh）
pub fn parse_slots(data: &Value, now_year: i32, now_month: u32) -> Vec<Slot> {
    data.get("YYRQ")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|y| {
                    let t = text(y.get("text"));
                    let mut parts = t.split_whitespace();
                    let md = parts.next()?;
                    let time = parts.next()?;
                    let weekday = parts.next().unwrap_or_default();
                    let (mm, dd) = md.split_once('-')?;
                    let month: u32 = mm.parse().ok()?;
                    Some(Slot {
                        yyxh: text(y.get("value")).parse().ok()?,
                        date: format!(
                            "{}-{:02}-{:02}",
                            slot_year(month, now_year, now_month),
                            month,
                            dd.parse::<u32>().ok()?
                        ),
                        time: time.to_string(),
                        weekday: weekday.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Appointment {
    pub yyxh: u64,
    pub patient: String,
    pub project: String,
    pub doctor: String,
    pub time: String,
    pub status: String,
    pub cancellable: bool,
}

/// List.html 的状态：9 锁定、-1 已取消、1 完成、2 停诊、3 爽约；其余可取消（评价过的除外）
fn appt_status(code: &str) -> Option<&'static str> {
    match code {
        "9" => Some("锁定"),
        "-1" => Some("已取消"),
        "1" => Some("已完成"),
        "2" => Some("停诊"),
        "3" => Some("爽约"),
        _ => None,
    }
}

/// `GetApptList`
pub fn parse_appointments(data: &Value) -> Vec<Appointment> {
    data.get("List")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|r| {
                    let fixed = appt_status(&text(r.get("Status")));
                    let rated = r.get("IsRemark").is_some_and(|v| {
                        v.as_bool().unwrap_or(false)
                            || v.as_i64().is_some_and(|n| n != 0)
                            || v.as_str().is_some_and(|s| !s.is_empty() && s != "0")
                    });
                    Appointment {
                        yyxh: text(r.get("XH")).parse().unwrap_or(0),
                        patient: text(r.get("Name")),
                        project: text(r.get("Need")),
                        doctor: text(r.get("Doctor")),
                        time: text(r.get("YYRQ")),
                        status: fixed
                            .unwrap_or(if rated { "待评价" } else { "已预约" })
                            .to_string(),
                        cancellable: fixed.is_none() && !rated,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

// ─── 报告：二次验证与列表 ─────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct Gate {
    pub pass: bool,
    pub otp_bind: bool,
    pub mobile_mask: Option<String>,
}

/// `getCheckCodePass.do` → `{ success, checkCodePass, otpBind, mobileMask, errMsg }`
pub fn parse_gate(body: &str) -> Result<Gate> {
    let v = parse_json(body).context("报告系统没有正常响应")?;
    if v.get("success").and_then(Value::as_bool) != Some(true) {
        let msg = text(v.get("errMsg"));
        bail!(
            "{}",
            if msg.is_empty() {
                "报告系统登录已失效，请重新登录"
            } else {
                &msg
            }
        );
    }
    Ok(Gate {
        pass: v.get("checkCodePass").and_then(Value::as_bool) == Some(true),
        otp_bind: v.get("otpBind").and_then(Value::as_bool) == Some(true),
        mobile_mask: Some(text(v.get("mobileMask"))).filter(|s| !s.is_empty()),
    })
}

/// `validOTPCode.do` / `validSMSCode.do` / `sendSMSCode.do` → `{ success, errMsg }`
pub fn check_result(body: &str, what: &str) -> Result<()> {
    let v = parse_json(body).with_context(|| format!("{what}没有正常响应"))?;
    if v.get("success").and_then(Value::as_bool) == Some(true) {
        return Ok(());
    }
    let msg = ["errMsg", "msg"]
        .iter()
        .map(|k| text(v.get(*k)))
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| "失败".into());
    Err(anyhow!("{what}：{msg}"))
}

/// 掉线：HTTP 401、跳到登录页，或正文是登录页 HTML
pub fn reports_lost(status: u16, location: Option<&str>, url: &str, body: &str) -> bool {
    if status == 401 {
        return true;
    }
    if (300..400).contains(&status)
        && location.is_some_and(|l| l.contains("login.jsp") || l.contains("iaaa.pku.edu.cn"))
    {
        return true;
    }
    if url.contains("/hospital2017/login.jsp") {
        return true;
    }
    body.len() < 20_000 && body.contains("<html") && body.contains("login.jsp")
}

/// 列表应答说「还没做二次验证」（门槛可能按调用而不是按会话检查）
pub fn gate_refused(body: &str) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return false;
    };
    if v.get("success").and_then(Value::as_bool) != Some(false) {
        return false;
    }
    let msg = format!("{}{}", text(v.get("msg")), text(v.get("errMsg")));
    ["验证", "令牌", "校验码", "验证码"]
        .iter()
        .any(|k| msg.contains(k))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 体检报告（按年份）
    Health,
    /// 检验报告（Lis）
    Lab,
    /// 检查报告（Ris）
    Exam,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Health => "体检",
            Kind::Lab => "检验",
            Kind::Exam => "检查",
        }
    }

    /// 检验 / 检查报告的 `type` 参数
    pub fn lab_type(self) -> Option<&'static str> {
        match self {
            Kind::Health => None,
            Kind::Lab => Some("Lis"),
            Kind::Exam => Some("Ris"),
        }
    }
}

pub const LAB_MIN_DATE: &str = "20220901";

/// `YYYYMMDD` 且是真实日期
pub fn valid_ymd(d: &str) -> bool {
    d.len() == 8
        && chrono::NaiveDate::parse_from_str(d, "%Y%m%d")
            .map(|x| x.format("%Y%m%d").to_string() == d)
            .unwrap_or(false)
}

/// 检验 / 检查的日期范围检查，顺序和提示照抄页面（`today` 为北京时间 `YYYYMMDD`）
pub fn check_lab_range(start: &str, end: &str, today: &str) -> Result<()> {
    if !valid_ymd(start) {
        bail!("起始日期格式不正确");
    }
    if !valid_ymd(end) {
        bail!("终止日期格式不正确");
    }
    if start < LAB_MIN_DATE {
        bail!("起始日期不能早于 2022-09-01");
    }
    if end > today {
        bail!("结束日期不能晚于今天");
    }
    if start > end {
        bail!("起始日期不能晚于结束日期");
    }
    Ok(())
}

pub fn q_health_files(year: &str) -> Result<Query> {
    if year.len() != 4 || !year.bytes().all(|b| b.is_ascii_digit()) {
        bail!("体检报告年份格式不对（YYYY）");
    }
    Ok(vec![("year", year.to_string())])
}

pub fn q_lab_files(kind: Kind, start: &str, end: &str, today: &str) -> Result<Query> {
    let t = kind
        .lab_type()
        .ok_or_else(|| anyhow!("体检报告按年份查询"))?;
    check_lab_range(start, end, today)?;
    Ok(vec![
        ("type", t.to_string()),
        ("startDate", start.to_string()),
        ("endDate", end.to_string()),
    ])
}

/// 下载地址的查询串：`year=&key=&_rand=`（体检）或 `type=&key=&_rand=`（检验 / 检查）
pub fn q_download(kind: Kind, year: Option<&str>, key: &str, rand: &str) -> Result<Query> {
    if key.is_empty() || key.len() > 300 {
        bail!("报告缺少 key");
    }
    let first = match kind.lab_type() {
        Some(t) => ("type", t.to_string()),
        None => {
            let y = year.unwrap_or_default();
            q_health_files(y)?;
            ("year", y.to_string())
        }
    };
    Ok(vec![
        first,
        ("key", key.to_string()),
        ("_rand", rand.to_string()),
    ])
}

/// 缓存破坏参数：页面用 `new Date().getTime() + Math.random().toString(36).substring(2)`
pub fn download_rand(now_ms: i64, r: u64) -> String {
    format!("{now_ms}{}", base36(r))
}

fn base36(mut n: u64) -> String {
    if n == 0 {
        return "0".into();
    }
    let mut out = Vec::new();
    while n > 0 {
        out.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize]);
        n /= 36;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// 体检报告的日期：key 里第一段合法的 8 位 19xx/20xx 数字（页面的 formatHealthFileDate）
pub fn health_date(key: &str) -> Option<String> {
    key.split(|c: char| !c.is_ascii_digit())
        .find(|run| {
            run.len() == 8 && (run.starts_with("19") || run.starts_with("20")) && valid_ymd(run)
        })
        .map(str::to_string)
}

/// 检验 / 检查报告的日期：key 以 `_` 分隔的第三段（8 位数字）
pub fn lab_date(key: &str) -> Option<String> {
    key.split('_')
        .nth(2)
        .filter(|p| p.len() == 8 && p.bytes().all(|b| b.is_ascii_digit()))
        .map(str::to_string)
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Report {
    /// 服务端的文件 key（只在内部用，不显示）
    #[serde(skip)]
    pub key: String,
    /// `YYYYMMDD`
    pub date: Option<String>,
    /// 同一天的第几份（新的 key 在前）
    pub n: usize,
    /// 同一天共几份
    pub count: usize,
    pub title: String,
}

/// 把列表应答的 `rows` 排成页面显示的样子：key 新的在前，按日期编号
pub fn parse_reports(v: &Value, kind: Kind) -> Vec<Report> {
    let mut keys: Vec<String> = v
        .get("rows")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(|f| text(f.get("key"))).collect())
        .unwrap_or_default();
    keys.sort_by(|a, b| b.cmp(a));
    let dated: Vec<(String, Option<String>)> = keys
        .into_iter()
        .map(|k| {
            let d = match kind {
                Kind::Health => health_date(&k),
                _ => lab_date(&k),
            };
            (k, d)
        })
        .collect();
    dated
        .iter()
        .enumerate()
        .map(|(i, (key, date))| {
            let n = dated[..=i].iter().filter(|(_, d)| d == date).count();
            let count = dated.iter().filter(|(_, d)| d == date).count();
            let day = date
                .as_deref()
                .map(|d| format!("{}年{}月{}日 ", &d[0..4], &d[4..6], &d[6..8]))
                .unwrap_or_default();
            let part = if count > 1 {
                format!("（第{n}份）")
            } else {
                String::new()
            };
            Report {
                key: key.clone(),
                date: date.clone(),
                n,
                count,
                title: format!("{day}{}报告{part}", kind.name()),
            }
        })
        .collect()
}

/// 体检报告的年份目录（`listAllDirs.do`），新的在前
pub fn parse_years(v: &Value) -> Vec<String> {
    let mut years: Vec<String> = v
        .get("rows")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|d| text(d.get("name")))
                .filter(|y| y.len() == 4 && y.bytes().all(|b| b.is_ascii_digit()))
                .collect()
        })
        .unwrap_or_default();
    years.sort_by(|a, b| b.cmp(a));
    years
}

/// 列表应答：`success == true` 返回 JSON，否则返回 `msg`
pub fn check_list(body: &str) -> Result<Value> {
    let v = parse_json(body).context("校医院报告系统没有正常响应")?;
    if v.get("success").and_then(Value::as_bool) == Some(true) {
        return Ok(v);
    }
    let msg = ["msg", "errMsg"]
        .iter()
        .map(|k| text(v.get(*k)))
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| "查询失败".into());
    Err(anyhow!("校医院报告系统：{msg}"))
}

/// 下载应答是 PDF（`%PDF`）
pub fn is_pdf(bytes: &[u8]) -> bool {
    bytes.starts_with(b"%PDF")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fx(name: &str) -> Value {
        let path = format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn session() -> DentalSession {
        DentalSession {
            session_key: "KEY0123456789".into(),
            uid: "2600000001".into(),
            name: "张三".into(),
            phone: "13800000000".into(),
            children: ["小明".into(), String::new(), String::new()],
        }
    }

    #[test]
    fn validate_answer() {
        let ok = r#"{"errCode":"0","user":{"token":"abc","userid":"2600000001","username":"张三","phone":"138","children1":"小明","children2":"null","children3":null}}"#;
        let s = parse_validate(ok).unwrap();
        assert_eq!(s.session_key, "abc");
        assert_eq!(s.uid, "2600000001");
        assert_eq!(s.children, ["小明", "", ""]);
        let bad = parse_validate(r#"{"errCode":"1","errMsg":"token无效"}"#).unwrap_err();
        assert!(bad.to_string().contains("token无效"));
        assert!(parse_validate(r#"{"errCode":"0","user":{"token":"","userid":"1"}}"#).is_err());
        assert!(parse_validate("<html>").is_err());
    }

    #[test]
    fn lost_session_detection() {
        assert!(dental_lost(401, ""));
        assert!(dental_lost(200, r#"{"message":"已拒绝为此请求授权。"}"#));
        assert!(dental_lost(500, r#"{"Message":"出错"}"#));
        assert!(dental_lost(
            200,
            r#"{"Head":{"ErrorNo":"9","ErrorStr":"登录已过期"}}"#
        ));
        assert!(!dental_lost(
            200,
            r#"{"Head":{"ErrorNo":"5","ErrorStr":"号源已被预约"}}"#
        ));
        assert!(!dental_lost(200, r#"{"Head":{"ErrorNo":"0"},"Data":{}}"#));
        assert!(!dental_lost(200, "not json"));
        assert!(!dental_lost(
            200,
            r#"{"Head":{"ErrorNo":"3","ErrorStr":"验证码已过期"}}"#
        ));
        assert!(!dental_lost(
            200,
            r#"{"Head":{"ErrorNo":"3","ErrorStr":"短信校验码失效，请重新获取"}}"#
        ));
    }

    #[test]
    fn dental_writes() {
        assert!(is_dental_write("Upload"));
        assert!(is_dental_write("UpdateAppt"));
        for op in ["GetNeeds", "GetDoctor", "GetYyrq", "GetApptList"] {
            assert!(!is_dental_write(op), "{op}");
        }
    }

    #[test]
    fn data_or_error_text() {
        let body = serde_json::to_string(&fx("appts-empty.json")).unwrap();
        assert!(dental_data(&body).is_ok());
        let e = dental_data(r#"{"Head":{"ErrorNo":"7","ErrorStr":"本周已有初诊号"}}"#).unwrap_err();
        assert_eq!(e.to_string(), "i看牙：本周已有初诊号");
        assert!(dental_data(r#"{"message":"拒绝"}"#).is_err());
    }

    #[test]
    fn queries_follow_the_pages() {
        let s = session();
        let keys = |q: &Query| q.iter().map(|(k, _)| *k).collect::<Vec<_>>();
        assert_eq!(keys(&q_needs(&s)), ["sessionKey", "uid"]);
        assert_eq!(keys(&q_doctors(&s, 26)), ["sessionKey", "need", "uid"]);
        assert_eq!(
            keys(&q_slots(&s, 26, 57)),
            ["sessionKey", "uid", "need", "doctor"]
        );
        assert_eq!(keys(&q_cancel(&s, 2164931)), ["sessionKey", "uid", "yyxh"]);
        let book = q_book(&s, 26, 2164931, None).unwrap();
        assert_eq!(keys(&book), ["sessionKey", "id", "name", "yyxh", "phone"]);
        assert_eq!(book[2].1, "张三");
    }

    #[test]
    fn booking_rules() {
        let s = session();
        // 儿童口腔必须指定孩子，别的项目不能指定
        assert!(q_book(&s, 29, 1, None).is_err());
        assert_eq!(q_book(&s, 29, 1, Some(1)).unwrap()[2].1, "小明");
        assert!(q_book(&s, 29, 1, Some(2)).is_err());
        assert!(q_book(&s, 29, 1, Some(4)).is_err());
        assert!(q_book(&s, 26, 1, Some(1)).is_err());
        let mut nophone = session();
        nophone.phone.clear();
        assert!(q_book(&nophone, 26, 1, None)
            .unwrap_err()
            .to_string()
            .contains("手机号"));
    }

    #[test]
    fn needs_from_sample() {
        let data = fx("needs.json")["Data"].clone();
        let p = parse_needs(&data);
        assert_eq!(p.len(), 10);
        assert_eq!(p[0].need, 19);
        assert!(!p[0].bookable);
        let child = p.iter().find(|x| x.need == 29).unwrap();
        assert!(child.bookable);
        assert!(child.note.is_some());
        assert_eq!(need_name(26), "拔牙");
        assert_eq!(need_name(99), "项目 99");
    }

    #[test]
    fn doctors_from_sample() {
        let data = fx("doctors.json")["Data"].clone();
        let d = parse_doctors(&data);
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].doctor, 57);
        assert_eq!(d[0].dept, "颌面外科");
        assert_eq!(d[0].name, "<doctor>");
        assert_eq!(d[0].left, 12);
        assert_eq!(d[0].fee, Some(30.0));
        assert_eq!(d[1].left, 15);
        assert_eq!(d[1].fee, Some(50.0));
        assert_eq!(fee_of("医事服务费-12.5元"), Some(12.5));
        assert_eq!(fee_of("免费"), None);
    }

    #[test]
    fn slots_from_sample() {
        let data = fx("slots.json")["Data"].clone();
        let s = parse_slots(&data, 2026, 11);
        assert_eq!(s.len(), 3);
        assert_eq!(s[0].yyxh, 2164931);
        assert_eq!(s[0].date, "2026-12-01");
        assert_eq!(s[0].time, "08:00");
        assert_eq!(s[0].weekday, "星期二");
        // 12 月看 01 月的号 → 明年
        let jan = json!({"YYYRQ":null,"YYRQ":[{"text":"01-05 09:00\t星期一","value":"7"}]});
        assert_eq!(parse_slots(&jan, 2026, 12)[0].date, "2027-01-05");
        assert_eq!(slot_year(1, 2026, 7), 2026);
        assert_eq!(slot_year(1, 2026, 8), 2027);
    }

    #[test]
    fn appointments() {
        assert!(parse_appointments(&fx("appts-empty.json")["Data"]).is_empty());
        let data = json!({"List":[
            {"XH":11,"Name":"张三","Need":"拔牙","Doctor":"某医生","YYRQ":"2026-12-01 08:00","Status":0,"IsRemark":0},
            {"XH":12,"Status":"1"},
            {"XH":13,"Status":"-1"},
            {"XH":14,"Status":0,"IsRemark":1},
            {"XH":15,"Status":"3"}
        ]});
        let a = parse_appointments(&data);
        assert_eq!(a[0].status, "已预约");
        assert!(a[0].cancellable);
        assert_eq!((a[1].status.as_str(), a[1].cancellable), ("已完成", false));
        assert_eq!(a[2].status, "已取消");
        assert_eq!((a[3].status.as_str(), a[3].cancellable), ("待评价", false));
        assert_eq!(a[4].status, "爽约");
    }

    #[test]
    fn gate_from_sample() {
        let notes = fx("report-notes.json");
        let body = notes["getCheckCodePass.do"].to_string();
        let g = parse_gate(&body).unwrap();
        assert!(!g.pass && g.otp_bind);
        assert!(g.mobile_mask.is_some());
        assert!(
            parse_gate(r#"{"success":true,"checkCodePass":true}"#)
                .unwrap()
                .pass
        );
        assert!(parse_gate(r#"{"success":false,"errMsg":"未登录"}"#).is_err());
        assert!(check_result(r#"{"success":true}"#, "验证").is_ok());
        assert!(
            check_result(r#"{"success":false,"errMsg":"验证码错误"}"#, "验证")
                .unwrap_err()
                .to_string()
                .contains("验证码错误")
        );
    }

    #[test]
    fn report_session_checks() {
        assert!(reports_lost(401, None, "x", ""));
        assert!(reports_lost(302, Some("/hospital2017/login.jsp"), "x", ""));
        assert!(reports_lost(
            200,
            None,
            "http://h/hospital2017/login.jsp",
            ""
        ));
        assert!(reports_lost(200, None, "x", "<html>…login.jsp…</html>"));
        assert!(!reports_lost(200, None, "x", r#"{"success":true}"#));
        assert!(gate_refused(
            r#"{"success":false,"msg":"请先进行手机令牌验证"}"#
        ));
        assert!(!gate_refused(r#"{"success":false,"msg":"系统繁忙"}"#));
        assert!(!gate_refused(r#"{"success":true}"#));
    }

    #[test]
    fn lab_date_rules() {
        assert!(!valid_ymd("20260229") && valid_ymd("20240229"));
        let ok = |a: &str, b: &str| check_lab_range(a, b, "20261128");
        assert!(ok("20260601", "20261128").is_ok());
        assert!(ok("2026-06-01", "20261128")
            .unwrap_err()
            .to_string()
            .contains("起始日期格式"));
        assert!(ok("20260601", "20261301")
            .unwrap_err()
            .to_string()
            .contains("终止日期格式"));
        assert!(ok("20220831", "20261128")
            .unwrap_err()
            .to_string()
            .contains("2022-09-01"));
        assert!(ok("20260601", "20261129")
            .unwrap_err()
            .to_string()
            .contains("晚于今天"));
        assert!(ok("20261101", "20261001")
            .unwrap_err()
            .to_string()
            .contains("晚于结束"));
        let q = q_lab_files(Kind::Exam, "20260601", "20261128", "20261128").unwrap();
        assert_eq!(q[0], ("type", "Ris".to_string()));
        assert_eq!(q[1].0, "startDate");
        assert!(q_lab_files(Kind::Health, "20260601", "20261128", "20261128").is_err());
        assert_eq!(q_health_files("2026").unwrap()[0].1, "2026");
        assert!(q_health_files("26").is_err());
    }

    #[test]
    fn download_queries() {
        let q = q_download(Kind::Health, Some("2026"), "k1", "123abc").unwrap();
        assert_eq!(q[0], ("year", "2026".to_string()));
        assert_eq!(q[2], ("_rand", "123abc".to_string()));
        let q = q_download(Kind::Lab, None, "k1", "r").unwrap();
        assert_eq!(q[0], ("type", "Lis".to_string()));
        assert!(q_download(Kind::Health, None, "k1", "r").is_err());
        assert!(q_download(Kind::Lab, None, "", "r").is_err());
        assert_eq!(download_rand(1700000000000, 35), "1700000000000z");
    }

    #[test]
    fn report_numbering_matches_page() {
        // 体检：key 里带 8 位日期
        let v = json!({"rows":[
            {"key":"a/2026/体检_20260301_1.pdf"},
            {"key":"a/2026/体检_20260301_2.pdf"},
            {"key":"a/2026/体检_20250915_1.pdf"}
        ]});
        let r = parse_reports(&v, Kind::Health);
        assert_eq!(r.len(), 3);
        // key 新的在前：…_2 先于 …_1
        assert_eq!(r[0].title, "2026年03月01日 体检报告（第1份）");
        assert_eq!(r[1].title, "2026年03月01日 体检报告（第2份）");
        assert_eq!(r[2].title, "2025年09月15日 体检报告");
        assert_eq!(r[0].count, 2);
        // 检验：第三段是日期
        let v = json!({"rows":[{"key":"123_456_20261101_x"},{"key":"bad_key"}]});
        let r = parse_reports(&v, Kind::Lab);
        // key 倒序：`bad_key` 排在 `123_…` 前面
        assert_eq!(r[0].date, None);
        assert_eq!(r[0].title, "检验报告");
        assert_eq!(r[1].date.as_deref(), Some("20261101"));
        assert_eq!(r[1].title, "2026年11月01日 检验报告");
        assert_eq!(health_date("x_20261301_y"), None);
        assert_eq!(health_date("x_12345678901_y"), None);
    }

    #[test]
    fn years_and_lists() {
        let notes = fx("report-notes.json");
        let years = parse_years(&notes["health/listAllDirs.do"]);
        assert_eq!(years, vec!["2026", "2025", "2018"]);
        assert!(check_list(r#"{"success":true,"rows":[]}"#).is_ok());
        assert!(check_list(r#"{"success":false,"msg":"请验证"}"#)
            .unwrap_err()
            .to_string()
            .contains("请验证"));
        assert!(is_pdf(b"%PDF-1.7 ..."));
        assert!(!is_pdf(b"<html>"));
    }
}
