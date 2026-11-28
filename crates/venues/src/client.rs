//! HTTP 客户端构建

use reqwest::header::{HeaderMap, HeaderValue};
use reqwest_cookie_store::CookieStoreMutex;
use std::sync::Arc;

pub const HOST: &str = "https://epe.pku.edu.cn";
pub const API_BASE: &str = "https://epe.pku.edu.cn/venue-server";

const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/147.0.0.0 Safari/537.36";

/// 带 cookie jar 的客户端（登录时用来接 `sso_pku_token`，之后只靠 `cgAuthorization` 头）
pub fn build(cookie_store: Arc<CookieStoreMutex>) -> anyhow::Result<reqwest::Client> {
    let mut headers = HeaderMap::new();
    headers.insert(
        "accept",
        HeaderValue::from_static("application/json, text/plain, */*"),
    );
    headers.insert(
        "accept-language",
        HeaderValue::from_static("zh-CN,zh;q=0.9"),
    );
    headers.insert("origin", HeaderValue::from_static(HOST));
    headers.insert(
        "referer",
        HeaderValue::from_static("https://epe.pku.edu.cn/venue/"),
    );

    // 校内服务直连，不走代理
    let builder = reqwest::Client::builder()
        .user_agent(UA)
        .cookie_provider(cookie_store)
        .default_headers(headers)
        .no_proxy()
        .timeout(std::time::Duration::from_secs(30));
    Ok(pkuinfo_common::tls::apply_extra_roots(builder)?.build()?)
}
