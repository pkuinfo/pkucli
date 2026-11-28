//! simso JSON 解析与表单规则（纯函数，单元测试见文件末尾）
//!
//! 协议见 `docs/portal-services-api.md` §2。所有接口返回 `{ code, success, msg, row }`。

use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use serde_json::{json, Value};

pub fn parse_json(body: &str) -> Result<Value> {
    serde_json::from_str(body).context("响应不是 JSON")
}

/// `/ssapi/simsoLogin` 的应答 → (sid, 学号)
pub fn parse_login(body: &str) -> Result<(String, String)> {
    let v = parse_json(body)?;
    if v.get("success").and_then(Value::as_bool) != Some(true) {
        let msg = v.get("msg").and_then(Value::as_str).unwrap_or("登录失败");
        bail!("学生信息服务拒绝了门户 token：{msg}");
    }
    let sid = v.get("sid").and_then(Value::as_str).unwrap_or_default();
    let xh = v.get("xh").and_then(Value::as_str).unwrap_or_default();
    if sid.is_empty() || xh.is_empty() {
        bail!("学生信息服务登录应答里没有 sid / xh");
    }
    Ok((sid.to_string(), xh.to_string()))
}

/// `success:false` 且 errorCode 为 2（登录失败）/ 3（会话失效）/ 5（会话被占用），或 HTTP 401 → 需要重新登录
pub fn session_lost(status: u16, body: &str) -> bool {
    if status == 401 {
        return true;
    }
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return false;
    };
    v.get("success").and_then(Value::as_bool) == Some(false)
        && matches!(v.get("errorCode").and_then(Value::as_i64), Some(2 | 3 | 5))
}

/// 会改动东西（或会发短信）的接口，包括站点用 GET 发的几个：掉线后从不自动重发
const WRITES: [&str; 4] = [
    "/stuaffair/epiVisitorAppt/saveSqxx",
    "/stuaffair/epiVisitorAppt/sendEcyzCode",
    "/stuaffair/epiVisitorAppt/submitSqxx",
    "/stuaffair/epiVisitorAppt/cancelSubmit",
];

/// `path` 不含 `/ssapi`、不含查询串
pub fn is_write(method: &reqwest::Method, path: &str) -> bool {
    pkuinfo_common::replay::is_write_method(method) || WRITES.contains(&path)
}

/// 业务应答：`success` 为真则返回整个 JSON，否则返回 `msg`
pub fn envelope(body: &str) -> Result<Value> {
    let v = parse_json(body)?;
    match v.get("success").and_then(Value::as_bool) {
        Some(true) => Ok(v),
        _ => {
            let msg = v
                .get("msg")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("请求失败");
            Err(anyhow!("学生信息服务：{msg}"))
        }
    }
}

fn s(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(x)) => x.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn opt(v: &Value, key: &str) -> Option<String> {
    Some(s(v, key)).filter(|x| !x.is_empty())
}

/// `20261128` → `2026-11-28`（其他原样返回）
pub fn dash(d: &str) -> String {
    if d.len() == 8 && d.bytes().all(|b| b.is_ascii_digit()) {
        format!("{}-{}-{}", &d[0..4], &d[4..6], &d[6..8])
    } else {
        d.to_string()
    }
}

/// `2026-11-28` → `20261128`
pub fn ymd(d: &str) -> String {
    d.chars().filter(char::is_ascii_digit).collect()
}

