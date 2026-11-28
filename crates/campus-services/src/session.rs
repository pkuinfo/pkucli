//! 报修（wxsp）与人员查询（portal publicQuery）共用的登录与会话
//!
//! 两者都是：IAAA（`portal2017`）→ 门户 `appSysRedir.do?appId=…` → 一次性 token 的 `ssoLogin.do` 回调
//! → 302 + `JSESSIONID`。门户给的是 `http://` 地址，这里直接升级成 `https://`。

use anyhow::{anyhow, bail, Result};
use colored::Colorize;
use cookie_store::CookieStore;
use pkuinfo_common::{
    portal::{self, LoginMethod},
    session::{Session, Store},
};
use reqwest::header::{HeaderMap, HeaderValue};
use reqwest_cookie_store::CookieStoreMutex;
use std::sync::Arc;

pub struct Service {
    /// 配置目录名（`~/.config/info/<name>/`）和命令名
    pub name: &'static str,
    /// 显示名
    pub label: &'static str,
    /// 门户 appId
    pub app_id: &'static str,
    /// 门户跳转的额外参数
    pub extra: &'static [(&'static str, &'static str)],
    pub host: &'static str,
    pub origin: &'static str,
    pub referer: &'static str,
}

pub const REPAIR: Service = Service {
    name: "repair",
    label: "我要报修",
    app_id: "bxsp",
    extra: &[],
    host: "wxsp.pku.edu.cn",
    origin: "https://wxsp.pku.edu.cn",
    referer: "https://wxsp.pku.edu.cn/bxsp2020/",
};

pub const PEOPLE: Service = Service {
    name: "people",
    label: "人员查询",
    app_id: "portalPublicQuery",
    extra: &[("p1", "personQuery")],
    host: "portal.pku.edu.cn",
    origin: "https://portal.pku.edu.cn",
    referer: "https://portal.pku.edu.cn/publicQuery/",
};

const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/147.0.0.0 Safari/537.36";
const SESSION_COOKIE: &str = "JSESSIONID";

impl Service {
    /// 带持久 cookie jar 的客户端，不自动跟随重定向（重定向意味着会话失效）
    pub fn client(&self, cookies: Arc<CookieStoreMutex>) -> Result<reqwest::Client> {
        let mut headers = HeaderMap::new();
        headers.insert(
            "accept",
            HeaderValue::from_static("application/json, text/plain, */*"),
        );
        headers.insert(
            "accept-language",
            HeaderValue::from_static("zh-CN,zh;q=0.9"),
        );
        headers.insert("origin", HeaderValue::from_str(self.origin)?);
        headers.insert("referer", HeaderValue::from_str(self.referer)?);
        // 校内服务直连，不走代理
        let builder = reqwest::Client::builder()
            .user_agent(UA)
            .cookie_provider(cookies)
            .default_headers(headers)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(std::time::Duration::from_secs(30));
        Ok(pkuinfo_common::tls::apply_extra_roots(builder)?.build()?)
    }

    pub fn has_session(&self, cookies: &CookieStoreMutex) -> bool {
        cookies
            .lock()
            .map(|s| {
                s.iter_any()
                    .any(|c| c.name() == SESSION_COOKIE && !c.value().is_empty())
            })
            .unwrap_or(false)
    }

    /// 登录并保存会话；返回新的 cookie jar
    pub async fn login(&self, method: &LoginMethod) -> Result<Arc<CookieStoreMutex>> {
        let store = Store::new(self.name)?;
        let (location, login) =
            portal::login_and_redirect(store.config_dir(), method, self.app_id, self.extra).await?;

        println!("{} 完成{}登录...", "[+]".green(), self.label);
        let cookies = Arc::new(CookieStoreMutex::new(CookieStore::default()));
        let http = self.client(cookies.clone())?;
        let hop = portal::follow_hops(&http, &location, &[self.host], 10).await?;
        if hop.status.as_u16() >= 400 {
            bail!("{}登录失败：HTTP {}", self.label, hop.status);
        }
        if !self.has_session(&cookies) {
            bail!("{}登录后没有拿到 {SESSION_COOKIE}", self.label);
        }

        let mut session = Session::new(String::new());
        if !login.username.is_empty() {
            session.uid = Some(login.username.clone());
        }
        store.save_session(&session)?;
        store.save_cookie_store(&cookies)?;

        println!("{} {}登录成功！", "[done]".green().bold(), self.label);
        Ok(cookies)
    }

    /// 读取已保存的会话 → (Store, cookie jar, 学号)
    pub fn load(&self) -> Result<(Store, Arc<CookieStoreMutex>, Option<String>)> {
        let store = Store::new(self.name)?;
        let session = store
            .load_session()?
            .ok_or_else(|| anyhow!("未登录。请先运行 `{} login -p`", self.name))?;
        let cookies = store.load_cookie_store()?;
        Ok((store, cookies, session.uid.filter(|u| !u.is_empty())))
    }

    /// 会话失效时用 keyring / 环境变量里的凭据重新登录一次
    pub async fn relogin(&self) -> Result<Arc<CookieStoreMutex>> {
        if !portal::silent_credentials_available() {
            bail!(
                "{}会话已失效，请重新运行 `{} login -p`",
                self.label,
                self.name
            );
        }
        println!("{} 会话已失效，自动重新登录...", "[auth]".cyan());
        self.login(&LoginMethod::Silent).await
    }

    pub fn status(&self) -> Result<()> {
        let store = Store::new(self.name)?;
        match store.load_session()? {
            Some(s) => {
                let live = store
                    .load_cookie_store()
                    .map(|c| self.has_session(&c))
                    .unwrap_or(false);
                if live {
                    println!("{} 已登录（会话是否仍有效在下次调用时确认）", "●".green());
                } else {
                    println!(
                        "{} 会话 cookie 缺失（下次调用会自动重新登录）",
                        "●".yellow()
                    );
                }
                println!(
                    "  创建时间 = {}",
                    s.created_at.format("%Y-%m-%d %H:%M:%S UTC")
                );
                if let Some(uid) = &s.uid {
                    println!("  学号     = {uid}");
                }
                println!("  配置目录 = {}", store.config_dir().display());
            }
            None => println!("{} 未登录。运行 `{} login -p` 开始。", "○".red(), self.name),
        }
        Ok(())
    }

    pub fn logout(&self) -> Result<()> {
        let store = Store::new(self.name)?;
        store.clear()?;
        println!("{} 已清除本地会话", "✓".green());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn services_are_https_and_distinct() {
        for s in [&REPAIR, &PEOPLE] {
            assert!(s.origin.starts_with("https://"));
            assert!(s.origin.ends_with(s.host));
            assert!(s.referer.starts_with(s.origin));
        }
        assert_ne!(REPAIR.name, PEOPLE.name);
    }

    #[test]
    fn empty_jar_has_no_session() {
        let jar = CookieStoreMutex::new(CookieStore::default());
        assert!(!REPAIR.has_session(&jar));
    }
}
