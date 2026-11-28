//! 智慧场馆（epe.pku.edu.cn）CLI：北大体育场馆实时人流、可预约场地、空闲时段、我的预约、通知
//!
//! 登录：IAAA（app `ty`）→ `ggtypt/dologin` → `sso_pku_token` → `venue-server/api/login`
//! → `roleLogin`（学生）。每个请求都带 md5 签名（见 `parse::sign`）。协议见
//! `docs/portal-apps-api.md`。
//!
//! 只读：提交预约要点选验证码，CLI 不代办，只给出空闲情况和网页预约地址。

mod api;
mod client;
pub mod commands;
pub mod login;
pub mod parse;

use anyhow::Result;
use clap::{Parser, Subcommand};
use pkuinfo_common::{portal::LoginMethod, qr::QrDisplayMode};

#[derive(Parser)]
#[command(
    name = "venues",
    about = "智慧场馆 — 北大体育场馆人流 / 空闲场地 / 我的预约 CLI（只读）",
    version
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub enum Commands {
    /// 登录智慧场馆（IAAA 统一身份认证）
    Login {
        /// 使用用户名密码登录（默认扫码）
        #[arg(short, long)]
        password: bool,
        /// 学号/职工号
        #[arg(short, long)]
        username: Option<String>,
        /// 用系统图片查看器打开二维码
        #[arg(long)]
        open: bool,
    },
    /// 查看当前登录状态
    Status,
    /// 退出登录
    Logout,

    /// 各场馆实时在场人数（健身房、游泳馆等）
    Crowd,
    /// 运动项目和可在线预约的场地（含场地 id）
    Sports {
        /// 只看某个项目，如 羽毛球、网球（或项目 id）
        sport: Option<String>,
    },
    /// 某个场地某天各片场地、各时段的空闲情况
    #[command(alias = "free")]
    Slots {
        /// 场地 id 或名字（如 60、羽毛球场、五四 羽毛球）
        site: String,
        /// 日期 YYYY-MM-DD（默认今天，北京时间；可查今天起 4 天）
        #[arg(long)]
        date: Option<String>,
    },
    /// 我的预约订单
    #[command(alias = "mine")]
    Orders {
        /// 页码（从 1 开始）
        #[arg(long, default_value_t = 1)]
        page: u32,
        /// 每页条数
        #[arg(short = 'n', long, default_value_t = 20)]
        size: u32,
    },
    /// 场馆通知公告（开放时间调整等）
    Notices {
        /// 条数
        #[arg(short = 'n', long, default_value_t = 6)]
        limit: usize,
        /// 显示正文
        #[arg(long)]
        full: bool,
    },
    /// 输出某个场地的网页预约地址（预约由用户在浏览器完成）
    Open {
        /// 场地 id 或名字
        site: String,
    },
}

pub async fn run() -> Result<()> {
    let cli = Cli::parse();
    dispatch(cli.command).await
}

pub async fn run_from<I, T>(args: I) -> Result<()>
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    let cli = Cli::try_parse_from(args)?;
    dispatch(cli.command).await
}

pub async fn dispatch(command: Commands) -> Result<()> {
    match command {
        Commands::Login {
            password,
            username,
            open,
        } => {
            let method = if password {
                LoginMethod::Password { username }
            } else if open {
                LoginMethod::Qr(QrDisplayMode::Open)
            } else {
                LoginMethod::Qr(QrDisplayMode::Terminal)
            };
            login::login(&method).await.map(|_| ())
        }
        Commands::Status => login::status(),
        Commands::Logout => login::logout(),
        Commands::Crowd => commands::cmd_crowd().await,
        Commands::Sports { sport } => commands::cmd_sports(sport.as_deref()).await,
        Commands::Slots { site, date } => commands::cmd_slots(&site, date.as_deref()).await,
        Commands::Orders { page, size } => commands::cmd_orders(page, size).await,
        Commands::Notices { limit, full } => commands::cmd_notices(limit, full).await,
        Commands::Open { site } => commands::cmd_open(&site).await,
    }
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
