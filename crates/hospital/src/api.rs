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
    /// 用户用 `--sms` 同意发一次短信
    sms_flag: bool,
    /// 本次运行里已经发过短信，或已用掉一个短信码；之后不再自动发
    sms_spent: bool,
}

/// 短信二次验证要不要发、怎么发（纯函数，便于测试）
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum SmsDecision {
    /// 用户已用 `--sms` 明确同意，且本次运行还没发过：直接发
    Send,
    /// 交互终端：先问用户，同意才发
    Ask,
    /// 非交互：不发，报错让用户加 `--sms` 重跑
    Refuse,
}

/// `sms_flag`：命令行 `--sms`；`interactive`：stdin 是终端；`already_spent`：本次运行已发过短信 / 用过短信码
/// （会话掉线后重新验证）。已经发过的情况下 `--sms` 不再算数，必须重新问用户。
pub fn sms_decision(sms_flag: bool, interactive: bool, already_spent: bool) -> SmsDecision {
    if sms_flag && !already_spent {
        SmsDecision::Send
    } else if interactive {
        SmsDecision::Ask
    } else {
        SmsDecision::Refuse
    }
}

/// 用户对「是否发送短信」的回答；只有明确的 y / yes / 是 才算同意，空回车是否
pub fn parse_yes(answer: &str) -> bool {
    matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes" | "是" | "好"
    )
}

/// 非交互且没有 `--sms` 时的报错
fn sms_refused_message(already_spent: bool) -> String {
    if already_spent {
        "报告会话已失效，需要重新验证；为避免重复打扰，不会自动再发短信。\
         请重新运行并加 --sms 发送短信验证码，收到后再加 --code <验证码> 运行"
            .to_string()
    } else {
        "需要短信验证码，但不会自动发送短信。请在原命令后加 --sms 发送一条短信验证码到你的手机，\
         收到后再加 --code <验证码> 重新运行（不加 --sms，只带 --code，则不会发送短信）"
            .to_string()
    }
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
            sms_flag: false,
            sms_spent: false,
        })
    }

    /// 用户是否用 `--sms` 同意发送一次短信验证码（默认不发）
    pub fn with_sms(mut self, sms: bool) -> Self {
        self.sms_flag = sms;
        self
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
            // 已经用掉过的码不再复用；用户给的码、环境变量里的码都不会触发发送
            let given = if self.sms_spent {
                None
            } else {
                code.map(str::to_string).or_else(env_code)
            };
            let code = match given {
                Some(c) => c,
                None => {
                    let interactive = std::io::stdin().is_terminal();
                    match sms_decision(self.sms_flag, interactive, self.sms_spent) {
                        SmsDecision::Send => {}
                        SmsDecision::Ask => {
                            if !confirm_send_sms()? {
                                bail!(
                                    "已取消，没有发送短信。拿到验证码后加 --code <验证码> 重新运行"
                                );
                            }
                        }
                        SmsDecision::Refuse => bail!("{}", sms_refused_message(self.sms_spent)),
                    }
                    // 先记下「已发」：发出后即使后面失败，同一次运行里也不会再自动发
                    self.sms_spent = true;
                    self.account_post("sendSMSCode.do", &[], "发送短信验证码")
                        .await?;
                    let to = gate.mobile_mask.as_deref().unwrap_or("绑定的手机");
                    println!("{} 验证码已发到 {to}", "[sms]".cyan());
                    ask_code("短信验证码", true)?
                }
            };
            self.sms_spent = true;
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

fn env_code() -> Option<String> {
    std::env::var("PKU_SMS_CODE")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// 交互终端里问用户是否发送短信，默认不发
fn confirm_send_sms() -> Result<bool> {
    use std::io::Write;
    print!("需要短信验证码，是否发送到你的手机？[y/N] ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(parse_yes(&line))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sms_never_sent_without_consent() {
        assert_eq!(sms_decision(false, false, false), SmsDecision::Refuse);
        assert_eq!(sms_decision(false, true, false), SmsDecision::Ask);
        assert_eq!(sms_decision(true, false, false), SmsDecision::Send);
        assert_eq!(sms_decision(true, true, false), SmsDecision::Send);
    }

    #[test]
    fn session_drop_after_sms_never_resends_silently() {
        assert_eq!(sms_decision(true, false, true), SmsDecision::Refuse);
        assert_eq!(sms_decision(true, true, true), SmsDecision::Ask);
        assert_eq!(sms_decision(false, false, true), SmsDecision::Refuse);
        assert_eq!(sms_decision(false, true, true), SmsDecision::Ask);
    }

    #[test]
    fn only_explicit_yes_consents() {
        for y in ["y", "Y", "yes", " YES \n", "是"] {
            assert!(parse_yes(y), "{y:?}");
        }
        for n in ["", "\n", "n", "no", "ok", "yy"] {
            assert!(!parse_yes(n), "{n:?}");
        }
    }

    #[test]
    fn refusal_message_points_to_sms_flag() {
        assert!(sms_refused_message(false).contains("--sms"));
        assert!(sms_refused_message(false).contains("--code"));
        assert!(sms_refused_message(true).contains("--sms"));
    }
}
