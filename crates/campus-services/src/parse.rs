//! 报修与人员查询的解析和表单规则（纯函数，单元测试见文件末尾）
//!
//! 协议见 `docs/portal-services-api.md` §5、§6。两个服务的应答都是 `{ success, results, rows, msg }`。

use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use serde_json::{json, Value};

pub fn parse_json(body: &str) -> Result<Value> {
    serde_json::from_str(body).context("响应不是 JSON")
}

/// 会话失效：HTTP 401、任何重定向，或返回了登录页 HTML 而不是 JSON
pub fn session_lost(status: u16, body: &str) -> bool {
    if status == 401 || (300..400).contains(&status) {
        return true;
    }
    let head = body.trim_start();
    head.starts_with('<')
        && ["iaaa.pku.edu.cn", "oauth.jsp", "登录"]
            .iter()
            .any(|k| head.contains(k))
}

/// 提交报修单：唯一的写操作（列表和人员查询虽然是 POST，但只读）
pub const REPAIR_SUBMIT: &str = "/bxsp2020/ctrl/sheet/submitPersonalApply.do";

/// 掉线后不能自动重发的接口
pub fn is_write(path: &str) -> bool {
    path == REPAIR_SUBMIT
}

/// 提交报修单时的掉线：页面只看 `data.success === true`，所以重定向只有指向登录页时才算掉线，
/// 别的应答照原样当作提交结果
pub fn submit_lost(status: u16, body: &str, location: Option<&str>) -> bool {
    if status == 401 {
        return true;
    }
    if (300..400).contains(&status) {
        let l = location.unwrap_or_default().to_lowercase();
        return ["login", "oauth.jsp", "iaaa.pku.edu.cn"]
            .iter()
            .any(|k| l.contains(k));
    }
    session_lost(status, body)
}

/// `success == true` 返回整个 JSON，否则返回 `msg` / `message`
pub fn check_success(body: &str, what: &str) -> Result<Value> {
    let v = parse_json(body)?;
    if v.get("success").and_then(Value::as_bool) == Some(true) {
        return Ok(v);
    }
    let msg = ["msg", "message", "errMsg"]
        .iter()
        .find_map(|k| v.get(*k).and_then(Value::as_str))
        .filter(|s| !s.is_empty())
        .unwrap_or("请求失败");
    Err(anyhow!("{what}：{msg}"))
}

fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

// ─── 我要报修 ─────────────────────────────────────────────

pub const CONTENT_MAX: usize = 200;

/// `^\+?[0-9][0-9 -]{4,18}$`
pub fn valid_phone(p: &str) -> bool {
    let rest = p.strip_prefix('+').unwrap_or(p);
    let mut chars = rest.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_digit());
    let tail: Vec<char> = chars.collect();
    first_ok
        && (4..=18).contains(&tail.len())
        && tail
            .iter()
            .all(|c| c.is_ascii_digit() || *c == ' ' || *c == '-')
}

/// 用户填写的报修内容（页面上要填的四项）
#[derive(Debug, Clone, PartialEq)]
pub struct RepairForm {
    pub cellphone: String,
    pub contactphone: String,
    pub address: String,
    pub content: String,
}

/// 服务端会拒绝的表单：页面要求手机号、详细地址、问题描述，描述最多 200 字
pub fn validate_form(f: &RepairForm) -> Result<()> {
    if !valid_phone(&f.cellphone) {
        bail!("需要有效的手机号（--phone）");
    }
    if !f.contactphone.is_empty() && !valid_phone(&f.contactphone) {
        bail!("备用联系电话格式不对（--other-phone）");
    }
    if f.address.trim().is_empty() {
        bail!("需要详细地址（--address），如 理科1号楼 304 室");
    }
    let n = f.content.chars().count();
    if n == 0 {
        bail!("需要问题描述（--content）");
    }
    if n > CONTENT_MAX {
        bail!("问题描述最多 {CONTENT_MAX} 个字（现在 {n} 个）");
    }
    Ok(())
}

