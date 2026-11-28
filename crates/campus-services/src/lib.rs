//! 校园服务 CLI：`repair`（我要报修）和 `people`（人员查询）
//!
//! 两个服务都走信息门户跳转（IAAA app `portal2017` → `appSysRedir.do?appId=…`）再换 `JSESSIONID`，
//! 协议见 `docs/portal-services-api.md` §5、§6。`repair submit` 默认只预览，加 `--yes` 才提交；
//! 报修人学号永远取自登录会话。

mod api;
pub mod parse;
mod people;
mod repair;
mod session;

use anyhow::Result;
use clap::{Parser, Subcommand};
use pkuinfo_common::{portal::LoginMethod, qr::QrDisplayMode};

fn login_method(password: bool, username: Option<String>, open: bool) -> LoginMethod {
    if password {
        LoginMethod::Password { username }
    } else if open {
        LoginMethod::Qr(QrDisplayMode::Open)
    } else {
        LoginMethod::Qr(QrDisplayMode::Terminal)
    }
}

// ─── repair ───────────────────────────────────────────────

#[derive(Parser)]
#[command(
    name = "repair",
    about = "我要报修 — 校园环境与后勤报修平台：我的报修 / 提交报修 CLI",
    version
)]
pub struct RepairCli {
    #[command(subcommand)]
    pub command: RepairCommands,
}

#[derive(Subcommand)]
pub enum RepairCommands {
    /// 登录报修平台（IAAA → 信息门户 → wxsp）；报修需要学号，请用 -p 密码登录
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
    /// 我提交过的报修单和处理进度
    #[command(alias = "ls")]
    List {
        /// 状态过滤（页面用的值，默认 all）
        #[arg(long, default_value = "all")]
        status: String,
        /// 最多显示几条
        #[arg(short = 'n', long, default_value_t = 30)]
        limit: usize,
        /// 输出服务端原始 JSON
        #[arg(long)]
        json: bool,
    },
    /// 提交报修单（默认只预览，加 --yes 才提交；会真的通知后勤派人处理）
    Submit {
        /// 报修人手机号
        #[arg(long)]
        phone: String,
        /// 详细地址，如 理科1号楼 304 室
        #[arg(long)]
        address: String,
        /// 问题描述（最多 200 字）
        #[arg(long)]
        content: String,
        /// 备用联系电话
        #[arg(long)]
        other_phone: Option<String>,
        /// 报修人姓名（提交过一次后会记住）
        #[arg(long)]
        name: Option<String>,
        /// 确认提交
        #[arg(long)]
        yes: bool,
    },
}

pub async fn run_repair() -> Result<()> {
    let cli = RepairCli::parse();
    dispatch_repair(cli.command).await
}

pub async fn run_repair_from<I, T>(args: I) -> Result<()>
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    let cli = RepairCli::try_parse_from(args)?;
    dispatch_repair(cli.command).await
}

pub async fn dispatch_repair(command: RepairCommands) -> Result<()> {
    match command {
        RepairCommands::Login {
            password,
            username,
            open,
        } => session::REPAIR
            .login(&login_method(password, username, open))
            .await
            .map(|_| ()),
        RepairCommands::Status => session::REPAIR.status(),
        RepairCommands::Logout => session::REPAIR.logout(),
        RepairCommands::List {
            status,
            limit,
            json,
        } => repair::cmd_list(&status, limit, json).await,
        RepairCommands::Submit {
            phone,
            address,
            content,
            other_phone,
            name,
            yes,
        } => {
            repair::cmd_submit(repair::SubmitArgs {
                phone: &phone,
                other_phone: other_phone.as_deref().unwrap_or_default(),
                address: &address,
                content: &content,
                name: name.as_deref(),
                yes,
            })
            .await
        }
    }
}

// ─── people ───────────────────────────────────────────────

#[derive(Parser)]
#[command(
    name = "people",
    about = "人员查询 — 按姓名或单位查在校人员 CLI",
    version
)]
pub struct PeopleCli {
    #[command(subcommand)]
    pub command: PeopleCommands,
}

#[derive(Subcommand)]
pub enum PeopleCommands {
    /// 登录人员查询（IAAA → 信息门户 → publicQuery）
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
    /// 按姓名和/或单位查人（学生账号只能看到姓名、单位、类别）
    #[command(alias = "find")]
    Search {
        /// 姓名（或其中一部分）
        name: Option<String>,
        /// 单位，如 物理学院（全名、简称或名字里的一部分）
        #[arg(short, long)]
        unit: Option<String>,
        /// 类别：在职 / 离退 / 博士后 / 劳动合同制 / 本专科学生 / 硕士生 / 博士生
        #[arg(short, long)]
        category: Option<String>,
        /// 最多显示几人
        #[arg(short = 'n', long, default_value_t = 30)]
        limit: usize,
    },
    /// 单位列表（可按名字过滤）
    Units {
        /// 名字里包含的文字
        filter: Option<String>,
    },
}

pub async fn run_people() -> Result<()> {
    let cli = PeopleCli::parse();
    dispatch_people(cli.command).await
}

pub async fn run_people_from<I, T>(args: I) -> Result<()>
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    let cli = PeopleCli::try_parse_from(args)?;
    dispatch_people(cli.command).await
}

pub async fn dispatch_people(command: PeopleCommands) -> Result<()> {
    match command {
        PeopleCommands::Login {
            password,
            username,
            open,
        } => session::PEOPLE
            .login(&login_method(password, username, open))
            .await
            .map(|_| ()),
        PeopleCommands::Status => session::PEOPLE.status(),
        PeopleCommands::Logout => session::PEOPLE.logout(),
        PeopleCommands::Search {
            name,
            unit,
            category,
            limit,
        } => people::cmd_search(name.as_deref(), unit.as_deref(), category.as_deref(), limit).await,
        PeopleCommands::Units { filter } => people::cmd_units(filter.as_deref()).await,
    }
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
