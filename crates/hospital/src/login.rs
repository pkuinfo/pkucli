//! 校医院登录
//!
//! **i看牙**：IAAA（app `portal2017`）→ 门户 `appSysRedir.do?appId=dentistAppointment` →
//! `Location: http://222.29.72.252/login/iaaaback.html?token=<T>` → `POST /api/api/accounts/validate?sessionKey=T`
//! → `{ errCode: "0", user: { token, userid, username, phone, children1..3 } }`。之后每个请求带
//! `sessionKey=<token>&uid=<学号>`，没有 cookie。资料存在 `session.json`（`token` 就是 sessionKey，不会打印）。
//!
//! **报告**（体检/检验/检查）：`appSysRedir.do?appId=healthRecord` →
//! `http://222.29.72.252:8080/hospital/portalSSOLogin.do?moduleID=…&token=T` → 302 + `JSESSIONID`。
//! 报告的登录在第一次需要时自动做（用 keyring / 环境变量里的凭据，没有就交互输入），
//! 两次门户登录不放在一起，避免同一个手机令牌码在一个窗口里用两次。

use crate::client::{Http, REPORTS_ORIGIN};
use crate::parse::{self, DentalSession};
use anyhow::{anyhow, bail, Context, Result};
use colored::Colorize;
use pkuinfo_common::{
    portal::{self, LoginMethod},
    session::{Session, Store},
};
use reqwest::Method;
use reqwest_cookie_store::CookieStoreMutex;
use serde_json::json;

pub const APP_NAME: &str = "hospital";
const DENTAL_APP_ID: &str = "dentistAppointment";
const REPORTS_APP_ID: &str = "healthRecord";
const SESSION_COOKIE: &str = "JSESSIONID";

/// jar 里有没有报告系统的 `JSESSIONID`
pub fn has_reports_session(cookies: &CookieStoreMutex) -> bool {
    cookies
        .lock()
        .map(|s| {
            s.iter_any()
                .any(|c| c.name() == SESSION_COOKIE && !c.value().is_empty())
        })
        .unwrap_or(false)
}

/// 会话里的 i看牙资料
pub fn dental_from_session(s: &Session) -> Option<DentalSession> {
    let uid = s.uid.clone().filter(|u| !u.is_empty())?;
    if s.token.is_empty() {
        return None;
    }
    let get = |k: &str| {
        s.extra
            .get(k)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string()
    };
    Some(DentalSession {
        session_key: s.token.clone(),
        uid,
        name: get("name"),
        phone: get("phone"),
        children: [get("child1"), get("child2"), get("child3")],
    })
}

fn dental_to_session(d: &DentalSession) -> Session {
    let mut s = Session::new(d.session_key.clone());
    s.uid = Some(d.uid.clone());
    s.extra = json!({
        "name": d.name,
        "phone": d.phone,
        "child1": d.children[0],
        "child2": d.children[1],
        "child3": d.children[2],
    });
    s
}

fn silent_or_prompt() -> LoginMethod {
    if portal::silent_credentials_available() {
        LoginMethod::Silent
    } else {
        LoginMethod::Password { username: None }
    }
}

/// 登录 i看牙并保存资料
pub async fn login(method: &LoginMethod) -> Result<DentalSession> {
    let store = Store::new(APP_NAME)?;
    let (location, _login) =
        portal::login_and_redirect(store.config_dir(), method, DENTAL_APP_ID, &[]).await?;
    let token = portal::handoff_token(&location).ok_or_else(|| anyhow!("跳转地址里没有 token"))?;

    println!("{} 完成 i看牙登录...", "[+]".green());
    let http = Http::new(store.load_cookie_store()?)?;
    let resp = http
        .request(
            Method::POST,
            &format!("{}/api/api/accounts/validate", crate::client::DENTAL_ORIGIN),
        )?
        .query(&[("sessionKey", token.as_str())])
        .send()
        .await
        .map_err(|e| crate::client::campus_error(e, "i看牙登录"))?;
    let status = resp.status();
    let body = resp.text().await.context("读取 i看牙登录应答失败")?;
    if !status.is_success() {
        bail!("i看牙登录失败：HTTP {status}");
    }
    let dental = parse::parse_validate(&body)?;
    store.save_session(&dental_to_session(&dental))?;
    println!("{} i看牙登录成功！", "[done]".green().bold());
    Ok(dental)
}