/// `submitPersonalApply.do` 的 multipart 字段，顺序与页面（applySheetCtrl.js 无图分支）一致。
/// 没有图片时页面把 `undefined` 当文本发出，这里照做。身份来自会话，不接受用户输入。
pub fn multipart_fields(
    f: &RepairForm,
    person_id: &str,
    name: &str,
) -> Vec<(&'static str, String)> {
    vec![
        ("applyResource", "微信".to_string()),
        ("applyPersonId", person_id.to_string()),
        ("applyName", name.to_string()),
        ("applyCellphone", f.cellphone.clone()),
        ("applyContactphone", f.contactphone.clone()),
        ("applyAddress", f.address.clone()),
        ("applyContent", f.content.clone()),
        ("applyPicture", "undefined".to_string()),
    ]
}

/// 历史查询的查询参数：`personId` 永远是当前会话的学号
pub fn list_query(person_id: &str, status: &str) -> Vec<(&'static str, String)> {
    vec![
        ("personId", person_id.to_string()),
        (
            "status",
            if status.is_empty() { "all" } else { status }.to_string(),
        ),
    ]
}

/// 状态过滤只允许字母数字和 `_-`
pub fn check_status(s: &str) -> Result<()> {
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && s.len() <= 20
    {
        Ok(())
    } else {
        bail!("状态参数只能是字母、数字、_ 或 -")
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Sheet {
    pub summary: String,
    pub raw: Value,
}

/// 报修单字段名随服务端，按常见名字拼出一行摘要，认不出时退回紧凑 JSON
pub fn sheet_summary(raw: &Value) -> String {
    const KEYS: &[&str] = &[
        "sheetId",
        "applyTime",
        "applyDate",
        "statusName",
        "sheetStatusName",
        "status",
        "applyAddress",
        "applyContent",
        "dealResult",
    ];
    let parts: Vec<String> = KEYS
        .iter()
        .map(|k| text(raw.get(*k)))
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        raw.to_string()
    } else {
        parts.join("  ")
    }
}

/// `retrPrivateSheets.do` → (总数, 报修单)
pub fn parse_sheets(v: &Value) -> (u64, Vec<Sheet>) {
    let rows: Vec<Sheet> = v
        .get("rows")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|r| Sheet {
                    summary: sheet_summary(r),
                    raw: r.clone(),
                })
                .collect()
        })
        .unwrap_or_default();
    let total = v
        .get("results")
        .and_then(Value::as_u64)
        .unwrap_or(rows.len() as u64);
    (total, rows)
}

// ─── 人员查询 ─────────────────────────────────────────────

pub const PERSON_TYPES: &[&str] = &[
    "在职",
    "离退",
    "博士后",
    "劳动合同制",
    "本专科学生",
    "硕士生",
    "博士生",
];

pub fn check_category(c: &str) -> Result<()> {
    if PERSON_TYPES.contains(&c) {
        Ok(())
    } else {
        bail!("类别只能是：{}", PERSON_TYPES.join("、"))
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Dept {
    pub id: String,
    pub abbr: String,
    pub name: String,
}

/// `retrDeptList.do`：354 个单位
pub fn parse_depts(v: &Value) -> Vec<Dept> {
    v.get("rows")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|d| Dept {
                    id: text(d.get("id")),
                    abbr: text(d.get("jc")),
                    name: text(d.get("name")),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 用户说的单位：先全名，再简称，最后名字里包含该文字的第一个
pub fn pick_dept<'a>(depts: &'a [Dept], q: &str) -> Option<&'a Dept> {
    depts
        .iter()
        .find(|d| d.name == q)
        .or_else(|| depts.iter().find(|d| !q.is_empty() && d.abbr == q))
        .or_else(|| depts.iter().find(|d| d.name.contains(q)))
}

/// 单位名里包含该文字的全部单位（`people units`）
pub fn filter_depts<'a>(depts: &'a [Dept], q: &str) -> Vec<&'a Dept> {
    depts
        .iter()
        .filter(|d| q.is_empty() || d.name.contains(q) || d.abbr == q)
        .collect()
}

