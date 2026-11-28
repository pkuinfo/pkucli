//! 小北智学登录流程
//!
//! 1. IAAA 登录（app `portal2017`）→ 门户 `ssoLogin.do`
//! 2. `GET portal2017/util/appSysRedir.do?appId=aiassistant` → `Location: …/validate?token=T`
//! 3. `GET https://zx.pku.edu.cn/api/validate?token=T` → 会话 cookie
//!
//! 之后的 POST 要带 `X-CSRF-Token` = 最近一次响应头里的 `x-csrf-token`，它随会话保存在
//! `session.json` 的 `extra.csrf` 里。

use crate::client::{self, BASE};
use anyhow::{anyhow, bail, Context, Result};
use colored::Colorize;
use cookie_store::CookieStore;
use pkuinfo_common::{
    portal::{self, LoginMethod},
    session::{Session, Store},
};
use reqwest_cookie_store::CookieStoreMutex;
use std::sync::Arc;

pub const APP_NAME: &str = "zhixue";
const PORTAL_APP_ID: &str = "aiassistant";

/// 从响应头取 CSRF token
pub fn csrf_from(resp: &reqwest::Response) -> Option<String> {
    resp.headers()
        .get("x-csrf-token")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .filter(|s| !s.is_empty())
}

pub fn session_csrf(session: &Session) -> Option<String> {
    session
        .extra
        .get("csrf")
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

pub fn set_session_csrf(session: &mut Session, csrf: &str) {
    session.extra = serde_json::json!({ "csrf": csrf });
}

/// 登录并保存会话
pub async fn login(method: &LoginMethod) -> Result<(Session, Arc<CookieStoreMutex>)> {
    let store = Store::new(APP_NAME)?;
    let (token, login) =
        portal::login_and_handoff(store.config_dir(), method, PORTAL_APP_ID).await?;

    println!("{} 完成小北智学登录...", "[+]".green());
    let cookies = Arc::new(CookieStoreMutex::new(CookieStore::default()));
    let client = client::build(cookies.clone())?;
    let resp = client
        .get(format!("{BASE}/api/validate"))
        .query(&[("token", token.as_str())])
        .timeout(std::time::Duration::from_secs(30))
        .send()
        .await
        .context("小北智学登录请求失败")?;
    let status = resp.status();
    let csrf = csrf_from(&resp);
    let _ = resp.bytes().await;
    if !status.is_success() {
        bail!("小北智学拒绝了门户 token（HTTP {status}），请重新登录");
    }

    let mut session = Session::new(String::new());
    if !login.username.is_empty() {
        session.uid = Some(login.username.clone());
    }
    if let Some(c) = csrf {
        set_session_csrf(&mut session, &c);
    }
    store.save_session(&session)?;
    store.save_cookie_store(&cookies)?;

    println!("{} 小北智学登录成功！", "[done]".green().bold());
    Ok((session, cookies))
}

/// 读取已保存的会话
pub fn load() -> Result<(Store, Session, Arc<CookieStoreMutex>)> {
    let store = Store::new(APP_NAME)?;
    let session = store
        .load_session()?
        .ok_or_else(|| anyhow!("未登录。请先运行 `zhixue login -p`"))?;
    let cookies = store.load_cookie_store()?;
    Ok((store, session, cookies))
}

/// 会话失效时用 keyring / 环境变量里的凭据重新登录一次
pub async fn relogin() -> Result<(Session, Arc<CookieStoreMutex>)> {
    if !portal::silent_credentials_available() {
        bail!("小北智学会话已失效，请重新运行 `zhixue login -p`");
    }
    println!("{} 会话已失效，自动重新登录...", "[auth]".cyan());
    login(&LoginMethod::Silent).await
}

pub fn status() -> Result<()> {
    let store = Store::new(APP_NAME)?;
    match store.load_session()? {
        Some(s) => {
            println!(
                "{} 已登录（会话有效期由服务端决定，失效时自动重新登录）",
                "●".green()
            );
            println!(
                "  创建时间 = {}",
                s.created_at.format("%Y-%m-%d %H:%M:%S UTC")
            );
            if let Some(uid) = &s.uid {
                println!("  学号     = {uid}");
            }
            println!("  配置目录 = {}", store.config_dir().display());
        }
        None => println!("{} 未登录。运行 `zhixue login -p` 开始。", "○".red()),
    }
    Ok(())
}

pub fn logout() -> Result<()> {
    let store = Store::new(APP_NAME)?;
    store.clear()?;
    println!("{} 已清除本地会话", "✓".green());
    Ok(())
}
