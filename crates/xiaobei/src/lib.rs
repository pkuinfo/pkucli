//! 小北（xb.pku.edu.cn）CLI：向北大官方的校园知识库助手提问
//!
//! 知识库含学生手册、研究生手册、图书馆、财务部、计算中心、保卫部等 137 份文档。
//! 登录走信息门户跳转（IAAA app `portal2017` → `appSysRedir.do?appId=xiaobei`）。
//! 协议见 `docs/portal-apps-api.md`。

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
    name = "xiaobei",
    about = "小北 — 北大校园知识库问答 CLI（学生手册 / 图书馆 / 财务 / 计算中心 …）",
    version
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub enum Commands {
    /// 登录小北（IAAA → 信息门户 → 小北）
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

    /// 提问，输出 Markdown 回答和引用来源
    Ask {
        /// 问题
        question: String,
        /// 保留这次会话（默认答完即从小北历史中删除）
        #[arg(long)]
        keep: bool,
        /// 最长等待秒数
        #[arg(long, default_value_t = 120)]
        timeout: u64,
    },
    /// 列出小北的预设问题（按分类）
    Presets,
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
        Commands::Ask {
            question,
            keep,
            timeout,
        } => commands::cmd_ask(&question, keep, timeout).await,
        Commands::Presets => commands::cmd_presets().await,
    }
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
