//! 智慧场馆登录流程
//!
//! 1. IAAA 登录（app `ty`，回调 `https://epe.pku.edu.cn/ggtypt/dologin`）
//! 2. `GET /ggtypt/dologin?_rand=…&token=<iaaa>` → cookie `sso_pku_token`
//! 3. `POST /venue-server/api/login`，头 `sso-token: <sso_pku_token>` → `data.token.access_token`
//! 4. `POST /venue-server/roleLogin roleid=3`（学生），头 `cgAuthorization: <上一步 token>`
//!    → 带角色的 `access_token`，之后每个请求都放在 `cgAuthorization` 头里

use crate::api;
use crate::client::{self, HOST};
use crate::parse::{self, Envelope};
use anyhow::{anyhow, bail, Context, Result};
use colored::Colorize;
use cookie_store::CookieStore;
use pkuinfo_common::{
    iaaa::IaaaConfig,
    portal::{self, LoginMethod},
    session::{Session, Store},
};
use reqwest::Method;
use reqwest_cookie_store::CookieStoreMutex;
use serde_json::{Map, Value};
use std::sync::Arc;

pub const APP_NAME: &str = "venues";
const IAAA_APP_ID: &str = "ty";
const IAAA_REDIRECT: &str = "https://epe.pku.edu.cn/ggtypt/dologin";
/// JWT 没有 exp 时的保守有效期
const FALLBACK_TTL: i64 = 2 * 3600;
/// 学生角色
const ROLE_STUDENT: &str = "3";

fn iaaa_config() -> IaaaConfig {
    IaaaConfig {
        app_id: IAAA_APP_ID.to_string(),
        redirect_url: IAAA_REDIRECT.to_string(),
    }
}

fn cookie_value(cookies: &CookieStoreMutex, name: &str) -> Option<String> {
    let store = cookies.lock().ok()?;
    let v = store
        .iter_any()
        .find(|c| c.name() == name && !c.value().is_empty())
        .map(|c| c.value().to_string());
    v
}

fn data_of(step: &str, status: u16, body: &str) -> Result<Value> {
    match parse::check_envelope(status, body) {
        Envelope::Ok(v) => Ok(v),
        Envelope::Unauthorized(why) | Envelope::Error(why) => bail!("{step}失败：{why}"),
    }
}

/// 登录并保存会话，返回 `cgAuthorization` token
pub async fn login(method: &LoginMethod) -> Result<String> {
    let store = Store::new(APP_NAME)?;
    let iaaa = portal::iaaa_login(&iaaa_config(), store.config_dir(), method).await?;

    println!("{} 完成智慧场馆登录...", "[+]".green());
    let cookies = Arc::new(CookieStoreMutex::new(CookieStore::default()));
    let client = client::build(cookies.clone())?;

    let rand = format!("0.{}", chrono::Utc::now().timestamp_subsec_nanos());
    let resp = client
        .get(format!("{HOST}/ggtypt/dologin"))
        .query(&[("_rand", rand.as_str()), ("token", iaaa.token.as_str())])
        .send()
        .await
        .context("智慧场馆 SSO 回调失败")?;
    let status = resp.status();
    let _ = resp.bytes().await;
    if status.is_client_error() || status.is_server_error() {
        bail!("智慧场馆 SSO 回调 HTTP {status}");
    }
    let sso = cookie_value(&cookies, "sso_pku_token")
        .ok_or_else(|| anyhow!("智慧场馆没有下发 sso_pku_token，IAAA token 可能已失效"))?;

    let (status, body) = api::signed(
        &client,
        Method::POST,
        "/api/login",
        Map::new(),
        &[("sso-token", sso.as_str())],
    )
    .await?;
    let first = parse::access_token(&data_of("智慧场馆登录", status, &body)?)?;

    let mut form = Map::new();
    form.insert("roleid".into(), Value::from(ROLE_STUDENT));
    let (status, body) = api::signed(
        &client,
        Method::POST,
        "/roleLogin",
        form,
        &[("cgAuthorization", first.as_str())],
    )
    .await?;
    let token = parse::access_token(&data_of("选择学生身份", status, &body)?)?;

    let mut session = Session::new(token.clone());
    let now = chrono::Utc::now().timestamp();
    session.expires_at = Some(
        parse::jwt_exp(&token)
            .map(|exp| exp - 300)
            .unwrap_or(now + FALLBACK_TTL),
    );
    if !iaaa.username.is_empty() {
        session.uid = Some(iaaa.username.clone());
    }
    store.save_session(&session)?;

    println!("{} 智慧场馆登录成功！", "[done]".green().bold());
    Ok(token)
}

/// 读取已保存的 token；过期时尝试静默重新登录
pub async fn load_token() -> Result<String> {
    let store = Store::new(APP_NAME)?;
    let session = store
        .load_session()?
        .ok_or_else(|| anyhow!("未登录。请先运行 `venues login -p`"))?;
    if session.is_expired() || session.token.is_empty() {
        return relogin().await;
    }
    Ok(session.token)
}

/// 会话失效时用 keyring / 环境变量里的凭据重新登录一次
pub async fn relogin() -> Result<String> {
    if !portal::silent_credentials_available() {
        bail!("智慧场馆会话已过期，请重新运行 `venues login -p`");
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
            if let Some(exp) = s
                .expires_at
                .and_then(|e| chrono::DateTime::from_timestamp(e, 0))
            {
                println!("  过期时间 = {}", exp.format("%Y-%m-%d %H:%M:%S UTC"));
            }
            if let Some(uid) = &s.uid {
                println!("  学号     = {uid}");
            }
            println!("  配置目录 = {}", store.config_dir().display());
        }
        None => println!("{} 未登录。运行 `venues login -p` 开始。", "○".red()),
    }
    Ok(())
}

pub fn logout() -> Result<()> {
    let store = Store::new(APP_NAME)?;
    store.clear()?;
    println!("{} 已清除本地会话", "✓".green());
    Ok(())
}