/// `HH:mm` → 分钟数
pub fn minutes_of(t: &str) -> Option<u32> {
    let (h, m) = t.split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

fn hhmm(m: u32) -> String {
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// 去掉 HTML 标签（提示文本里有 `<b style=…>`）
pub fn strip_html(text: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ")
}

// ─── 访客预约表单（getSqzt） ──────────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct VisitorForm {
    pub open: bool,
    pub closed_message: Option<String>,
    /// 可预约日期（`YYYY-MM-DD`）
    pub dates: Vec<String>,
    pub gates: Vec<String>,
    /// 入校时间选项（30 分钟一档）
    pub times: Vec<String>,
    pub time_from: String,
    pub time_to: String,
    pub per_day: Option<u32>,
    pub per_month: Option<u32>,
    pub days_ahead: Option<u32>,
    pub release_time: Option<String>,
    pub second_factor: bool,
    pub tips: Vec<String>,
}

/// `getSqzt?flag=` 的应答
pub fn parse_form(v: &Value) -> Result<VisitorForm> {
    let row = v.get("row").ok_or_else(|| anyhow!("应答里没有 row"))?;
    if row.get("hasPerm").and_then(Value::as_bool) != Some(true) {
        bail!("你没有燕园访客预约的权限（学生身份和在读状态由学校门户判断）");
    }
    let g = row.get("glsz").cloned().unwrap_or(Value::Null);
    let open = s(&g, "sfyxyy") == "y";
    let from = opt(&g, "ksqrxkssj").unwrap_or_else(|| "08:00".into());
    let to = opt(&g, "ksqrxjssj").unwrap_or_else(|| "20:00".into());
    let (a, b) = (
        minutes_of(&from).unwrap_or(480),
        minutes_of(&to).unwrap_or(1200),
    );
    let times = (a..=b).step_by(30).map(hhmm).collect();
    let list = |key: &str, field: &str| -> Vec<String> {
        row.get(key)
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|x| s(x, field)).collect())
            .unwrap_or_default()
    };
    let num = |k: &str| s(&g, k).parse::<u32>().ok();
    let tips = ["dayTips", "monthTips", "yysjTips"]
        .iter()
        .map(|k| strip_html(&s(row, k)))
        .filter(|t| !t.trim().is_empty())
        .collect();
    Ok(VisitorForm {
        open,
        closed_message: (!open)
            .then(|| opt(&g, "bkyyts").unwrap_or_else(|| "暂不允许预约访客".into())),
        dates: list("ksqrq", "value").iter().map(|d| dash(d)).collect(),
        gates: list("ksqxm", "value"),
        times,
        time_from: from,
        time_to: to,
        per_day: num("xsyyrsDay"),
        per_month: num("xsyyrsMonth"),
        days_ahead: num("tqyyts"),
        release_time: opt(&g, "kfyysj"),
        second_factor: s(&g, "sfecyz") == "y",
        tips,
    })
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Recent {
    pub name: String,
    pub id_number: String,
    pub phone: String,
}