/// `query.do` 的请求体。需要姓名或单位之一
pub fn query_body(name: &str, dept: Option<&Dept>, category: &str) -> Result<Value> {
    if name.is_empty() && dept.is_none() {
        bail!("要给出姓名或单位");
    }
    Ok(json!({
        "nameAbbr": "",
        "deptId": dept.map_or("", |d| d.id.as_str()),
        "deptName": dept.map_or("", |d| d.name.as_str()),
        "name": name,
        "personType": category,
    }))
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Person {
    pub name: String,
    pub unit: String,
    pub category: String,
}

/// `query.do` → (总数, 人员)。学生账号只有姓名、单位、类别
pub fn parse_people(v: &Value) -> (u64, Vec<Person>) {
    let rows: Vec<Person> = v
        .get("rows")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|p| Person {
                    name: text(p.get("personName")),
                    unit: text(p.get("deptName")),
                    category: text(p.get("personType")),
                })
                .collect()
        })
        .unwrap_or_default();
    let total = v
        .get("results")
        .and_then(Value::as_u64)
        .unwrap_or(rows.len() as u64);
    (total, rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fx(name: &str) -> Value {
        let path = format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn session_loss() {
        assert!(session_lost(401, ""));
        assert!(session_lost(302, ""));
        assert!(session_lost(
            200,
            "<html><a href=\"https://iaaa.pku.edu.cn/iaaa/oauth.jsp\">"
        ));
        assert!(!session_lost(200, r#"{"success":true}"#));
        assert!(!session_lost(200, ""));
    }

    #[test]
    fn only_submit_is_a_write() {
        assert!(is_write(REPAIR_SUBMIT));
        assert!(!is_write("/bxsp2020/ctrl/sheet/retrPrivateSheets.do"));
        assert!(!is_write("/publicQuery/ctrl/common/personQuery/query.do"));
    }

    #[test]
    fn submit_lost_only_for_login_redirects() {
        assert!(submit_lost(401, "", None));
        assert!(submit_lost(
            302,
            "",
            Some("https://iaaa.pku.edu.cn/iaaa/oauth.jsp?appID=portal2017")
        ));
        assert!(submit_lost(302, "", Some("/bxsp2020/login.jsp")));
        assert!(!submit_lost(302, "", Some("/bxsp2020/apply/error")));
        assert!(!submit_lost(302, "", None));
        assert!(submit_lost(
            200,
            "<html><a href=\"https://iaaa.pku.edu.cn\">登录</a></html>",
            None
        ));
        assert!(!submit_lost(
            200,
            r#"{"success":false,"msg":"验证码已过期"}"#,
            None
        ));
    }

    #[test]
    fn success_check() {
        assert!(check_success(r#"{"success":true,"rows":[]}"#, "报修").is_ok());
        let e = check_success(r#"{"success":false,"msg":"手机号不对"}"#, "报修").unwrap_err();
        assert_eq!(e.to_string(), "报修：手机号不对");
        let e = check_success(r#"{"success":false}"#, "报修").unwrap_err();
        assert!(e.to_string().contains("请求失败"));
    }

    #[test]
    fn phone_rule_matches_page_pattern() {
        for ok in ["13800000000", "+8613800000000", "010-62751234", "62751234"] {
            assert!(valid_phone(ok), "{ok}");
        }
        for bad in [
            "",
            "1234",
            "+",
            "abc12345",
            "138 0000 0000 0000 0000 000",
            "++86123456",
        ] {
            assert!(!valid_phone(bad), "{bad}");
        }
    }

    fn form() -> RepairForm {
        RepairForm {
            cellphone: "13800000000".into(),
            contactphone: String::new(),
            address: "理科1号楼 304 室".into(),
            content: "灯管坏了".into(),
        }
    }

    #[test]
    fn form_rules() {
        assert!(validate_form(&form()).is_ok());
        let bad = |edit: fn(&mut RepairForm)| {
            let mut f = form();
            edit(&mut f);
            validate_form(&f).unwrap_err().to_string()
        };
        assert!(bad(|f| f.cellphone = "12".into()).contains("手机号"));
        assert!(bad(|f| f.contactphone = "xx".into()).contains("备用"));
        assert!(bad(|f| f.address = "  ".into()).contains("地址"));
        assert!(bad(|f| f.content.clear()).contains("问题描述"));
        assert!(bad(|f| f.content = "漏".repeat(201)).contains("200"));
        let mut ok = form();
        ok.content = "漏".repeat(200);
        assert!(validate_form(&ok).is_ok());
    }

    #[test]
    fn multipart_order_and_identity() {
        let fields = multipart_fields(&form(), "2600000001", "张三");
        let names: Vec<&str> = fields.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            names,
            [
                "applyResource",
                "applyPersonId",
                "applyName",
                "applyCellphone",
                "applyContactphone",
                "applyAddress",
                "applyContent",
                "applyPicture"
            ]
        );
        assert_eq!(fields[0].1, "微信");
        assert_eq!(fields[1].1, "2600000001");
        assert_eq!(fields[7].1, "undefined");
    }

    #[test]
    fn list_query_always_uses_session_id() {
        let q = list_query("2600000001", "");
        assert_eq!(q[0], ("personId", "2600000001".to_string()));
        assert_eq!(q[1], ("status", "all".to_string()));
        assert!(check_status("all").is_ok());
        assert!(check_status("a&personId=1").is_err());
    }

    #[test]
    fn sheets() {
        let (total, rows) = parse_sheets(&fx("sheets-empty.json"));
        assert_eq!((total, rows.len()), (0, 0));
        let v = json!({"results":1,"rows":[{"sheetId":"S1","applyContent":"灯管坏了","statusName":"处理中"}]});
        let (total, rows) = parse_sheets(&v);
        assert_eq!(total, 1);
        assert_eq!(rows[0].summary, "S1  处理中  灯管坏了");
        assert_eq!(sheet_summary(&json!({"x":1})), r#"{"x":1}"#);
    }

    #[test]
    fn dept_resolution() {
        let depts = parse_depts(&fx("depts.json"));
        assert_eq!(depts.len(), 2);
        assert_eq!(pick_dept(&depts, "物理学院").unwrap().id, "00004");
        assert_eq!(pick_dept(&depts, "物理").unwrap().id, "00004");
        assert!(pick_dept(&depts, "不存在").is_none());
        let abbr = vec![Dept {
            id: "9".into(),
            abbr: "信科".into(),
            name: "信息科学技术学院".into(),
        }];
        assert_eq!(pick_dept(&abbr, "信科").unwrap().id, "9");
        assert_eq!(filter_depts(&depts, "物理").len(), 1);
        assert_eq!(filter_depts(&depts, "学院").len(), 2);
        assert_eq!(filter_depts(&depts, "").len(), 2);
    }

    #[test]
    fn query_body_needs_name_or_unit() {
        let depts = parse_depts(&fx("depts.json"));
        assert!(query_body("", None, "").is_err());
        let b = query_body("", Some(&depts[1]), "本专科学生").unwrap();
        assert_eq!(b["deptId"], "00004");
        assert_eq!(b["deptName"], "物理学院");
        assert_eq!(b["personType"], "本专科学生");
        assert_eq!(b["name"], "");
        let b = query_body("张", None, "").unwrap();
        assert_eq!(b["deptId"], "");
        assert!(check_category("硕士生").is_ok());
        assert!(check_category("教授").is_err());
    }

    #[test]
    fn people_rows() {
        let (total, rows) = parse_people(&fx("query.json"));
        assert_eq!(total, 319);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].unit, "物理学院");
        assert_eq!(rows[0].category, "在职");
    }
}
