//! simso 登录流程
//!
//! 1. IAAA 登录（app `portal2017`）→ 门户 `ssoLogin.do`
//! 2. `GET portal2017/util/appSysRedir.do?appId=simso-biz&p1=sadEpiVisitorAppt`（不跟随重定向）
//!    → `Location: https://simso.pku.edu.cn/pages/index.html?page=<页面>.html&token=<T>`
//! 3. `GET /ssapi/simsoLogin?token=T&page=…`（header `X-Requested-With: XMLHttpRequest`）
//!    → `{ success, sid, xh }` + `SESSION` cookie（Path=/ssapi）
//!
//! `T` 一次性且很快过期（约 8 分钟），所以拿到后立刻兑换。之后每次请求带 `sid` 和 `_sk=<学号>`。

use crate::client::{self, BASE};
use crate::parse;
use anyhow::{anyhow, bail, Context, Result};
use colored::Colorize;
use cookie_store::CookieStore;
use pkuinfo_common::{
    portal::{self, LoginMethod},
    session::{Session, Store},
};
use reqwest_cookie_store::CookieStoreMutex;
use std::sync::Arc;

pub const APP_NAME: &str = "simso";
const PORTAL_APP_ID: &str = "simso-biz";
/// 首次登录走的门户页面；换到的会话对 simso 所有页面通用
const PORTLET: &str = "sadEpiVisitorAppt";

/// `Location` 里的 `page` 参数，缺省为访客预约页
pub fn page_from_location(location: &str) -> String {
    url::Url::parse(location)
        .ok()
        .and_then(|u| {
            u.query_pairs()
                .find(|(k, _)| k == "page")
                .map(|(_, v)| v.into_owned())
        })
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| format!("{PORTLET}.html"))
}

/// 登录并保存会话；返回 (cookie jar, sid, 学号)
pub async fn login(method: &LoginMethod) -> Result<(Arc<CookieStoreMutex>, String, String)> {
    let store = Store::new(APP_NAME)?;
    let (location, _login) = portal::login_and_redirect(
        store.config_dir(),
        method,
        PORTAL_APP_ID,
        &[("p1", PORTLET)],
    )
    .await?;
    let token = portal::handoff_token(&location).ok_or_else(|| anyhow!("跳转地址里没有 token"))?;

    println!("{} 完成学生信息服务登录...", "[+]".green());
    let cookies = Arc::new(CookieStoreMutex::new(CookieStore::default()));
    let http = client::build(cookies.clone())?;
    let resp = http
        .get(format!("{BASE}/ssapi/simsoLogin"))
        .query(&[
            ("token", token.as_str()),
            ("page", &page_from_location(&location)),
        ])
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("学生信息服务登录请求失败")?;
    let status = resp.status();
    let text = resp.text().await.context("读取登录应答失败")?;
    if !status.is_success() {
        bail!("学生信息服务登录失败：HTTP {status}");
    }
    let (sid, xh) = parse::parse_login(&text)?;

    let mut session = Session::new(sid.clone());
    session.uid = Some(xh.clone());
    store.save_session(&session)?;
    store.save_cookie_store(&cookies)?;

    println!("{} 学生信息服务登录成功！", "[done]".green().bold());
    Ok((cookies, sid, xh))
}

/// 读取已保存的会话（sid 存在 `session.json` 的 token 里，学号在 uid）
pub fn load() -> Result<(Store, Arc<CookieStoreMutex>, String, String)> {
    let store = Store::new(APP_NAME)?;
    let session = store
        .load_session()?
        .ok_or_else(|| anyhow!("未登录。请先运行 `simso login -p`"))?;
    let xh = session
        .uid
        .clone()
        .filter(|u| !u.is_empty())
        .ok_or_else(|| anyhow!("会话里没有学号，请重新运行 `simso login -p`"))?;
    let cookies = store.load_cookie_store()?;
    Ok((store, cookies, session.token, xh))
}

/// 会话失效时用 keyring / 环境变量里的凭据重新登录一次
pub async fn relogin() -> Result<(Arc<CookieStoreMutex>, String, String)> {
    if !portal::silent_credentials_available() {
        bail!("学生信息服务会话已失效，请重新运行 `simso login -p`");
    }
    println!("{} 会话已失效，自动重新登录...", "[auth]".cyan());
    login(&LoginMethod::Silent).await
}

pub fn status() -> Result<()> {
    let store = Store::new(APP_NAME)?;
    match store.load_session()? {
        Some(s) => {
            println!("{} 已登录（会话是否仍有效在下次调用时确认）", "●".green());
            println!(
                "  创建时间 = {}",
                s.created_at.format("%Y-%m-%d %H:%M:%S UTC")
            );
            if let Some(uid) = &s.uid {
                println!("  学号     = {uid}");
            }
            println!("  配置目录 = {}", store.config_dir().display());
        }
        None => println!("{} 未登录。运行 `simso login -p` 开始。", "○".red()),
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
    fn page_param() {
        assert_eq!(
            page_from_location(
                "https://simso.pku.edu.cn/pages/index.html?page=sadEpidemicAccess.html&token=abc"
            ),
            "sadEpidemicAccess.html"
        );
        assert_eq!(
            page_from_location("https://simso.pku.edu.cn/pages/index.html?token=abc"),
            "sadEpiVisitorAppt.html"
        );
    }
}
