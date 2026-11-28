//! 校医院 HTTP 调用（只发往白名单里的两个源，见 `client::guard`）
//!
//! - i看牙：`POST /api/Appt/<op>?sessionKey=&uid=…`，会话失效时（读操作）自动重新登录一次再重试；
//!   写操作（预约 / 取消）从不重发，掉线就报错，让用户重新来。
//! - 报告：`JSESSIONID` + 二次验证（手机令牌 / 短信），验证通过后服务端记在会话里。

use crate::client::{campus_error, Http, DENTAL_ORIGIN, REPORTS_ORIGIN};
use crate::login;
use crate::parse::{self, DentalSession, Query};
use anyhow::{bail, Result};
use colored::Colorize;
use pkuinfo_common::replay::write_not_resent;
use pkuinfo_common::{credential, otp, session::Store};
use reqwest::Method;
use reqwest_cookie_store::CookieStoreMutex;
use serde_json::Value;
use std::io::IsTerminal;
use std::sync::Arc;

pub struct Api {
    store: Store,
    cookies: Arc<CookieStoreMutex>,
    http: Http,
    dental: Option<DentalSession>,
    reports_ready: bool,
}

impl Api {
    pub fn new() -> Result<Self> {
        let store = Store::new(login::APP_NAME)?;
        let cookies = store.load_cookie_store()?;
        let dental = store
            .load_session()?
            .and_then(|s| login::dental_from_session(&s));
        let reports_ready = login::has_reports_session(&cookies);
        let http = Http::new(cookies.clone())?;
        Ok(Self {
            store,
            cookies,
            http,
            dental,
            reports_ready,
        })
    }

    // ─── i看牙 ────────────────────────────────────────────

    /// 当前 i看牙会话；没有登录过时用静默凭据登录，再不行就提示用户
    pub async fn dental_session(&mut self) -> Result<DentalSession> {
        if let Some(d) = &self.dental {
            return Ok(d.clone());
        }
        let d = login::relogin()
            .await
            .map_err(|_| anyhow::anyhow!("未登录。请先运行 `hospital login -p`（需要校园网）"))?;
        self.dental = Some(d.clone());
        Ok(d)
    }

    /// 一次 i看牙调用，返回 `Data`。`build` 按当前会话生成查询参数
    pub async fn dental<F>(&mut self, op: &str, build: F) -> Result<Value>
    where
        F: Fn(&DentalSession) -> Result<Query>,
    {
        let mut retried = false;
        loop {
            let s = self.dental_session().await?;
            let query = build(&s)?;
            let resp = self
                .http
                .request(Method::POST, &format!("{DENTAL_ORIGIN}/api/Appt/{op}"))?
                .query(&query)
                .send()
                .await
                .map_err(|e| campus_error(e, "i看牙"))?;
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            if parse::dental_lost(status.as_u16(), &body) {
                self.dental = None;
                if parse::is_dental_write(op) {
                    self.store.clear()?;
                    self.reports_ready = false;
                    return Err(write_not_resent("i看牙", "hospital login -p"));
                }
                if retried {
                    bail!("i看牙拒绝了新会话，请重新运行 `hospital login -p`");
                }
                retried = true;
                continue;
            }
            if !status.is_success() {
                bail!("i看牙返回 HTTP {status}");
            }
            return parse::dental_data(&body);
        }
    }

    // ─── 报告 ─────────────────────────────────────────────

    async fn ensure_reports_login(&mut self) -> Result<()> {
        if !self.reports_ready {
            login::login_reports(&self.store, &self.cookies).await?;
            self.reports_ready = true;
        }
        Ok(())
    }

    async fn gate_get(&mut self) -> Result<parse::Gate> {
        let rand = format!("0.{}", chrono::Utc::now().timestamp_subsec_nanos());
        let resp = self
            .http
            .request(
                Method::GET,
                &format!("{REPORTS_ORIGIN}/hospital/ctrl/account/getCheckCodePass.do"),
            )?
            .query(&[("_rand", rand.as_str())])
            .send()
            .await
            .map_err(|e| campus_error(e, "报告系统"))?;
        let body = resp.text().await.unwrap_or_default();
        parse::parse_gate(&body)
    }

    async fn account_post(&mut self, name: &str, query: &[(&str, &str)], what: &str) -> Result<()> {
        let resp = self
            .http
            .request(
                Method::POST,
                &format!("{REPORTS_ORIGIN}/hospital/ctrl/account/{name}"),
            )?
            .query(query)
            .send()
            .await
            .map_err(|e| campus_error(e, "报告系统"))?;
        let body = resp.text().await.unwrap_or_default();
        parse::check_result(&body, what)
    }

