//! 班车预约 HTTP 调用（wproc.pku.edu.cn）
//!
//! 会话失效（e = 10042 / 100421、HTTP 401、跳登录页）时：读操作用 keyring / 环境变量里的凭据自动重新
//! 登录一次再重试；预约和取消从不重发，清掉会话后让用户重新登录再运行。

use crate::client::{self, WPROC};
use crate::login;
use crate::parse;
use anyhow::{bail, Context, Result};
use pkuinfo_common::replay::write_not_resent;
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
        let (store, mut cookies) = login::load()?;
        if !login::has_session(&cookies) {
            cookies = login::relogin().await?;
        }
        let client = client::build(cookies.clone())?;
        Ok(Self {
            store,
            cookies,
            client,
            relogged: false,
        })
    }

    pub async fn get(&mut self, path: &str, query: &[(&str, String)]) -> Result<Value> {
        let text = self.send(Method::GET, path, query, None).await?;
        parse::envelope(&text)
    }

    /// 表单 POST，返回原始响应文本（预约的应答有 e = 2 等特殊含义，由调用方解析）
    pub async fn post_form(&mut self, path: &str, form: &[(String, String)]) -> Result<String> {
        self.send(Method::POST, path, &[], Some(form)).await
    }

    async fn send(
        &mut self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        form: Option<&[(String, String)]>,
    ) -> Result<String> {
        loop {
            let mut req = self
                .client
                .request(method.clone(), format!("{WPROC}{path}"))
                .query(query);
            if let Some(f) = form {
                req = req.form(f);
            }
            let resp = req
                .send()
                .await
                .with_context(|| format!("请求班车预约 {path} 失败"))?;
            let status = resp.status();
            let location = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let text = resp.text().await.context("读取班车预约响应失败")?;

            if parse::session_lost(status.as_u16(), &text, location.as_deref()) {
                if parse::is_write(&method, path) {
                    self.store.clear()?;
                    return Err(write_not_resent("班车预约", "shuttle login -p"));
                }
                if self.relogged {
                    bail!("班车预约拒绝了新会话，请重新运行 `shuttle login -p`（需要校园网）");
                }
                self.relogged = true;
                self.cookies = login::relogin().await?;
                self.client = client::build(self.cookies.clone())?;
                continue;
            }
            self.store.save_cookie_store(&self.cookies)?;
            if !status.is_success() {
                bail!("班车预约返回 HTTP {status}");
            }
            return Ok(text);
        }
    }
}
