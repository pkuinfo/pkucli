//! 校内信息门户（portal.pku.edu.cn/portal2017）应用跳转
//!
//! 门户应用列表里的很多新应用（饭小北、小北、小北智学……）没有自己的 IAAA app id，
//! 只能从门户拿一次性的跳转 token：
//!
//! 1. IAAA 登录（app `portal2017`）→ `GET /portal2017/ssoLogin.do?_rand=…&token=<iaaa>`
//! 2. `GET /portal2017/util/appSysRedir.do?appId=<应用>`（不跟随重定向）
//!    → `302 Location: https://<host>/<callback>?token=<T>&…`
//!
//! `T` 只能用一次，由各应用自己换成会话。另外提供各 crate 共用的 IAAA 登录入口
//! （密码 / 扫码 / 静默），静默模式只用 keyring 或环境变量里的凭据，不交互。

use crate::{
    credential,
    iaaa::{self, IaaaConfig},
    otp,
    qr::QrDisplayMode,
};
use anyhow::{anyhow, bail, Context, Result};
use colored::Colorize;
use std::path::Path;

pub const PORTAL_BASE: &str = "https://portal.pku.edu.cn/portal2017";
pub const PORTAL_IAAA_APP_ID: &str = "portal2017";
pub const PORTAL_SSO_URL: &str = "https://portal.pku.edu.cn/portal2017/ssoLogin.do";

const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/147.0.0.0 Safari/537.36";

/// 门户的 IAAA 配置
pub fn iaaa_config() -> IaaaConfig {
    IaaaConfig {
        app_id: PORTAL_IAAA_APP_ID.to_string(),
        redirect_url: PORTAL_SSO_URL.to_string(),
    }
}

/// IAAA 登录方式
#[derive(Debug, Clone)]
pub enum LoginMethod {
    /// 密码登录（keyring → 环境变量 → 交互输入）
    Password { username: Option<String> },
    /// 北京大学 App 扫码
    Qr(QrDisplayMode),
    /// 会话失效时的自动重新登录：只用 keyring / 环境变量，不交互
    Silent,
}

/// IAAA 登录结果
pub struct IaaaLogin {
    pub token: String,
    /// 学号（扫码登录时为空）
    pub username: String,
}

/// keyring 或环境变量里是否有可用于静默登录的凭据
pub fn silent_credentials_available() -> bool {
    let env = std::env::var("PKU_USERNAME").is_ok_and(|v| !v.is_empty())
        && std::env::var("PKU_PASSWORD").is_ok_and(|v| !v.is_empty());
    env || credential::keyring_has_credential().0
}

fn base_builder() -> reqwest::ClientBuilder {
    // 校内服务一律直连，不走系统代理
    reqwest::Client::builder()
        .user_agent(UA)
        .no_proxy()
        .timeout(std::time::Duration::from_secs(30))
}

/// 用于 IAAA 登录的简单客户端（内置 cookie jar，跟随重定向）
pub fn build_iaaa_client() -> Result<reqwest::Client> {
    let builder = base_builder().cookie_store(true);
    crate::tls::apply_extra_roots(builder)?
        .build()
        .context("创建 HTTP 客户端失败")
}

/// 统一的 IAAA 登录：密码 / 扫码 / 静默
///
/// `otp_dir` 是 OTP 配置所在目录（各 crate 的 `Store::config_dir()`），有手机令牌时自动填入。
pub async fn iaaa_login(
    config: &IaaaConfig,
    otp_dir: &Path,
    method: &LoginMethod,
) -> Result<IaaaLogin> {
    let client = build_iaaa_client()?;
    match method {
        LoginMethod::Qr(mode) => {
            let token = iaaa::login_qrcode(&client, config, otp_dir, *mode).await?;
            Ok(IaaaLogin {
                token: token.token,
                username: String::new(),
            })
        }
        LoginMethod::Password { username } => {
            let cred = credential::resolve_credential(username.as_deref())?;
            password_login(&client, config, otp_dir, &cred).await
        }
        LoginMethod::Silent => {
            if !silent_credentials_available() {
                bail!("没有可用于自动登录的凭据（keyring 或 PKU_USERNAME/PKU_PASSWORD）");
            }
            let cred = credential::resolve_credential(None)?;
            password_login(&client, config, otp_dir, &cred).await
        }
    }
}

