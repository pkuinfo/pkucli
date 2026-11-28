//! 饭小北（rec.pku.edu.cn）CLI：北大食堂今日菜单、推荐、人流、营业时间、月度榜单、收藏与评分
//!
//! 登录走信息门户跳转（IAAA app `portal2017` → `appSysRedir.do?appId=recpku`）。
//! 协议见 `docs/portal-apps-api.md`。收藏 / 评分默认只预览，加 `--yes` 才写入。

mod api;
mod client;
pub mod commands;
mod display;
pub mod login;
pub mod parse;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};
use pkuinfo_common::{portal::LoginMethod, qr::QrDisplayMode};

#[derive(Parser)]
#[command(
    name = "fanxb",
    about = "饭小北 — 北大食堂菜单 / 推荐 / 人流 / 评分 CLI",
    version
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Meal {
    Breakfast,
    Lunch,
    Dinner,
}

impl Meal {
    fn as_str(self) -> &'static str {
        match self {
            Meal::Breakfast => "breakfast",
            Meal::Lunch => "lunch",
            Meal::Dinner => "dinner",
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Sort {
    /// 按评分
    Rating,
    /// 按收藏数
    Favorites,
}

impl Sort {
    fn as_str(self) -> &'static str {
        match self {
            Sort::Rating => "rating",
            Sort::Favorites => "favorites",
        }
    }
}

#[derive(Subcommand)]
pub enum Commands {
    /// 登录饭小北（IAAA → 信息门户 → 饭小北）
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

    /// 今日菜单（可按关键词、餐次、食堂、十佳筛选）
    #[command(alias = "m")]
    Menu {
        /// 关键词，例如 牛肉、面
        #[arg(short, long)]
        query: Option<String>,
        /// 餐次
        #[arg(long, value_enum)]
        meal: Option<Meal>,
        /// 食堂名（如 农园一层、学一；可写部分名字）
        #[arg(short, long)]
        canteen: Option<String>,
        /// 只看十佳菜肴
        #[arg(long)]
        honored: bool,
        /// 排序（默认：近 & 推荐优先）
        #[arg(long, value_enum)]
        sort: Option<Sort>,
        /// 显示条数
        #[arg(short = 'n', long, default_value_t = 20)]
        limit: u32,
        /// 跳过前 N 条（翻页）
        #[arg(long, default_value_t = 0)]
        offset: u32,
        /// 日期 YYYY-MM-DD（默认今天，北京时间）
        #[arg(long)]
        date: Option<String>,
    },
    /// 当前这一餐的「今日推荐」
    #[command(alias = "rec")]
    Recommend {
        /// 换一批：排除这些菜品 key（逗号分隔）
        #[arg(long, value_delimiter = ',')]
        exclude: Vec<String>,
    },
    /// 食堂列表：人流（空闲/适中/拥挤）、是否营业、开餐时间
    Canteens {
        /// 按名字过滤
        query: Option<String>,
        /// 只看现在营业的
        #[arg(long)]
        open: bool,
    },
    /// 一道菜的详情（评分分布、口味、营养标签）
    Dish {
        /// 菜品 key（菜单里每道菜最后的那串）
        recipe_key: String,
    },
    /// 月度好评榜
    Top {
        /// 月份 YYYY-MM（默认本月）
        #[arg(long)]
        month: Option<String>,
    },
    /// 我的收藏
    #[command(alias = "favs")]
    Favorites,
    /// 收藏 / 取消收藏（默认只预览，加 --yes 才写入）
    Fav {
        #[command(subcommand)]
        action: FavAction,
    },
    /// 给一道菜评分 1–5（默认只预览，加 --yes 才写入）
    Rate {
        /// 菜品 key
        recipe_key: String,
        /// 评分 1–5
        rating: u8,
        /// 确认写入
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
pub enum FavAction {
    /// 收藏
    Add {
        recipe_key: String,
        /// 确认写入
        #[arg(long)]
        yes: bool,
    },
    /// 取消收藏
    #[command(alias = "remove")]
    Rm {
        recipe_key: String,
        /// 确认写入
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
        Commands::Menu {
            query,
            meal,
            canteen,
            honored,
            sort,
            limit,
            offset,
            date,
        } => {
            commands::cmd_menu(commands::MenuArgs {
                query: query.as_deref(),
                meal: meal.map(Meal::as_str),
                canteen: canteen.as_deref(),
                honored,
                sort: sort.map(Sort::as_str),
                limit,
                offset,
                date: date.as_deref(),
            })
            .await
        }
        Commands::Recommend { exclude } => commands::cmd_recommend(&exclude).await,
        Commands::Canteens { query, open } => commands::cmd_canteens(query.as_deref(), open).await,
        Commands::Dish { recipe_key } => commands::cmd_dish(&recipe_key).await,
        Commands::Top { month } => commands::cmd_top(month.as_deref()).await,
        Commands::Favorites => commands::cmd_favorites().await,
        Commands::Fav { action } => match action {
            FavAction::Add { recipe_key, yes } => commands::cmd_fav(true, &recipe_key, yes).await,
            FavAction::Rm { recipe_key, yes } => commands::cmd_fav(false, &recipe_key, yes).await,
        },
        Commands::Rate {
            recipe_key,
            rating,
            yes,
        } => commands::cmd_rate(&recipe_key, rating, yes).await,
    }
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
