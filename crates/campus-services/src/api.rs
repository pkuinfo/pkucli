//! 报修 / 人员查询的 HTTP 调用
//!
//! 会话失效（401、重定向、返回登录页）时：读操作用 keyring / 环境变量里的凭据自动重新登录一次再重试；
//! 提交报修单从不重发，清掉会话后让用户重新登录再运行。网络错误里的 URL（带 personId）不打印。

use crate::parse;
use crate::session::Service;
use anyhow::{bail, Context, Result};
use pkuinfo_common::replay::write_not_resent;
use pkuinfo_common::session::Store;
use reqwest::multipart::Form;
use reqwest_cookie_store::CookieStoreMutex;
use serde_json::Value;
use std::sync::Arc;

pub enum Body<'a> {
    Empty,
    Json(&'a Value),
    Multipart(&'a [(&'static str, String)]),
}

pub struct Api {
    svc: &'static Service,
    store: Store,
    cookies: Arc<CookieStoreMutex>,
    client: reqwest::Client,
    /// 登录时的学号（二维码登录没有）
    pub person_id: Option<String>,
    relogged: bool,
}

impl Api {
    pub async fn new(svc: &'static Service) -> Result<Self> {
        let (store, mut cookies, person_id) = svc.load()?;
        if !svc.has_session(&cookies) {
            cookies = svc.relogin().await?;
        }
        let client = svc.client(cookies.clone())?;
        Ok(Self {
            svc,
            store,
            cookies,
            client,
            person_id,
            relogged: false,
        })
    }

    pub fn config_dir(&self) -> &std::path::Path {
        self.store.config_dir()
    }

    /// 业务 GET，返回响应文本
    pub async fn get(&mut self, path: &str) -> Result<String> {
        self.send(false, path, &[], Body::Empty).await
    }

    /// 业务 POST（参数放查询串，与站点页面一致），返回响应文本
    pub async fn post(
        &mut self,
        path: &str,
        query: &[(&'static str, String)],
        body: Body<'_>,
    ) -> Result<String> {
        self.send(true, path, query, body).await
    }

    async fn send(
        &mut self,
        post: bool,
        path: &str,
        query: &[(&'static str, String)],
        body: Body<'_>,
    ) -> Result<String> {
        loop {
            let url = format!("{}{path}", self.svc.origin);
            let mut req = if post {
                self.client.post(&url)
            } else {
                self.client.get(&url)
            }
            .query(query);
            req = match &body {
                Body::Empty if post => req
                    .header("content-type", "application/json; charset=UTF-8")
                    .body(String::new()),
                Body::Empty => req,
                Body::Json(v) => req.json(v),
                Body::Multipart(fields) => {
                    let mut form = Form::new();
                    for (k, v) in fields.iter() {
                        form = form.text(*k, v.clone());
                    }
                    req.multipart(form)
                }
            };
            let resp = req
                .send()
                .await
                .map_err(|e| e.without_url())
                .with_context(|| format!("请求{} {path} 失败", self.svc.label))?;
            let status = resp.status();
            let location = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let text = resp
                .text()
                .await
                .map_err(|e| e.without_url())
                .context("读取响应失败")?;

            if parse::is_write(path) {
                if parse::submit_lost(status.as_u16(), &text, location.as_deref()) {
                    self.store.clear()?;
                    let cmd = format!("{} login -p", self.svc.name);
                    return Err(write_not_resent(self.svc.label, &cmd));
                }
            } else if parse::session_lost(status.as_u16(), &text) {
                if self.relogged {
                    bail!(
                        "{}拒绝了新会话，请重新运行 `{} login -p`",
                        self.svc.label,
                        self.svc.name
                    );
                }
                self.relogged = true;
                self.cookies = self.svc.relogin().await?;
                self.client = self.svc.client(self.cookies.clone())?;
                continue;
            }
            self.store.save_cookie_store(&self.cookies)?;
            if !status.is_success() {
                bail!("{}返回 HTTP {status}", self.svc.label);
            }
            return Ok(text);
        }
    }
}