async fn password_login(
    client: &reqwest::Client,
    config: &IaaaConfig,
    otp_dir: &Path,
    cred: &credential::Credential,
) -> Result<IaaaLogin> {
    let otp_code = otp::get_current_otp(otp_dir)?;
    if otp_code.is_some() {
        println!("{} 已自动填入手机令牌", "[otp]".cyan());
    }
    let token = iaaa::login_password(
        client,
        config,
        &cred.username,
        &cred.password,
        otp_code.as_deref(),
    )
    .await?;
    Ok(IaaaLogin {
        token: token.token,
        username: cred.username.clone(),
    })
}

/// 用门户的 IAAA token 建立门户会话，再取某个应用的跳转地址（`Location`，内含一次性 token）
pub async fn app_redirect(portal_iaaa_token: &str, app_id: &str) -> Result<String> {
    app_redirect_with(portal_iaaa_token, app_id, &[]).await
}

/// 同 [`app_redirect`]，`extra` 是跳转时额外带的参数（如 simso 的 `p1=<portletId>`）
pub async fn app_redirect_with(
    portal_iaaa_token: &str,
    app_id: &str,
    extra: &[(&str, &str)],
) -> Result<String> {
    let builder = base_builder()
        .cookie_store(true)
        .redirect(reqwest::redirect::Policy::none());
    let client = crate::tls::apply_extra_roots(builder)?
        .build()
        .context("创建 HTTP 客户端失败")?;

    let rand = format!("0.{}", chrono::Utc::now().timestamp_subsec_nanos());
    let resp = client
        .get(PORTAL_SSO_URL)
        .query(&[("_rand", rand.as_str()), ("token", portal_iaaa_token)])
        .send()
        .await
        .context("门户 SSO 请求失败")?;
    let status = resp.status();
    let _ = resp.bytes().await;
    if !status.is_success() && !status.is_redirection() {
        bail!("门户 SSO 登录失败：HTTP {status}");
    }

    let mut query = vec![("appId", app_id)];
    query.extend_from_slice(extra);
    let resp = client
        .get(format!("{PORTAL_BASE}/util/appSysRedir.do"))
        .query(&query)
        .send()
        .await
        .context("门户应用跳转请求失败")?;
    let status = resp.status();
    let location = resp
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .ok_or_else(|| anyhow!("门户没有返回应用跳转地址（HTTP {status}）"))?;
    if handoff_token(&location).is_none() {
        bail!("门户跳转地址里没有 token，门户会话可能未建立");
    }
    Ok(location)
}

/// 从应用跳转地址中取出一次性 token（`?token=<T>`）
pub fn handoff_token(location: &str) -> Option<String> {
    let url = url::Url::parse(location).ok()?;
    url.query_pairs()
        .find(|(k, _)| k == "token")
        .map(|(_, v)| v.into_owned())
        .filter(|v| !v.is_empty())
}

/// 一步到位：IAAA（portal2017）→ 门户 → 应用一次性 token
pub async fn login_and_handoff(
    otp_dir: &Path,
    method: &LoginMethod,
    app_id: &str,
) -> Result<(String, IaaaLogin)> {
    let (location, login) = login_and_redirect(otp_dir, method, app_id, &[]).await?;
    let token = handoff_token(&location).ok_or_else(|| anyhow!("跳转地址里没有 token"))?;
    Ok((token, login))
}

/// 同 [`login_and_handoff`]，但返回完整的跳转地址（含应用回调路径），并可带额外跳转参数
pub async fn login_and_redirect(
    otp_dir: &Path,
    method: &LoginMethod,
    app_id: &str,
    extra: &[(&str, &str)],
) -> Result<(String, IaaaLogin)> {
    let login = iaaa_login(&iaaa_config(), otp_dir, method).await?;
    println!("{} 从信息门户跳转到应用...", "[+]".green());
    let location = app_redirect_with(&login.token, app_id, extra).await?;
    Ok((location, login))
}

/// 门户给的跳转地址常是 `http://`；对已知支持 https 的主机改写成 `https://`
pub fn upgrade_http(url: &str, https_hosts: &[&str]) -> String {
    match url::Url::parse(url) {
        Ok(u) if u.scheme() == "http" && u.host_str().is_some_and(|h| https_hosts.contains(&h)) => {
            let mut u = u;
            if u.set_scheme("https").is_ok() && u.port() == Some(80) {
                let _ = u.set_port(None);
            }
            u.to_string()
        }
        _ => url.to_string(),
    }
}

