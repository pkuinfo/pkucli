//! 学生信息服务（simso.pku.edu.cn）CLI：访客预约、出入校状态、四六级成绩
//!
//! 登录走信息门户跳转（IAAA app `portal2017` → `appSysRedir.do?appId=simso-biz&p1=…`），
//! 再用一次性 token 换 `SESSION` cookie 和 sid。协议见 `docs/portal-services-api.md` §2。
//! 访客预约的 add / submit / cancel 默认只预览，加 `--yes` 才真的写入。提交访客申请需要二次验证：
//! 绑定了手机令牌就自动填入，否则向用户要短信验证码。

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
    name = "simso",
    about = "学生信息服务 — 访客预约 / 出入校 / 四六级成绩 CLI",
    version
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub enum Commands {
    /// 登录学生信息服务（IAAA → 信息门户 → simso）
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

    /// 燕园访客预约
    #[command(alias = "v")]
    Visitor {
        #[command(subcommand)]
        action: VisitorAction,
    },
    /// 出入校：能通行的校区、能否申请、申请记录（申请要填表上传，在网页里做）
    Entry,
    /// 四六级成绩
    Cet,
}

#[derive(Subcommand)]
pub enum VisitorAction {
    /// 可约的日期、校门、时间、规则，最近的访客和我的联系方式
    Form,
    /// 我的访客预约记录和审核状态
    #[command(alias = "ls")]
    List {
        /// 显示条数
        #[arg(short = 'n', long, default_value_t = 20)]
        limit: u32,
    },
    /// 预约访客：保存并提交审核（默认只预览，加 --yes 才提交；提交需要二次验证）
    Add {
        /// 入校日期 YYYY-MM-DD（见 `visitor form`）
        #[arg(long)]
        date: String,
        /// 入校时间 HH:mm（30 分钟一档）
        #[arg(long)]
        time: String,
        /// 入校校门（见 `visitor form`）
        #[arg(long)]
        gate: String,
        /// 事由（1–100 字，如实填写）
        #[arg(long)]
        reason: String,
        /// 访客姓名
        #[arg(long)]
        name: String,
        /// 访客手机号（11 位）
        #[arg(long)]
        phone: String,
        /// 访客证件号（6–18 位字母数字）；最近访客里有同名同手机号的可省略
        #[arg(long)]
        id_number: Option<String>,
        /// 我的手机号（默认取已保存的第一个联系方式）
        #[arg(long)]
        my_phone: Option<String>,
        /// 已有的二次验证码（手机令牌或短信），省略则自动 / 交互获取
        #[arg(long)]
        code: Option<String>,
        /// 确认提交
        #[arg(long)]
        yes: bool,
    },
    /// 提交一份已保存的访客申请（默认只预览，加 --yes 才提交）
    Submit {
        /// 申请编号（`visitor list` 里的编号）
        sqxxid: String,
        /// 二次验证码（手机令牌或短信）
        #[arg(long)]
        code: Option<String>,
        /// 确认提交
        #[arg(long)]
        yes: bool,
    },
    /// 取消一条已提交、未审核的访客预约（默认只预览，加 --yes 才取消）
    Cancel {
        /// 申请编号
        sqxxid: String,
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
        Commands::Entry => commands::cmd_entry().await,
        Commands::Cet => commands::cmd_cet().await,
        Commands::Visitor { action } => match action {
            VisitorAction::Form => commands::cmd_form().await,
            VisitorAction::List { limit } => commands::cmd_list(limit).await,
            VisitorAction::Add {
                date,
                time,
                gate,
                reason,
                name,
                phone,
                id_number,
                my_phone,
                code,
                yes,
            } => {
                commands::cmd_add(commands::AddArgs {
                    date: &date,
                    time: &time,
                    gate: &gate,
                    reason: &reason,
                    name: &name,
                    phone: &phone,
                    id_number: id_number.as_deref(),
                    my_phone: my_phone.as_deref(),
                    code: code.as_deref(),
                    yes,
                })
                .await
            }
            VisitorAction::Submit { sqxxid, code, yes } => {
                commands::cmd_submit(&sqxxid, code.as_deref(), yes).await
            }
            VisitorAction::Cancel { sqxxid, yes } => commands::cmd_cancel(&sqxxid, yes).await,
        },
    }
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
