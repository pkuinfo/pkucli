//! 小北智学 HTTP 调用（`/api/*`）
//!
//! - 每个响应头里的 `x-csrf-token` 都记下来（随会话持久化），POST 时放进 `X-CSRF-Token`
//! - HTTP 401 或 `error_code 1003` = 会话失效：读操作自动重新登录一次再重试；写操作（加入 / 退出课程、
//!   提问）从不重发，清掉会话后让用户重新登录再运行

use crate::client::{self, BASE};
use crate::login;
use crate::parse::{self, Envelope};
use anyhow::{anyhow, bail, Context, Result};
use pkuinfo_common::replay::{is_write_method, write_not_resent};
use pkuinfo_common::session::{Session, Store};
use reqwest::Method;
use reqwest_cookie_store::CookieStoreMutex;
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

pub struct Api {
    store: Store,
    session: Session,
    cookies: Arc<CookieStoreMutex>,
    client: reqwest::Client,
    relogged: bool,
}

impl Api {
    pub fn new() -> Result<Self> {
        let (store, session, cookies) = login::load()?;
        let client = client::build(cookies.clone())?;
        Ok(Self {
            store,
            session,
            cookies,
            client,
            relogged: false,
        })
    }

    async fn relogin(&mut self) -> Result<()> {
        if self.relogged {
            bail!("小北智学拒绝了新会话，请重新运行 `zhixue login -p`");
        }
        self.relogged = true;
        let (session, cookies) = login::relogin().await?;
        self.session = session;
        self.cookies = cookies;
        self.client = client::build(self.cookies.clone())?;
        Ok(())
    }

    /// 写操作遇到掉线：清掉会话，不重发
    fn write_lost(&self) -> anyhow::Error {
        if let Err(e) = self.store.clear() {
            return e;
        }
        write_not_resent("小北智学", "zhixue login -p")
    }

    /// 记下新的 CSRF token 和 cookie
    fn remember(&mut self, resp: &reqwest::Response) -> Result<()> {
        if let Some(csrf) = login::csrf_from(resp) {
            if login::session_csrf(&self.session).as_deref() != Some(csrf.as_str()) {
                login::set_session_csrf(&mut self.session, &csrf);
                self.store.save_session(&self.session)?;
            }
        }
        self.store.save_cookie_store(&self.cookies)
    }

    /// POST 之前确保手里有 CSRF token（新会话没有时先发一个 GET 拿）
    async fn ensure_csrf(&mut self) -> Result<String> {
        if let Some(c) = login::session_csrf(&self.session) {
            return Ok(c);
        }
        for _ in 0..2 {
            let resp = self
                .request(&Method::GET, "/api/get_models", &[], None, None)
                .timeout(Duration::from_secs(30))
                .send()
                .await
                .context("请求小北智学 /api/get_models 失败")?;
            let status = resp.status();
            self.remember(&resp)?;
            let _ = resp.bytes().await;
            if status.as_u16() == 401 {
                self.relogin().await?;
                if let Some(c) = login::session_csrf(&self.session) {
                    return Ok(c);
                }
                continue;
            }
            break;
        }
        login::session_csrf(&self.session)
            .ok_or_else(|| anyhow!("小北智学没有返回 CSRF token，无法提交"))
    }

    fn request(
        &self,
        method: &Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<&Value>,
        csrf: Option<&str>,
    ) -> reqwest::RequestBuilder {
        let mut req = self
            .client
            .request(method.clone(), format!("{BASE}{path}"))
            .query(query);
        if let Some(c) = csrf {
            req = req.header("x-csrf-token", c);
        }
        if let Some(b) = body {
            req = req.json(b);
        }
        req
    }

    pub async fn get(&mut self, path: &str, query: &[(&str, String)]) -> Result<Value> {
        self.call(Method::GET, path, query, None).await
    }

    pub async fn post(&mut self, path: &str, body: &Value) -> Result<Value> {
        self.call(Method::POST, path, &[], Some(body)).await
    }

    async fn call(
        &mut self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<&Value>,
    ) -> Result<Value> {
        loop {
            let csrf = if method == Method::GET {
                None
            } else {
                Some(self.ensure_csrf().await?)
            };
            let resp = self
                .request(&method, path, query, body, csrf.as_deref())
                .timeout(Duration::from_secs(30))
                .send()
                .await
                .with_context(|| format!("请求小北智学 {path} 失败"))?;
            let status = resp.status();
            self.remember(&resp)?;
            let text = resp.text().await.context("读取小北智学响应失败")?;

            let v = parse::parse_json(&text).ok();
            let envelope = v.as_ref().map(parse::check_envelope);
            if status.as_u16() == 401 || envelope == Some(Envelope::SessionGone) {
                if is_write_method(&method) {
                    return Err(self.write_lost());
                }
                self.relogin().await?;
                continue;
            }
            if let Some(Envelope::Error(msg)) = envelope {
                bail!("小北智学：{msg}");
            }
            if !status.is_success() {
                bail!(
                    "小北智学返回 HTTP {status}：{}",
                    text.chars().take(200).collect::<String>()
                );
            }
            return v.ok_or_else(|| anyhow!("小北智学 {path} 的响应不是 JSON"));
        }
    }

    /// `POST /api/chat`（SSE）：返回成功的流式响应
    pub async fn chat_stream(&mut self, body: &Value) -> Result<reqwest::Response> {
        let csrf = self.ensure_csrf().await?;
        let resp = self
            .request(&Method::POST, "/api/chat", &[], Some(body), Some(&csrf))
            .header("accept", "text/event-stream")
            .timeout(Duration::from_secs(300))
            .send()
            .await
            .context("请求小北智学 /api/chat 失败")?;
        let status = resp.status();
        self.remember(&resp)?;
        if status.as_u16() == 401 {
            return Err(self.write_lost());
        }
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            let why = parse::parse_json(&text)
                .ok()
                .and_then(|v| match parse::check_envelope(&v) {
                    Envelope::Error(m) => Some(m),
                    _ => None,
                })
                .unwrap_or_else(|| text.chars().take(200).collect());
            bail!("小北智学提问失败（HTTP {status}）：{why}");
        }
        Ok(resp)
    }
}
