//! 小北 HTTP 调用（`/_api/chat/*` 等）
//!
//! 401 时：读操作（GET）用 keyring / 环境变量里的凭据自动重新登录一次再重试；写操作（POST / PUT /
//! DELETE）从不重发，清掉会话后让用户重新登录再运行。

use crate::client::{self, BASE};
use crate::login;
use crate::parse;
use anyhow::{anyhow, bail, Context, Result};
use pkuinfo_common::replay::{is_write_method, write_not_resent};
use pkuinfo_common::session::Store;
use reqwest::Method;
use reqwest_cookie_store::CookieStoreMutex;
use serde_json::Value;
use std::sync::Arc;

pub struct Api {
    store: Store,
    cookies: Arc<CookieStoreMutex>,
    client: reqwest::Client,
    relogged: bool,
}

impl Api {
    pub async fn new() -> Result<Self> {
        let (store, cookies) = login::load().await?;
        let client = client::build(cookies.clone())?;
        Ok(Self {
            store,
            cookies,
            client,
            relogged: false,
        })
    }

    pub async fn get(&mut self, path: &str, query: &[(&str, String)]) -> Result<Value> {
        self.send(Method::GET, path, query, None, &[]).await
    }

    pub async fn send(
        &mut self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<&Value>,
        headers: &[(&str, String)],
    ) -> Result<Value> {
        loop {
            let mut req = self
                .client
                .request(method.clone(), format!("{BASE}{path}"))
                .query(query);
            for (k, v) in headers {
                req = req.header(*k, v);
            }
            if let Some(b) = body {
                req = req.json(b);
            }
            let resp = req
                .send()
                .await
                .with_context(|| format!("请求小北 {path} 失败"))?;
            let status = resp.status();
            let text = resp.text().await.context("读取小北响应失败")?;

            if status.as_u16() == 401 {
                if is_write_method(&method) {
                    self.store.clear()?;
                    return Err(write_not_resent("小北", "xiaobei login -p"));
                }
                if self.relogged {
                    bail!("小北拒绝了新会话，请重新运行 `xiaobei login -p`");
                }
                self.relogged = true;
                self.cookies = login::relogin().await?;
                self.client = client::build(self.cookies.clone())?;
                continue;
            }
            // cookie 可能被服务端刷新，顺手保存
            self.store.save_cookie_store(&self.cookies)?;

            if !status.is_success() {
                let why =
                    parse::error_message(&text).unwrap_or_else(|| text.chars().take(200).collect());
                return Err(anyhow!("小北返回 HTTP {status}：{why}"));
            }
            if text.trim().is_empty() {
                return Ok(Value::Null);
            }
            return parse::parse_json(&text);
        }
    }
}