    /// 登录报告系统并过二次验证（手机令牌自动填入，否则向用户要短信码；`code` 是用户已有的码）
    pub async fn open_reports(&mut self, code: Option<&str>) -> Result<()> {
        self.ensure_reports_login().await?;
        let gate = match self.gate_get().await {
            Ok(g) => g,
            Err(_) => {
                // 会话可能已过期：重新登录一次再查
                self.reports_ready = false;
                self.ensure_reports_login().await?;
                self.gate_get().await?
            }
        };
        if gate.pass {
            return Ok(());
        }
        if gate.otp_bind {
            // 先用自己的手机令牌，失败再问用户
            if code.is_none() {
                if let Some(auto) = otp::fresh_otp(self.store.config_dir()).await? {
                    if self
                        .account_post("validOTPCode.do", &[("otpCode", &auto)], "手机令牌验证")
                        .await
                        .is_ok()
                    {
                        println!("{} 已自动填入手机令牌", "[otp]".cyan());
                        self.save()?;
                        return Ok(());
                    }
                }
            }
            let code = match code {
                Some(c) => c.to_string(),
                None => ask_code("手机令牌 6 位动态码", false)?,
            };
            self.account_post(
                "validOTPCode.do",
                &[("otpCode", code.trim())],
                "手机令牌验证",
            )
            .await?;
        } else {
            let code = match code {
                Some(c) => c.to_string(),
                None => {
                    self.account_post("sendSMSCode.do", &[], "发送短信验证码")
                        .await?;
                    let to = gate.mobile_mask.as_deref().unwrap_or("绑定的手机");
                    println!("{} 验证码已发到 {to}", "[sms]".cyan());
                    ask_code("短信验证码", true)?
                }
            };
            self.account_post("validSMSCode.do", &[("smsCode", code.trim())], "短信验证")
                .await?;
        }
        self.save()?;
        Ok(())
    }

    fn save(&self) -> Result<()> {
        self.store.save_cookie_store(&self.cookies)
    }

    /// 报告列表（POST，查询参数）。验证门槛按调用检查时，补验证后重试一次
    pub async fn reports_post(
        &mut self,
        path: &str,
        query: &Query,
        code: Option<&str>,
    ) -> Result<Value> {
        let mut retried = false;
        loop {
            self.open_reports(code).await?;
            let resp = self
                .http
                .request(Method::POST, &format!("{REPORTS_ORIGIN}{path}"))?
                .query(query)
                .send()
                .await
                .map_err(|e| campus_error(e, "报告系统"))?;
            let status = resp.status();
            let location = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let url = resp.url().to_string();
            let body = resp.text().await.unwrap_or_default();
            let lost = parse::reports_lost(status.as_u16(), location.as_deref(), &url, &body);
            if lost || parse::gate_refused(&body) {
                if retried {
                    bail!("报告系统拒绝了请求，请重新运行 `hospital login -p`");
                }
                retried = true;
                if lost {
                    self.reports_ready = false;
                }
                continue;
            }
            if !status.is_success() {
                bail!("报告系统返回 HTTP {status}");
            }
            self.save()?;
            return parse::check_list(&body);
        }
    }

    /// 下载一份报告的 PDF 字节
    pub async fn report_download(
        &mut self,
        path: &str,
        query: &Query,
        code: Option<&str>,
    ) -> Result<Vec<u8>> {
        self.open_reports(code).await?;
        let resp = self
            .http
            .request(Method::GET, &format!("{REPORTS_ORIGIN}{path}"))?
            .query(query)
            .timeout(std::time::Duration::from_secs(60))
            .send()
            .await
            .map_err(|e| campus_error(e, "报告系统"))?;
        let status = resp.status();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| campus_error(e, "报告下载"))?;
        if !status.is_success() || !parse::is_pdf(&bytes) {
            bail!("报告没有下载成功（HTTP {status}，返回的不是 PDF）");
        }
        self.save()?;
        Ok(bytes.to_vec())
    }
}

/// 向用户要验证码：交互终端或 `PKU_SMS_CODE` 时直接问；否则报错并说明怎么继续（给 Agent 用）
fn ask_code(label: &str, sms_sent: bool) -> Result<String> {
    let has_env = std::env::var("PKU_SMS_CODE").is_ok_and(|v| !v.trim().is_empty());
    if has_env || std::io::stdin().is_terminal() {
        return credential::resolve_sms_code(&format!("请输入{label}："));
    }
    bail!(
        "需要{label}{}。拿到验证码后在原命令后加 --code <验证码> 重新运行",
        if sms_sent {
            "（短信已发出）"
        } else {
            ""
        }
    )
}
