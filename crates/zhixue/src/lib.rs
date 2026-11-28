//! 小北智学（zx.pku.edu.cn）CLI：北大课程 AI 助教
//!
//! 基于课程资料的问答：列出我的 / 公开课程、加入 / 退出公开课程、向某门课（或通用）提问。
//! 登录走信息门户跳转（IAAA app `portal2017` → `appSysRedir.do?appId=aiassistant`）。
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
#[command(name = "zhixue", about = "小北智学 — 北大课程 AI 助教 CLI", version)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub enum Commands {
    /// 登录小北智学（IAAA → 信息门户 → 小北智学）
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

    /// 我加入的课程（加 --public 同时列出可加入的公开课程）
    #[command(alias = "ls")]
    Courses {
        /// 同时列出可加入的公开课程
        #[arg(long)]
        public: bool,
    },
    /// 加入公开课程（默认只预览，加 --yes 才加入）
    Join {
        /// 课程 id（`zhixue courses --public`）
        id: String,
        /// 确认加入
        #[arg(long)]
        yes: bool,
    },
    /// 退出课程（默认只预览，加 --yes 才退出）
    Leave {
        /// 课程 id
        id: String,
        /// 确认退出
        #[arg(long)]
        yes: bool,
    },
    /// 提问（可指定课程，用该课程的资料作答）
    Ask {
        /// 问题
        question: String,
        /// 课程 id：用这门课的知识库作答（需已加入）
        #[arg(short, long)]
        course: Option<String>,
        /// 模型（`zhixue models` 查看）
        #[arg(short, long, default_value = "DeepSeek-V4-Flash")]
        model: String,
        /// 同时显示模型的思考过程
        #[arg(long)]
        think: bool,
        /// 保留这次会话（默认答完即删除）
        #[arg(long)]
        keep: bool,
    },
    /// 可用模型
    Models,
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
        Commands::Courses { public } => commands::cmd_courses(public).await,
        Commands::Join { id, yes } => commands::cmd_join(&id, true, yes).await,
        Commands::Leave { id, yes } => commands::cmd_join(&id, false, yes).await,
        Commands::Ask {
            question,
            course,
            model,
            think,
            keep,
        } => {
            commands::cmd_ask(commands::AskArgs {
                question: &question,
                course: course.as_deref(),
                model: &model,
                think,
                keep,
            })
            .await
        }
        Commands::Models => commands::cmd_models().await,
    }
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
