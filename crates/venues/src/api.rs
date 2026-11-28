//! 智慧场馆 HTTP 调用（`/venue-server/*`，每个请求都签名）
//!
//! 签名头：`app-key`、`timestamp`（毫秒）、`sign`（见 `parse::sign`）。GET 先加
//! `nocache=<timestamp>` 再签名；POST 用表单。登录后每个请求带 `cgAuthorization`。
//! 登录失效时自动重新登录一次再重试。

use crate::client::{self, API_BASE};
use crate::login;
use crate::parse::{self, Envelope};
use anyhow::{bail, Context, Result};
use reqwest::Method;
use serde_json::{Map, Value};

/// 发一个签名请求，返回 (HTTP 状态码, 响应正文)
pub async fn signed(
    client: &reqwest::Client,
    method: Method,
    path: &str,
    mut data: Map<String, Value>,
    headers: &[(&str, &str)],
) -> Result<(u16, String)> {
    let ts = chrono::Utc::now().timestamp_millis();
    if method == Method::GET {
        data.insert("nocache".into(), Value::from(ts));
    }
    let sign = parse::sign(ts, path, &data);
    let pairs = parse::form_pairs(&data);
    let url = format!("{API_BASE}{path}");
    let mut req = if method == Method::GET {
        client.get(&url).query(&pairs)
    } else {
        client.request(method, &url).form(&pairs)
    };
    req = req
        .header("app-key", parse::APP_KEY)
        .header("timestamp", ts.to_string())
        .header("sign", sign);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let resp = req
        .send()
        .await
        .with_context(|| format!("请求智慧场馆 {path} 失败"))?;
    let status = resp.status().as_u16();
    let body = resp.text().await.context("读取智慧场馆响应失败")?;
    Ok((status, body))
}

pub struct Api {
    token: String,
    client: reqwest::Client,
    relogged: bool,
}

impl Api {
    pub async fn new() -> Result<Self> {
        let token = login::load_token().await?;
        let client = client::build(std::sync::Arc::default())?;
        Ok(Self {
            token,
            client,
            relogged: false,
        })
    }

    pub async fn get(&mut self, path: &str, query: &[(&str, &str)]) -> Result<Value> {
        let data = query
            .iter()
            .map(|(k, v)| (k.to_string(), Value::from(*v)))
            .collect();
        self.call(Method::GET, path, data).await
    }

    async fn call(
        &mut self,
        method: Method,
        path: &str,
        data: Map<String, Value>,
    ) -> Result<Value> {
        loop {
            let (status, body) = signed(
                &self.client,
                method.clone(),
                path,
                data.clone(),
                &[("cgAuthorization", self.token.as_str())],
            )
            .await?;
            match parse::check_envelope(status, &body) {
                Envelope::Ok(v) => return Ok(v),
                Envelope::Unauthorized(why) => {
                    if self.relogged {
                        bail!("智慧场馆拒绝了新会话（{why}），请重新运行 `venues login -p`");
                    }
                    self.relogged = true;
                    self.token = login::relogin().await?;
                }
                Envelope::Error(msg) => bail!("智慧场馆：{msg}"),
            }
        }
    }
}