/// [`follow_hops`] 的结果：最后一次响应
pub struct Hop {
    pub status: reqwest::StatusCode,
    /// 最后请求的地址
    pub url: String,
    /// 最后一次响应的 `Location`（没有跟随时才有）
    pub location: Option<String>,
    pub body: String,
}

/// 手动跟随重定向：每一跳都必须在 `hosts` 里（别的主机不请求），`http` 跳转对这些主机升级成 `https`。
/// `client` 必须是 `redirect(Policy::none())`。
pub async fn follow_hops(
    client: &reqwest::Client,
    start: &str,
    hosts: &[&str],
    max_hops: usize,
) -> Result<Hop> {
    let mut url = upgrade_http(start, hosts);
    if !host_allowed(&url, hosts) {
        bail!("跳转地址 {} 不在允许的主机里，已拒绝访问", host_of(&url));
    }
    for _ in 0..=max_hops {
        let resp = client
            .get(&url)
            .send()
            .await
            .with_context(|| format!("请求 {} 失败", host_of(&url)))?;
        let status = resp.status();
        let location = resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let body = resp.text().await.unwrap_or_default();
        if status.is_redirection() {
            if let Some(loc) = &location {
                let next = url::Url::parse(&url)
                    .and_then(|base| base.join(loc))
                    .map(|u| upgrade_http(u.as_str(), hosts))
                    .context("重定向地址无效")?;
                if host_allowed(&next, hosts) {
                    url = next;
                    continue;
                }
            }
        }
        return Ok(Hop {
            status,
            url,
            location,
            body,
        });
    }
    bail!("重定向次数过多")
}

/// `url` 是 http(s)、不带用户信息，且主机在 `hosts` 里
fn host_allowed(url: &str, hosts: &[&str]) -> bool {
    url::Url::parse(url).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.username().is_empty()
            && u.password().is_none()
            && u.host_str().is_some_and(|h| hosts.contains(&h))
    })
}

fn host_of(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_else(|| url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_from_location() {
        let loc = "https://rec.pku.edu.cn/auth/callback?token=450963f1ad0631a558431fc05c40ce4a&_rand=0.1&closeOnExit=true";
        assert_eq!(
            handoff_token(loc).as_deref(),
            Some("450963f1ad0631a558431fc05c40ce4a")
        );
        assert_eq!(
            handoff_token("https://zx.pku.edu.cn/validate?token=abc").as_deref(),
            Some("abc")
        );
        assert!(handoff_token("https://portal.pku.edu.cn/portal2017/login.jsp").is_none());
        assert!(handoff_token("https://x/?token=").is_none());
        assert!(handoff_token("not a url").is_none());
    }

    #[test]
    fn hop_hosts_must_be_listed() {
        let hosts = ["wxsp.pku.edu.cn"];
        assert!(host_allowed("https://wxsp.pku.edu.cn/bxsp2020/", &hosts));
        assert!(host_allowed("http://wxsp.pku.edu.cn/x", &hosts));
        for bad in [
            "https://evil.com/",
            "https://wxsp.pku.edu.cn@evil.com/",
            "https://user:pw@wxsp.pku.edu.cn/",
            "https://wxsp.pku.edu.cn.evil.com/",
            "ftp://wxsp.pku.edu.cn/",
            "/relative",
        ] {
            assert!(!host_allowed(bad, &hosts), "{bad}");
        }
    }

    #[test]
    fn http_upgrade_only_for_listed_hosts() {
        let hosts = ["wxsp.pku.edu.cn"];
        assert_eq!(
            upgrade_http(
                "http://wxsp.pku.edu.cn/bxsp2020/ssoLogin.do?token=a",
                &hosts
            ),
            "https://wxsp.pku.edu.cn/bxsp2020/ssoLogin.do?token=a"
        );
        assert_eq!(
            upgrade_http("http://wxsp.pku.edu.cn:80/x", &hosts),
            "https://wxsp.pku.edu.cn/x"
        );
        assert_eq!(
            upgrade_http("http://222.29.72.252/x", &hosts),
            "http://222.29.72.252/x"
        );
        assert_eq!(upgrade_http("not a url", &hosts), "not a url");
    }
}
