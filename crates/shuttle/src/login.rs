//! 班车预约登录流程（校园网内）
//!
//! 1. IAAA（app `portal2017`）→ 门户 → `appSysRedir.do?appId=process` → 一次性 token
//!    → `https://process.pku.edu.cn/site/login/cas-login?token=T`（网上办事大厅，`PHPSESSID`）
//! 2. `GET process/site/pku-seal/login?targetAppId=wproc&redirect_url=<大厅页>` → 302 `…&token=T2`
//! 3. `GET wproc/api/login/main?redirect_url=…&token=T2` → … → wproc 的 `PHPSESSID`
//!
//! `process.pku.edu.cn` 校外不通（超时），所以第 1、2 步在校外会失败，这里给出明确的提示。

use crate::client::{self, HALL, PROCESS, WPROC};
use anyhow::{anyhow, bail, Context, Result};
use colored::Colorize;
use cookie_store::CookieStore;
use pkuinfo_common::{
    portal::{self, LoginMethod},
    session::{Session, Store},
};
use reqwest_cookie_store::CookieStoreMutex;
use std::sync::Arc;

pub const APP_NAME: &str = "shuttle";
const PORTAL_APP_ID: &str = "process";
const HOSTS: [&str; 2] = ["process.pku.edu.cn", "wproc.pku.edu.cn"];
const SESSION_COOKIE: &str = "PHPSESSID";

pub const CAMPUS_ONLY: &str =
    "新燕园班车预约只能在校园网内使用：网上办事大厅（process.pku.edu.cn）校外无法访问";

/// 传输层失败（连不上 / 超时）视为不在校园网
fn campus_only<T>(r: Result<T>) -> Result<T> {
    r.map_err(|e| {
        let transport = e.chain().any(|c| {
            c.downcast_ref::<reqwest::Error>()
                .is_some_and(|r| r.is_connect() || r.is_timeout())
        });
        if transport {
            anyhow!(CAMPUS_ONLY)
        } else {
            e
        }
    })
}

/// jar 里有没有 wproc 的 `PHPSESSID`
pub fn has_session(cookies: &CookieStoreMutex) -> bool {
    cookies
        .lock()
        .map(|s| {
            s.get("wproc.pku.edu.cn", "/", SESSION_COOKIE)
                .is_some_and(|c| !c.value().is_empty())
        })
        .unwrap_or(false)
}

/// 登录并保存会话；返回新的 cookie jar
pub async fn login(method: &LoginMethod) -> Result<Arc<CookieStoreMutex>> {
    let store = Store::new(APP_NAME)?;
    let (location, login) =
        portal::login_and_redirect(store.config_dir(), method, PORTAL_APP_ID, &[]).await?;

    println!("{} 进入网上办事大厅...", "[+]".green());
    let cookies = Arc::new(CookieStoreMutex::new(CookieStore::default()));
    let http = client::build(cookies.clone())?;

    // 1. 办事大厅会话
    let cas = campus_only(portal::follow_hops(&http, &location, &HOSTS, 10).await)?;
    if cas.status.as_u16() >= 400 {
        bail!("网上办事大厅登录失败：HTTP {}", cas.status);
    }

    // 2. 办事大厅 → wproc 的二次 token（读 Location，不跟随）
    let seal_url = url::Url::parse_with_params(
        &format!("{PROCESS}/site/pku-seal/login"),
        &[("targetAppId", "wproc"), ("redirect_url", HALL)],
    )?;
    let resp = campus_only(
        http.get(seal_url)
            .send()
            .await
            .context("请求 process.pku.edu.cn 失败"),
    )?;
    let loc = resp
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let _ = resp.bytes().await;
    let token2 = loc
        .as_deref()
        .and_then(|l| url::Url::parse(&format!("{PROCESS}/")).ok()?.join(l).ok())
        .and_then(|u| portal::handoff_token(u.as_str()))
        .ok_or_else(|| anyhow!("办事大厅没有给出班车预约的跳转 token"))?;

    // 3. wproc 会话
    let main_url = url::Url::parse_with_params(
        &format!("{WPROC}/api/login/main"),
        &[("redirect_url", HALL), ("token", token2.as_str())],
    )?;
    let main = portal::follow_hops(&http, main_url.as_str(), &HOSTS, 10).await?;
    if main.status.as_u16() >= 400 {
        bail!("班车预约登录失败：HTTP {}", main.status);
    }
    if !has_session(&cookies) {
        bail!("班车预约登录后没有拿到 {SESSION_COOKIE}");
    }

    let mut session = Session::new(String::new());
    if !login.username.is_empty() {
        session.uid = Some(login.username.clone());
    }
    store.save_session(&session)?;
    store.save_cookie_store(&cookies)?;

    println!("{} 班车预约登录成功！", "[done]".green().bold());
    Ok(cookies)
}

/// 读取已保存的会话
pub fn load() -> Result<(Store, Arc<CookieStoreMutex>)> {
    let store = Store::new(APP_NAME)?;
    store
        .load_session()?
        .ok_or_else(|| anyhow!("未登录。请先运行 `shuttle login -p`（需要校园网）"))?;
    let cookies = store.load_cookie_store()?;
    Ok((store, cookies))
}

/// 会话失效时用 keyring / 环境变量里的凭据重新登录一次
pub async fn relogin() -> Result<Arc<CookieStoreMutex>> {
    if !portal::silent_credentials_available() {
        bail!("班车预约会话已失效，请重新运行 `shuttle login -p`（需要校园网）");
    }
    println!("{} 会话已失效，自动重新登录...", "[auth]".cyan());
    login(&LoginMethod::Silent).await
}

pub fn status() -> Result<()> {
    let store = Store::new(APP_NAME)?;
    match store.load_session()? {
        Some(s) => {
            let live = store
                .load_cookie_store()
                .map(|c| has_session(&c))
                .unwrap_or(false);
            if live {
                println!("{} 已登录（会话是否仍有效在下次调用时确认）", "●".green());
            } else {
                println!(
                    "{} 会话 cookie 缺失（下次调用会自动重新登录）",
                    "●".yellow()
                );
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
        None => println!(
            "{} 未登录。运行 `shuttle login -p` 开始（需要校园网）。",
            "○".red()
        ),
    }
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
    fn non_transport_errors_pass_through() {
        let e = campus_only::<()>(Err(anyhow!("别的错误"))).unwrap_err();
        assert_eq!(e.to_string(), "别的错误");
    }

    #[test]
    fn empty_jar_has_no_session() {
        let jar = CookieStoreMutex::new(CookieStore::default());
        assert!(!has_session(&jar));
    }
}
