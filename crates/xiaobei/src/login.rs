//! 小北登录流程
//!
//! 1. IAAA 登录（app `portal2017`）→ 门户 `ssoLogin.do`
//! 2. `GET portal2017/util/appSysRedir.do?appId=xiaobei`（不跟随重定向）→ `Location` 里的一次性 token
//! 3. `POST https://xb.pku.edu.cn/_api/public/iaaa/finish {"token": T}` → `xiaobei_auth_token`
//!    cookie（JWT，3 天），之后所有 `/_api/*` 都带这个 cookie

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

pub const APP_NAME: &str = "xiaobei";
const PORTAL_APP_ID: &str = "xiaobei";
pub const AUTH_COOKIE: &str = "xiaobei_auth_token";
/// 令牌有效期 3 天，提前 10 分钟视为过期
const TOKEN_TTL: i64 = 259_200 - 600;

/// 登录并保存会话；返回新的 cookie jar
pub async fn login(method: &LoginMethod) -> Result<Arc<CookieStoreMutex>> {
    let store = Store::new(APP_NAME)?;
    let (token, login) =
        portal::login_and_handoff(store.config_dir(), method, PORTAL_APP_ID).await?;

    println!("{} 完成小北登录...", "[+]".green());
    let cookies = Arc::new(CookieStoreMutex::new(CookieStore::default()));
    let client = client::build(cookies.clone())?;
    let resp = client
        .post(format!("{BASE}/_api/public/iaaa/finish"))
        .json(&serde_json::json!({ "token": token }))
        .send()
        .await
        .context("小北登录请求失败")?;
    let status = resp.status();
    let _ = resp.bytes().await;
    if !status.is_success() {
        bail!("小北拒绝了门户 token（HTTP {status}），请重新登录");
    }
    if !has_cookie(&cookies, AUTH_COOKIE) {
        bail!("小北登录后没有拿到 {AUTH_COOKIE}");
    }

    let mut session = Session::new(String::new());
    session.expires_at = Some(chrono::Utc::now().timestamp() + TOKEN_TTL);
    if !login.username.is_empty() {
        session.uid = Some(login.username.clone());
    }
    store.save_session(&session)?;
    store.save_cookie_store(&cookies)?;

    println!("{} 小北登录成功！", "[done]".green().bold());
    Ok(cookies)
}

fn has_cookie(cookies: &CookieStoreMutex, name: &str) -> bool {
    cookies
        .lock()
        .map(|s| {
            s.iter_any()
                .any(|c| c.name() == name && !c.value().is_empty())
        })
        .unwrap_or(false)
}

/// 读取已保存的会话；会话过期时尝试静默重新登录
pub async fn load() -> Result<(Store, Arc<CookieStoreMutex>)> {
    let store = Store::new(APP_NAME)?;
    let session = store
        .load_session()?
        .ok_or_else(|| anyhow!("未登录。请先运行 `xiaobei login -p`"))?;
    if session.is_expired() {
        let cookies = relogin().await?;
        return Ok((store, cookies));
    }
    let cookies = store.load_cookie_store()?;
    Ok((store, cookies))
}

/// 会话失效时用 keyring / 环境变量里的凭据重新登录一次
pub async fn relogin() -> Result<Arc<CookieStoreMutex>> {
    if !portal::silent_credentials_available() {
        bail!("小北会话已过期，请重新运行 `xiaobei login -p`");
    }
    println!("{} 会话已过期，自动重新登录...", "[auth]".cyan());
    login(&LoginMethod::Silent).await
}

pub fn status() -> Result<()> {
    let store = Store::new(APP_NAME)?;
    match store.load_session()? {
        Some(s) => {
            if s.is_expired() {
                println!("{} 会话已过期（下次调用会自动重新登录）", "●".yellow());
            } else {
                println!("{} 已登录", "●".green());
            }
            println!(
                "  创建时间 = {}",
                s.created_at.format("%Y-%m-%d %H:%M:%S UTC")
            );
            if let Some(uid) = &s.uid {
                println!("  学号     = {uid}");
            }
            println!("  配置目录 = {}", store.config_dir().display());
        }
        None => println!("{} 未登录。运行 `xiaobei login -p` 开始。", "○".red()),
    }
    Ok(())
}

pub fn logout() -> Result<()> {
    let store = Store::new(APP_NAME)?;
    store.clear()?;
    println!("{} 已清除本地会话", "✓".green());
    Ok(())
}
