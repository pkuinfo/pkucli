//! HTTP 客户端构建

use reqwest::header::{HeaderMap, HeaderValue};
use reqwest_cookie_store::CookieStoreMutex;
use std::sync::Arc;

pub const BASE: &str = "https://simso.pku.edu.cn";

const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/147.0.0.0 Safari/537.36";

/// 带持久 cookie jar 的客户端（`SESSION` cookie，Path=/ssapi）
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
    headers.insert(
        "x-requested-with",
        HeaderValue::from_static("XMLHttpRequest"),
    );
    headers.insert("origin", HeaderValue::from_static(BASE));
    headers.insert(
        "referer",
        HeaderValue::from_static("https://simso.pku.edu.cn/pages/index.html"),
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