/// 会话失效时重新登录 i看牙（只用 keyring / 环境变量里的凭据）
pub async fn relogin() -> Result<DentalSession> {
    if !portal::silent_credentials_available() {
        bail!("i看牙会话已失效，请重新运行 `hospital login -p`（需要校园网）");
    }
    println!("{} 会话已失效，自动重新登录...", "[auth]".cyan());
    login(&LoginMethod::Silent).await
}

/// 登录报告系统：`JSESSIONID` 存进 cookie jar
pub async fn login_reports(
    store: &Store,
    cookies: &std::sync::Arc<CookieStoreMutex>,
) -> Result<()> {
    let (location, _login) =
        portal::login_and_redirect(store.config_dir(), &silent_or_prompt(), REPORTS_APP_ID, &[])
            .await?;
    if !location.starts_with(&format!("{REPORTS_ORIGIN}/hospital/portalSSOLogin.do?")) {
        bail!("门户给出的报告系统入口不是预期的校医院地址，已拒绝访问");
    }
    println!("{} 完成报告系统登录...", "[+]".green());
    let http = Http::new(cookies.clone())?;
    let (status, _url, _body) = http.get_following(&location, 6).await?;
    if status.as_u16() >= 400 {
        bail!("报告系统登录失败：HTTP {status}");
    }
    if !has_reports_session(cookies) {
        bail!("报告系统登录后没有拿到 {SESSION_COOKIE}");
    }
    store.save_cookie_store(cookies)?;
    println!("{} 报告系统登录成功！", "[done]".green().bold());
    Ok(())
}

pub fn status() -> Result<()> {
    let store = Store::new(APP_NAME)?;
    let session = store.load_session()?;
    match &session {
        Some(s) => {
            println!(
                "{} i看牙已登录（会话是否仍有效在下次调用时确认）",
                "●".green()
            );
            println!(
                "  创建时间 = {}",
                s.created_at.format("%Y-%m-%d %H:%M:%S UTC")
            );
            if let Some(uid) = &s.uid {
                println!("  学号     = {uid}");
            }
        }
        None => println!(
            "{} i看牙未登录。运行 `hospital login -p` 开始（需要校园网）。",
            "○".red()
        ),
    }
    let reports = store
        .load_cookie_store()
        .map(|c| has_reports_session(&c))
        .unwrap_or(false);
    if reports {
        println!("{} 报告系统有会话 cookie", "●".green());
    } else {
        println!("{} 报告系统未登录（第一次看报告时自动登录）", "○".yellow());
    }
    println!("  配置目录 = {}", store.config_dir().display());
    Ok(())
}

pub fn logout() -> Result<()> {
    let store = Store::new(APP_NAME)?;
    store.clear()?;
    println!("{} 已清除本地会话", "✓".green());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_roundtrip() {
        let d = DentalSession {
            session_key: "KEY".into(),
            uid: "2600000001".into(),
            name: "张三".into(),
            phone: "13800000000".into(),
            children: ["小明".into(), String::new(), String::new()],
        };
        let back = dental_from_session(&dental_to_session(&d)).unwrap();
        assert_eq!(back, d);
    }

    #[test]
    fn empty_session_is_not_dental() {
        assert!(dental_from_session(&Session::new(String::new())).is_none());
        let mut s = Session::new("k".into());
        assert!(dental_from_session(&s).is_none());
        s.uid = Some("1".into());
        assert!(dental_from_session(&s).is_some());
    }
}