/// `getJqyyrList`：最近的访客
pub fn parse_recent(v: &Value) -> Vec<Recent> {
    v.get("row")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|p| Recent {
                    name: s(p, "byyrxm"),
                    id_number: s(p, "byyrzjh"),
                    phone: s(p, "byyrlxdh"),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `/commbiz/lxfs/getLxfs`：我保存的联系方式（注意这里是 `rows` 不是 `row`）
pub fn parse_contacts(v: &Value) -> Vec<String> {
    v.get("rows")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|c| s(c, "sjh"))
                .filter(|p| !p.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// 证件号只露出前 3 位和后 3 位
pub fn mask_id(id: &str) -> String {
    let chars: Vec<char> = id.chars().collect();
    if chars.len() > 6 {
        format!(
            "{}***{}",
            chars[..3].iter().collect::<String>(),
            chars[chars.len() - 3..].iter().collect::<String>()
        )
    } else {
        "***".into()
    }
}

/// 在最近访客里按姓名 + 手机找证件号
pub fn find_known_id(recent: &[Recent], name: &str, phone: &str) -> Option<String> {
    recent
        .iter()
        .find(|p| p.name == name && p.phone == phone && !p.id_number.is_empty())
        .map(|p| p.id_number.clone())
}

// ─── 访客申请（Sqxx） ─────────────────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Visitor {
    pub sqxxid: String,
    pub date: String,
    pub time: String,
    pub gate: String,
    pub reason: String,
    pub visitor: String,
    pub phone: String,
    pub state: String,
    pub reject_reason: Option<String>,
    pub cancellable: bool,
    /// 没被驳回、且入校日期不早于今天
    pub live: bool,
}

/// 页面上的审核状态：未提交 / 未审核 / 审核通过 / 审核未通过
pub fn state_of(tjbz: &str, shbz: &str) -> String {
    if tjbz != "y" {
        "未提交".into()
    } else if shbz.is_empty() {
        "未审核".into()
    } else {
        shbz.into()
    }
}

/// 页面只对「已提交且未审核」的申请给「取消提交」
pub fn cancellable(tjbz: &str, shbz: &str) -> bool {
    tjbz == "y" && (shbz.is_empty() || shbz == "未审核")
}

/// 一条申请（`getSqxx` 的 row，或 `getSqxxHis` 的列表项）。`today` 为 `YYYYMMDD`
pub fn parse_visitor(a: &Value, today: &str) -> Visitor {
    let (tjbz, shbz) = (s(a, "tjbz"), s(a, "shbz"));
    let yyrq = s(a, "yyrq");
    Visitor {
        sqxxid: s(a, "sqxxid"),
        date: dash(&yyrq),
        time: s(a, "yysj"),
        gate: s(a, "yyxm"),
        reason: s(a, "yysy"),
        visitor: s(a, "byyrxm"),
        phone: s(a, "byyrlxdh"),
        state: state_of(&tjbz, &shbz),
        reject_reason: (shbz == "审核未通过").then(|| s(a, "shyj")),
        cancellable: cancellable(&tjbz, &shbz),
        live: shbz != "审核未通过" && yyrq.as_str() >= today,
    }
}

/// `getSqxxHis`：`row = { list, total }`
pub fn parse_visitors(v: &Value, today: &str) -> (u64, Vec<Visitor>) {
    let row = v.get("row").cloned().unwrap_or(Value::Null);
    let list: Vec<Visitor> = row
        .get("list")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(|x| parse_visitor(x, today)).collect())
        .unwrap_or_default();
    let total = row
        .get("total")
        .and_then(Value::as_u64)
        .unwrap_or(list.len() as u64);
    (total, list)
}

/// 用户填的访客申请
#[derive(Debug, Clone, PartialEq)]
pub struct VisitorDraft {
    /// `YYYY-MM-DD`
    pub date: String,
    pub time: String,
    pub gate: String,
    pub reason: String,
    pub name: String,
    pub phone: String,
    pub id_number: String,
    pub my_phone: String,
}

fn alnum(s: &str) -> bool {
    s.chars().all(|c| c.is_ascii_alphanumeric())
}

/// 提交前的本地校验：与页面的规则（sqxxRules）和 getSqzt 给出的可选项一致
pub fn validate_draft(form: &VisitorForm, d: &VisitorDraft) -> Result<()> {
    if !form.open {
        bail!(
            "现在不能预约访客：{}",
            form.closed_message.as_deref().unwrap_or("没有权限")
        );
    }
    if !form.dates.contains(&d.date) {
        bail!(
            "日期 {} 不可约，可约的日期：{}",
            d.date,
            form.dates.join("、")
        );
    }
    if !form.gates.contains(&d.gate) {
        bail!("校门“{}”不可选，可选：{}", d.gate, form.gates.join("、"));
    }
    if !form.times.contains(&d.time) {
        bail!(
            "入校时间需在 {}–{} 之间，按 30 分钟一档（如 {}）",
            form.time_from,
            form.time_to,
            form.times.get(1).unwrap_or(&form.time_from)
        );
    }
    let reason_len = d.reason.chars().count();
    if reason_len == 0 || reason_len > 100 {
        bail!("事由需要 1–100 个字");
    }
    if d.name.trim().is_empty() || d.name.chars().count() > 30 {
        bail!("访客姓名需要 1–30 个字");
    }
    if !(6..=18).contains(&d.id_number.len()) || !alnum(&d.id_number) {
        bail!("访客证件号需要 6–18 位字母或数字");
    }
    if d.phone.len() != 11 || !d.phone.bytes().all(|b| b.is_ascii_digit()) {
        bail!("访客手机号需要 11 位数字");
    }
    if d.my_phone.is_empty() {
        bail!("没有可用的本人联系方式：请先在学生信息服务的访客预约页面添加手机号");
    }
    Ok(())
}

/// `saveSqxx` 的请求体
pub fn sqxx_body(d: &VisitorDraft) -> Value {
    json!({
        "lxdh": d.my_phone,
        "yyrq": ymd(&d.date),
        "yysj": d.time,
        "yyxm": d.gate,
        "yysy": d.reason,
        "byyrxm": d.name,
        "byyrzjh": d.id_number,
        "byyrlxdh": d.phone,
    })
}

/// `saveSqxx` 应答里的新申请编号（`row`）
pub fn parse_saved_id(v: &Value) -> Result<String> {
    let id = match v.get("row") {
        Some(Value::String(x)) => x.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    if id.is_empty() {
        bail!("保存失败：没有拿到申请编号");
    }
    Ok(id)
}

// ─── 二次验证（sendEcyzCode） ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Factor {
    /// 不需要
    None,
    /// IAAA 手机令牌
    Otp,
    /// 短信（门户绑定的手机，2 分钟内有效）
    Sms,
    /// 信息门户公众号（2 分钟内有效）
    Wechat,
}

impl Factor {
    pub fn label(self) -> &'static str {
        match self {
            Factor::None => "无需验证",
            Factor::Otp => "手机令牌 6 位动态码",
            Factor::Sms => "短信验证码（已发到门户绑定的手机，2 分钟内有效）",
            Factor::Wechat => "信息门户公众号验证码（2 分钟内有效）",
        }
    }
}

