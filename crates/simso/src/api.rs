//! simso HTTP 调用（`/ssapi/<path>?sid=&_sk=`）
//!
//! 会话失效（errorCode 2/3/5 或 HTTP 401）时：读操作用 keyring / 环境变量里的凭据自动重新登录一次
//! 再重试；写操作（保存 / 发验证码 / 提交 / 取消）从不重发，清掉会话后让用户重新登录再运行。
//! sid 和学号只在内存里拼进查询参数，不会打印（网络错误里的 URL 也去掉）。

use crate::client::{self, BASE};
use crate::login;
use crate::parse;
use anyhow::{bail, Context, Result};
use pkuinfo_common::replay::write_not_resent;
use pkuinfo_common::session::Store;
use reqwest::Method;
use reqwest_cookie_store::CookieStoreMutex;
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;

pub struct Api {
    store: Store,
    cookies: Arc<CookieStoreMutex>,
    client: reqwest::Client,
    sid: String,
    xh: String,
    relogged: bool,
}

impl Api {
    pub async fn new() -> Result<Self> {
        let (store, cookies, sid, xh) = login::load()?;
        let client = client::build(cookies.clone())?;
        Ok(Self {
            store,
            cookies,
            client,
            sid,
            xh,
            relogged: false,
        })
    }

    /// OTP 配置所在目录
    pub fn config_dir(&self) -> &Path {
        self.store.config_dir()
    }

    /// 业务 GET（`path` 不含 `/ssapi`）；成功返回整个 JSON
    pub async fn get(&mut self, path: &str, query: &[(&str, &str)]) -> Result<Value> {
        self.send(Method::GET, path, query, None).await
    }

    pub async fn post_json(&mut self, path: &str, body: &Value) -> Result<Value> {
        self.send(Method::POST, path, &[], Some(body)).await
    }

    async fn send(
        &mut self,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<&Value>,
    ) -> Result<Value> {
        loop {
            let mut req = self
                .client
                .request(method.clone(), format!("{BASE}/ssapi{path}"))
                .query(&[("sid", self.sid.as_str()), ("_sk", self.xh.as_str())])
                .query(query);
            if let Some(b) = body {
                req = req.json(b);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| e.without_url())
                .with_context(|| format!("请求学生信息服务 {path} 失败"))?;
            let status = resp.status();
            let text = resp
                .text()
                .await
                .map_err(|e| e.without_url())
                .context("读取学生信息服务响应失败")?;

            if parse::session_lost(status.as_u16(), &text) {
                if parse::is_write(&method, path) {
                    self.store.clear()?;
                    return Err(write_not_resent("学生信息服务", "simso login -p"));
                }
                if self.relogged {
                    bail!("学生信息服务拒绝了新会话，请重新运行 `simso login -p`");
                }
                self.relogged = true;
                let (cookies, sid, xh) = login::relogin().await?;
                self.client = client::build(cookies.clone())?;
                self.cookies = cookies;
                self.sid = sid;
                self.xh = xh;
                continue;
            }
            self.store.save_cookie_store(&self.cookies)?;

            if !status.is_success() {
                bail!("学生信息服务返回 HTTP {status}");
            }
            return parse::envelope(&text);
        }
    }
}
