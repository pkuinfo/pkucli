//! HTTP 客户端与地址白名单
//!
//! 校医院的两个系统都是校园网内的明文 HTTP：i看牙在 `http://222.29.72.252`（80 端口），体检/检验/
//! 检查报告在 `http://222.29.72.252:8080/hospital`。**所有请求只允许发往这两个源**：每个请求和每一跳
//! 重定向都先过 [`guard`]，别的主机、https、别的端口、带用户名密码的地址一律拒绝。

use anyhow::{anyhow, bail, Context, Result};
use reqwest::{Method, RequestBuilder, StatusCode, Url};
use reqwest_cookie_store::CookieStoreMutex;
use std::sync::Arc;

pub const HOST: &str = "222.29.72.252";
pub const DENTAL_ORIGIN: &str = "http://222.29.72.252";
pub const REPORTS_ORIGIN: &str = "http://222.29.72.252:8080";

const UA: &str = "Mozilla/5.0 (Linux; Android 15; SM-S938B) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/147.0.0.0 Mobile Safari/537.36";

pub const CAMPUS_ONLY: &str = "校医院（222.29.72.252）只能在校园网内访问，请连接校园网后再试";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum App {
    /// i看牙，端口 80
    Dental,
    /// 体检/检验/检查报告，端口 8080
    Reports,
}

/// 地址白名单：只有 `http://222.29.72.252`（80）和 `http://222.29.72.252:8080`
pub fn guard(url: &str) -> Result<(Url, App)> {
    let u = Url::parse(url).map_err(|_| anyhow!("地址无效：{url}"))?;
    if u.scheme() != "http" {
        bail!("只允许访问校医院的 http 地址");
    }
    if !u.username().is_empty() || u.password().is_some() || u.fragment().is_some() {
        bail!("地址里不能带用户信息或锚点");
    }
    if u.host_str() != Some(HOST) {
        bail!("只允许访问校医院 {HOST}");
    }
    let app = match u.port_or_known_default() {
        Some(80) => App::Dental,
        Some(8080) => App::Reports,
        _ => bail!("只允许访问校医院的 80 和 8080 端口"),
    };
    Ok((u, app))
}

/// 连不上 / 超时几乎一定是不在校园网
pub fn campus_error(e: reqwest::Error, what: &str) -> anyhow::Error {
    if e.is_connect() || e.is_timeout() {
        anyhow!(CAMPUS_ONLY)
    } else {
        // 不带 URL：i看牙的查询参数里有 sessionKey
        anyhow::Error::new(e.without_url()).context(format!("请求{what}失败"))
    }
}

pub struct Http {
    client: reqwest::Client,
}

impl Http {
    /// 带 cookie jar、不跟随重定向、不走代理的客户端
    pub fn new(cookies: Arc<CookieStoreMutex>) -> Result<Self> {
        let builder = reqwest::Client::builder()
            .user_agent(UA)
            .cookie_provider(cookies)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(std::time::Duration::from_secs(30));
        Ok(Self {
            client: pkuinfo_common::tls::apply_extra_roots(builder)?.build()?,
        })
    }

    /// 经过白名单检查的请求
    pub fn request(&self, method: Method, url: &str) -> Result<RequestBuilder> {
        let (u, _) = guard(url)?;
        Ok(self
            .client
            .request(method, u)
            .header("accept-language", "zh-CN,zh;q=0.9")
            .header("x-requested-with", "XMLHttpRequest"))
    }

    /// GET 并手动跟随重定向（每一跳都过白名单），返回 (状态, 最终地址, 正文)
    pub async fn get_following(
        &self,
        start: &str,
        max_hops: usize,
    ) -> Result<(StatusCode, String, String)> {
        let mut url = start.to_string();
        for _ in 0..=max_hops {
            let resp = self
                .request(Method::GET, &url)?
                .send()
                .await
                .map_err(|e| campus_error(e, "校医院"))?;
            let status = resp.status();
            let location = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let body = resp.text().await.unwrap_or_default();
            if status.is_redirection() {
                if let Some(loc) = location {
                    let base = Url::parse(&url).context("地址无效")?;
                    let next = base.join(&loc).context("重定向地址无效")?;
                    guard(next.as_str())?;
                    url = next.to_string();
                    continue;
                }
            }
            return Ok((status, url, body));
        }
        bail!("重定向次数过多")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_only_the_two_origins() {
        assert_eq!(
            guard("http://222.29.72.252/api/Appt/GetNeeds?x=1")
                .unwrap()
                .1,
            App::Dental
        );
        assert_eq!(
            guard("http://222.29.72.252:80/index.html").unwrap().1,
            App::Dental
        );
        assert_eq!(
            guard("http://222.29.72.252:8080/hospital/isUserLogged.do")
                .unwrap()
                .1,
            App::Reports
        );
    }

    #[test]
    fn refuses_everything_else() {
        for bad in [
            "https://222.29.72.252/",
            "http://222.29.72.253/",
            "http://example.com/",
            "http://222.29.72.252:9000/",
            "http://222.29.72.252:443/",
            "http://user:pw@222.29.72.252/",
            "http://222.29.72.252@evil.com/",
            "http://evil.com/222.29.72.252",
            "ftp://222.29.72.252/",
            "http://222.29.72.252/#x",
            "/relative",
            "",
        ] {
            assert!(guard(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn request_builder_applies_the_guard() {
        let http = Http::new(Arc::new(CookieStoreMutex::default())).unwrap();
        assert!(http.request(Method::GET, "http://222.29.72.252/x").is_ok());
        assert!(http.request(Method::GET, "http://example.com/x").is_err());
        assert!(http
            .request(Method::POST, "https://222.29.72.252/x")
            .is_err());
    }
}
