//! 新燕园班车预约（wproc.pku.edu.cn）CLI：余座、我的预约、预约与取消
//!
//! 登录走信息门户跳转 → 网上办事大厅（process.pku.edu.cn，**只能在校园网内访问**）→ wproc。
//! 协议见 `docs/portal-services-api.md` §3。book / cancel 默认只预览，加 `--yes` 才真的预约 / 取消。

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
    name = "shuttle",
    about = "新燕园班车预约 — 余座 / 我的预约 / 预约 / 取消 CLI（需要校园网）",
    version
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub enum Commands {
    /// 登录班车预约（IAAA → 信息门户 → 网上办事大厅 → wproc；需要校园网）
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

    /// 线路列表（编号和名称，不联网）
    Routes,
    /// 每班车还剩多少座（默认今天，燕园→新燕园和新燕园→燕园）
    Seats {
        /// 线路编号，逗号分隔（`routes` 查看），默认 7,4
        #[arg(short, long, value_delimiter = ',')]
        route: Vec<u32>,
        /// 起始日期 YYYY-MM-DD（北京时间，默认今天）
        #[arg(long)]
        date: Option<String>,
        /// 连续几天
        #[arg(long, default_value_t = 1)]
        days: u32,
        /// 不显示今天已经发出的班次
        #[arg(long)]
        upcoming: bool,
    },
    /// 我的班车预约
    #[command(alias = "my")]
    Mine {
        /// 最多显示几条
        #[arg(short = 'n', long, default_value_t = 20)]
        limit: usize,
        /// 输出服务端原始 JSON
        #[arg(long)]
        json: bool,
    },
    /// 预约一班车（默认只预览，加 --yes 才预约；免费）
    Book {
        /// 线路编号（`routes` 查看）
        #[arg(short, long)]
        route: u32,
        /// 日期 YYYY-MM-DD
        #[arg(long)]
        date: String,
        /// 发车时间 HH:mm（`seats` 里的时间）
        #[arg(long)]
        time: String,
        /// 确认预约
        #[arg(long)]
        yes: bool,
    },
    /// 取消一个预约（默认只预览，加 --yes 才取消）
    Cancel {
        /// 预约编号（`mine` 里的 id）
        appointment_id: String,
        /// 只取消其中某个时段 id（默认取消该预约的全部时段）
        #[arg(long = "data-id")]
        data_id: Vec<String>,
        /// 确认取消
        #[arg(long)]
        yes: bool,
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
        Commands::Routes => {
            commands::cmd_routes();
            Ok(())
        }
        Commands::Seats {
            route,
            date,
            days,
            upcoming,
        } => commands::cmd_seats(&route, date.as_deref(), days, upcoming).await,
        Commands::Mine { limit, json } => commands::cmd_mine(limit, json).await,
        Commands::Book {
            route,
            date,
            time,
            yes,
        } => commands::cmd_book(route, &date, &time, yes).await,
        Commands::Cancel {
            appointment_id,
            data_id,
            yes,
        } => commands::cmd_cancel(&appointment_id, &data_id, yes).await,
    }
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
