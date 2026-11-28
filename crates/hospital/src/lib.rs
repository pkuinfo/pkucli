//! 校医院（222.29.72.252）CLI：i看牙口腔预约、体检/检验/检查报告
//!
//! **只能在校园网内使用，且是明文 HTTP**：所有请求只发往 `http://222.29.72.252`（80）和
//! `http://222.29.72.252:8080`（见 `client::guard` 白名单）。协议见 `docs/portal-services-api.md` §4。
//! book / cancel 默认只预览，加 `--yes` 才真的预约 / 取消。报告需要二次验证：绑定了手机令牌就自动填入，
//! 否则要短信验证码：绝不自动发短信，交互终端先问「是否发送」，非交互需 `--sms` 才发（收到后用 `--code` 传入）。

mod api;
mod client;
pub mod commands;
pub mod login;
pub mod parse;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};
use pkuinfo_common::{portal::LoginMethod, qr::QrDisplayMode};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "hospital",
    about = "校医院 — i看牙预约 / 体检检验检查报告 CLI（仅校园网）",
    version
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum ReportKind {
    /// 体检报告（按年份）
    Health,
    /// 检验报告
    Lab,
    /// 检查报告
    Exam,
}

impl ReportKind {
    fn kind(self) -> parse::Kind {
        match self {
            ReportKind::Health => parse::Kind::Health,
            ReportKind::Lab => parse::Kind::Lab,
            ReportKind::Exam => parse::Kind::Exam,
        }
    }
}

#[derive(Subcommand)]
pub enum Commands {
    /// 登录 i看牙（IAAA → 信息门户 → 校医院；需要校园网）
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

    /// i看牙：口腔科预约项目现在有没有号
    #[command(alias = "needs")]
    Departments,
    /// i看牙：某个项目的医生和余号
    Doctors {
        /// 项目编号（`departments` 里的编号）
        #[arg(long)]
        need: u64,
        /// 包含没号的医生
        #[arg(long)]
        all: bool,
    },
    /// i看牙：某位医生还能约的时间
    Slots {
        /// 项目编号
        #[arg(long)]
        need: u64,
        /// 医生编号（`doctors` 里的编号）
        #[arg(long)]
        doctor: u64,
    },
    /// i看牙：我的预约记录
    #[command(alias = "my")]
    Mine,
    /// i看牙：预约一个时段（默认只预览，加 --yes 才预约）
    Book {
        /// 项目编号
        #[arg(long)]
        need: u64,
        /// 医生编号
        #[arg(long)]
        doctor: u64,
        /// 号源（`slots` 里的号源）
        #[arg(long)]
        slot: u64,
        /// 儿童口腔（项目 29）为哪个孩子预约：1–3（`departments` 里的儿童资料）
        #[arg(long)]
        child: Option<u8>,
        /// 确认预约
        #[arg(long)]
        yes: bool,
    },
    /// i看牙：取消一个预约（默认只预览，加 --yes 才取消）
    Cancel {
        /// 预约序号（`mine` 里的预约序号）
        yyxh: u64,
        /// 确认取消
        #[arg(long)]
        yes: bool,
    },

    /// 报告列表（只显示日期和标题，不显示内容）
    Reports {
        /// 报告类型
        #[arg(long, value_enum, default_value = "health")]
        kind: ReportKind,
        /// 体检：哪一年（默认最新一年）
        #[arg(long)]
        year: Option<String>,
        /// 检验/检查：起始日期 YYYY-MM-DD（默认半年前，最早 2022-09-01）
        #[arg(long)]
        from: Option<String>,
        /// 检验/检查：结束日期 YYYY-MM-DD（默认今天）
        #[arg(long)]
        to: Option<String>,
        /// 二次验证码（手机令牌或短信），省略则自动 / 交互获取
        #[arg(long)]
        code: Option<String>,
        /// 同意发送一条短信验证码（没绑手机令牌时；不加则绝不自动发短信）
        #[arg(long)]
        sms: bool,
    },
    /// 下载一份报告的 PDF 到你指定的文件（不打印内容）
    Report {
        /// 报告类型
        #[arg(long, value_enum)]
        kind: ReportKind,
        /// 报告日期 YYYYMMDD（`reports` 里的日期）
        #[arg(long)]
        date: String,
        /// 同一天有多份时的第几份
        #[arg(long, default_value_t = 1)]
        n: usize,
        /// 体检报告所在年份（默认取日期的年份）
        #[arg(long)]
        year: Option<String>,
        /// 保存到哪个文件
        #[arg(long)]
        out: PathBuf,
        /// 文件已存在时覆盖
        #[arg(long)]
        force: bool,
        /// 二次验证码（手机令牌或短信），省略则自动 / 交互获取
        #[arg(long)]
        code: Option<String>,
        /// 同意发送一条短信验证码（没绑手机令牌时；不加则绝不自动发短信）
        #[arg(long)]
        sms: bool,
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
        Commands::Departments => commands::cmd_departments().await,
        Commands::Doctors { need, all } => commands::cmd_doctors(need, all).await,
        Commands::Slots { need, doctor } => commands::cmd_slots(need, doctor).await,
        Commands::Mine => commands::cmd_mine().await,
        Commands::Book {
            need,
            doctor,
            slot,
            child,
            yes,
        } => commands::cmd_book(need, doctor, slot, child, yes).await,
        Commands::Cancel { yyxh, yes } => commands::cmd_cancel(yyxh, yes).await,
        Commands::Reports {
            kind,
            year,
            from,
            to,
            code,
            sms,
        } => {
            commands::cmd_reports(
                kind.kind(),
                year.as_deref(),
                from.as_deref(),
                to.as_deref(),
                code.as_deref(),
                sms,
            )
            .await
        }
        Commands::Report {
            kind,
            date,
            n,
            year,
            out,
            force,
            code,
            sms,
        } => {
            commands::cmd_report(commands::ReportArgs {
                kind: kind.kind(),
                date: &date,
                year: year.as_deref(),
                n,
                out: &out,
                force,
                code: code.as_deref(),
                sms,
            })
            .await
        }
    }
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