/// `sendEcyzCode` 的应答 `row = { type, flag, errmsg }`
pub fn parse_factor(v: &Value) -> Result<Factor> {
    let row = v.get("row").cloned().unwrap_or(Value::Null);
    let kind = s(&row, "type");
    if kind == "byz" {
        return Ok(Factor::None);
    }
    if row.get("flag").and_then(Value::as_bool) != Some(true) {
        let why = s(&row, "errmsg");
        bail!(
            "验证码发送失败{}",
            if why.is_empty() {
                String::new()
            } else {
                format!("：{why}")
            }
        );
    }
    match kind.as_str() {
        "opt" => Ok(Factor::Otp),
        "sms" => Ok(Factor::Sms),
        "wx" => Ok(Factor::Wechat),
        other => bail!("未知的二次验证方式：{other}"),
    }
}

// ─── 出入校 / 四六级 ──────────────────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct EntryStatus {
    pub open_campuses: Vec<String>,
    pub can_apply: bool,
    pub can_enter_exit: bool,
    pub can_shuttle_between: bool,
    pub apply_hours: Option<String>,
    pub tips: String,
}

pub fn parse_entry_status(v: &Value) -> EntryStatus {
    let row = v.get("row").cloned().unwrap_or(Value::Null);
    let from = opt(&row, "sqkssj");
    let to = opt(&row, "sqjssj");
    EntryStatus {
        open_campuses: s(&row, "kcryq")
            .split('、')
            .filter(|x| !x.is_empty())
            .map(str::to_string)
            .collect(),
        can_apply: s(&row, "sfyxsq") == "y",
        can_enter_exit: s(&row, "crxqx") == "y",
        can_shuttle_between: s(&row, "yqwfqx") == "y",
        apply_hours: from.zip(to).map(|(a, b)| format!("{a}–{b}")),
        tips: strip_html(&s(&row, "tips")),
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct EntryApplication {
    pub id: String,
    pub date: String,
    pub from: String,
    pub to: String,
    pub reason: String,
    pub state: String,
    pub reject_reason: Option<String>,
}

/// `epiApply/getSqxxHis`：`row` 是数组
pub fn parse_entry_history(v: &Value) -> Vec<EntryApplication> {
    v.get("row")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|x| {
                    let (tjbz, shbz) = (s(x, "tjbz"), s(x, "shbz"));
                    EntryApplication {
                        id: s(x, "sqbh"),
                        date: dash(&s(x, "crxrq")),
                        from: s(x, "crxqd"),
                        to: s(x, "crxzd"),
                        reason: s(x, "crxsy"),
                        state: state_of(&tjbz, &shbz),
                        reject_reason: (shbz == "审核未通过").then(|| s(x, "shyj")),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CetScore {
    pub date: String,
    pub exam: String,
    pub level: Option<&'static str>,
    pub total: Option<u32>,
    pub listening: Option<u32>,
    pub reading: Option<u32>,
    pub writing: Option<u32>,
    pub oral: Option<String>,
}

fn score(v: &Value, key: &str) -> Option<u32> {
    let t = s(v, key);
    if t.is_empty() || t == "--" {
        None
    } else {
        t.parse().ok()
    }
}

/// `（2）英语六级笔试` → `英语六级笔试`
fn strip_index(name: &str) -> &str {
    match name.strip_prefix('（') {
        Some(rest) => rest.split_once('）').map_or(name, |(_, r)| r),
        None => name,
    }
}

/// `getStuBasicAndScoreInfo`：新的考试在前。不返回证件号和准考证号
pub fn parse_cet(v: &Value) -> Vec<CetScore> {
    let mut rows: Vec<CetScore> = v
        .get("scoreList")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|r| {
                    let name = s(r, "bskmmc");
                    CetScore {
                        date: s(r, "ksrq"),
                        exam: strip_index(&name).to_string(),
                        level: if name.contains("六级") {
                            Some("CET-6")
                        } else if name.contains("四级") {
                            Some("CET-4")
                        } else {
                            None
                        },
                        total: score(r, "bscj"),
                        listening: score(r, "tl"),
                        reading: score(r, "yd"),
                        writing: score(r, "zw"),
                        oral: opt(r, "kycj").filter(|x| x != "--"),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    rows.sort_by(|a, b| b.date.cmp(&a.date));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fx(name: &str) -> Value {
        let path = format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn login_answer() {
        let (sid, xh) =
            parse_login(r#"{"success":true,"sid":"abc2600000001","xh":"2600000001"}"#).unwrap();
        assert_eq!((sid.as_str(), xh.as_str()), ("abc2600000001", "2600000001"));
        let err = parse_login(r#"{"success":false,"errorCode":2,"msg":"token过期"}"#).unwrap_err();
        assert!(err.to_string().contains("token过期"));
        assert!(parse_login(r#"{"success":true}"#).is_err());
    }

    #[test]
    fn session_loss_codes() {
        assert!(session_lost(401, ""));
        assert!(session_lost(200, r#"{"success":false,"errorCode":3}"#));
        assert!(session_lost(200, r#"{"success":false,"errorCode":5}"#));
        assert!(!session_lost(200, r#"{"success":false,"errorCode":6}"#));
        assert!(!session_lost(200, r#"{"success":true}"#));
        assert!(!session_lost(200, "<html>"));
        // 验证码错误 / 过期不是掉线
        assert!(!session_lost(
            200,
            r#"{"success":false,"errorCode":6,"msg":"验证码已过期"}"#
        ));
        assert!(!session_lost(
            200,
            r#"{"success":false,"msg":"验证码错误"}"#
        ));
    }

    #[test]
    fn writes_are_never_replayed() {
        use reqwest::Method;
        for p in [
            "/stuaffair/epiVisitorAppt/saveSqxx",
            "/stuaffair/epiVisitorAppt/sendEcyzCode",
            "/stuaffair/epiVisitorAppt/submitSqxx",
            "/stuaffair/epiVisitorAppt/cancelSubmit",
        ] {
            assert!(is_write(&Method::GET, p), "{p}");
        }
        assert!(is_write(&Method::POST, "/stuaffair/epiVisitorAppt/getSqxx"));
        for p in [
            "/stuaffair/epiVisitorAppt/getSqzt",
            "/stuaffair/epiVisitorAppt/getSqxx",
            "/stuaffair/epiVisitorAppt/getSqxxHis",
            "/stuaffair/epiApply/getJrsqxx",
            "/ec/cet46/stuScore/getStuBasicAndScoreInfo",
        ] {
            assert!(!is_write(&Method::GET, p), "{p}");
        }
    }

    #[test]
    fn envelope_reports_msg() {
        assert!(envelope(r#"{"success":true,"row":1}"#).is_ok());
        let e = envelope(r#"{"success":false,"msg":"名额已满"}"#).unwrap_err();
        assert!(e.to_string().contains("名额已满"));
    }

    #[test]
    fn dates_and_times() {
        assert_eq!(dash("20261128"), "2026-11-28");
        assert_eq!(dash("x"), "x");
        assert_eq!(ymd("2026-11-28"), "20261128");
        assert_eq!(minutes_of("08:30"), Some(510));
        assert_eq!(minutes_of("24:00"), None);
        assert_eq!(minutes_of("8"), None);
        assert_eq!(
            strip_html("已申请<b style='color: red'>0</b>人次"),
            "已申请0人次"
        );
    }

    #[test]
    fn form_from_sample() {
        let f = parse_form(&fx("getSqzt.json")).unwrap();
        assert!(f.open);
        assert_eq!(f.dates[0], "2026-11-28");
        assert_eq!(f.dates.len(), 4);
        assert_eq!(f.gates.len(), 8);
        assert!(f.gates.contains(&"南门".to_string()));
        assert_eq!(f.times.first().map(String::as_str), Some("08:00"));
        assert_eq!(f.times.last().map(String::as_str), Some("20:00"));
        assert_eq!(f.times.len(), 25);
        assert_eq!(
            (f.per_day, f.per_month, f.days_ahead),
            (Some(3), Some(8), Some(4))
        );
        assert!(f.second_factor);
        assert!(f
            .tips
            .iter()
            .any(|t| t.contains("名额已满") && !t.contains('<')));
    }

    #[test]
    fn form_closed_and_no_permission() {
        let closed =
            json!({"row":{"hasPerm":true,"glsz":{"sfyxyy":"n","bkyyts":"暂不允许预约访客"}}});
        let f = parse_form(&closed).unwrap();
        assert!(!f.open);
        assert_eq!(f.closed_message.as_deref(), Some("暂不允许预约访客"));
        let none = json!({"row":{"hasPerm":false}});
        assert!(parse_form(&none).is_err());
    }

    fn draft() -> VisitorDraft {
        VisitorDraft {
            date: "2026-11-29".into(),
            time: "10:30".into(),
            gate: "南门".into(),
            reason: "父母探望".into(),
            name: "张三".into(),
            phone: "13800000000".into(),
            id_number: "110101199001011234".into(),
            my_phone: "13900000000".into(),
        }
    }

    #[test]
    fn draft_validation() {
        let f = parse_form(&fx("getSqzt.json")).unwrap();
        assert!(validate_draft(&f, &draft()).is_ok());
        let bad = |edit: fn(&mut VisitorDraft)| {
            let mut d = draft();
            edit(&mut d);
            validate_draft(&f, &d).unwrap_err().to_string()
        };
        assert!(bad(|d| d.date = "2026-12-25".into()).contains("不可约"));
        assert!(bad(|d| d.gate = "北门".into()).contains("不可选"));
        assert!(bad(|d| d.time = "10:10".into()).contains("入校时间"));
        assert!(bad(|d| d.time = "21:00".into()).contains("入校时间"));
        assert!(bad(|d| d.phone = "1380000".into()).contains("11 位"));
        assert!(bad(|d| d.id_number = "12345".into()).contains("证件号"));
        assert!(bad(|d| d.id_number = "123456-78".into()).contains("证件号"));
        assert!(bad(|d| d.reason = "x".repeat(101)).contains("事由"));
        assert!(bad(|d| d.my_phone.clear()).contains("联系方式"));
    }

    #[test]
    fn save_body_matches_page() {
        let b = sqxx_body(&draft());
        assert_eq!(b["yyrq"], "20261129");
        assert_eq!(b["yysj"], "10:30");
        assert_eq!(b["yyxm"], "南门");
        assert_eq!(b["lxdh"], "13900000000");
        assert_eq!(b["byyrzjh"], "110101199001011234");
        assert_eq!(b.as_object().unwrap().len(), 8);
    }

    #[test]
    fn saved_id() {
        assert_eq!(parse_saved_id(&json!({"row":"abc123"})).unwrap(), "abc123");
        assert_eq!(parse_saved_id(&json!({"row":42})).unwrap(), "42");
        assert!(parse_saved_id(&json!({"row":null})).is_err());
    }

    #[test]
    fn visitor_states() {
        let today = "20261128";
        let draft = json!({"sqxxid":"a","yyrq":"20261129","yysj":"09:00","yyxm":"南门","byyrxm":"张三","tjbz":"n"});
        let v = parse_visitor(&draft, today);
        assert_eq!(v.state, "未提交");
        assert!(!v.cancellable && v.live);
        let waiting = json!({"sqxxid":"b","yyrq":"20261129","tjbz":"y","shbz":""});
        let v = parse_visitor(&waiting, today);
        assert_eq!(v.state, "未审核");
        assert!(v.cancellable);
        let rejected = json!({"sqxxid":"c","yyrq":"20261129","tjbz":"y","shbz":"审核未通过","shyj":"名额不足"});
        let v = parse_visitor(&rejected, today);
        assert_eq!(v.reject_reason.as_deref(), Some("名额不足"));
        assert!(!v.live && !v.cancellable);
        let old = json!({"sqxxid":"d","yyrq":"20261101","tjbz":"y","shbz":"审核通过"});
        let v = parse_visitor(&old, today);
        assert_eq!(v.state, "审核通过");
        assert!(!v.live && !v.cancellable);
    }

    #[test]
    fn visitor_list_pages() {
        let (total, list) = parse_visitors(&fx("visitors-empty.json"), "20261128");
        assert_eq!(total, 0);
        assert!(list.is_empty());
        let v = json!({"row":{"total":12,"list":[{"sqxxid":"a","yyrq":"20261130","tjbz":"y"}]}});
        let (total, list) = parse_visitors(&v, "20261128");
        assert_eq!((total, list.len()), (12, 1));
    }

    #[test]
    fn recent_and_contacts() {
        let v = json!({"row":[{"byyrxm":"张三","byyrzjh":"110101199001011234","byyrlxdh":"13800000000"}]});
        let recent = parse_recent(&v);
        assert_eq!(
            find_known_id(&recent, "张三", "13800000000").as_deref(),
            Some("110101199001011234")
        );
        assert_eq!(find_known_id(&recent, "张三", "13800000001"), None);
        assert_eq!(mask_id("110101199001011234"), "110***234");
        assert_eq!(mask_id("12345"), "***");
        let c = json!({"rows":[{"lxfsid":"1","sjh":"13900000000"},{"sjh":""}]});
        assert_eq!(parse_contacts(&c), vec!["13900000000"]);
    }

    #[test]
    fn second_factor_kinds() {
        let f = |t: &str, flag: bool| parse_factor(&json!({"row":{"type":t,"flag":flag}}));
        assert_eq!(f("byz", false).unwrap(), Factor::None);
        assert_eq!(f("opt", true).unwrap(), Factor::Otp);
        assert_eq!(f("sms", true).unwrap(), Factor::Sms);
        assert_eq!(f("wx", true).unwrap(), Factor::Wechat);
        assert!(f("sms", false).is_err());
        assert!(f("zzz", true).is_err());
        let e = parse_factor(&json!({"row":{"type":"sms","flag":false,"errmsg":"太频繁"}}));
        assert!(e.unwrap_err().to_string().contains("太频繁"));
    }

    #[test]
    fn entry_status_and_history() {
        let st = parse_entry_status(&fx("getJrsqxx.json"));
        assert_eq!(st.open_campuses, vec!["昌平新校区", "燕园"]);
        assert!(st.can_apply && st.can_enter_exit && st.can_shuttle_between);
        assert_eq!(st.apply_hours.as_deref(), Some("06:00–22:00"));
        assert!(parse_entry_history(&fx("entry-empty.json")).is_empty());
        let h = json!({"row":[{"sqbh":"1","crxrq":"20261101","crxqd":"燕园","crxzd":"昌平","crxsy":"科研","tjbz":"y","shbz":"审核通过"}]});
        let rows = parse_entry_history(&h);
        assert_eq!(rows[0].date, "2026-11-01");
        assert_eq!(rows[0].state, "审核通过");
    }

    #[test]
    fn cet_scores() {
        let rows = parse_cet(&fx("cet.json"));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].date, "2023-06");
        assert_eq!(rows[0].level, Some("CET-6"));
        assert_eq!(rows[0].exam, "英语六级笔试");
        assert_eq!(rows[0].total, Some(557));
        assert_eq!(rows[0].oral, None);
        assert_eq!(rows[1].level, Some("CET-4"));
        assert_eq!(rows[1].oral.as_deref(), Some("B+"));
        assert_eq!(rows[1].writing, Some(166));
    }
}
