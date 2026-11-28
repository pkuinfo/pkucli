//! HTTP 客户端构建

use reqwest::header::{HeaderMap, HeaderValue};
use reqwest_cookie_store::CookieStoreMutex;
use std::sync::Arc;

pub const BASE: &str = "https://zx.pku.edu.cn";

const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/147.0.0.0 Safari/537.36";

/// 带持久 cookie jar 的客户端；每个请求都带 `X-Server-Identifier: aiassistant`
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
    headers.insert("origin", HeaderValue::from_static(BASE));
    headers.insert(
        "referer",
        HeaderValue::from_static("https://zx.pku.edu.cn/"),
    );
    headers.insert(
        "x-server-identifier",
        HeaderValue::from_static("aiassistant"),
    );

    // 校内服务直连，不走代理。SSE 回答可能较慢，不设整体超时，只限制连接
    let builder = reqwest::Client::builder()
        .user_agent(UA)
        .cookie_provider(cookie_store)
        .default_headers(headers)
        .no_proxy()
        .connect_timeout(std::time::Duration::from_secs(15));
    Ok(pkuinfo_common::tls::apply_extra_roots(builder)?.build()?)
}
