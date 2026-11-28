//! 子命令实现。book / cancel 默认只预览，加 `--yes` 才真的预约 / 取消。
//! 报告是医疗数据：列表只显示日期和标题，下载只写到用户指定的文件（权限 600），不会打印内容。

use crate::api::Api;
use crate::parse::{self, Kind};
use anyhow::{bail, Context, Result};
use chrono::Datelike;
use colored::Colorize;
use std::io::Write;
use std::path::Path;

fn now_beijing() -> chrono::DateTime<chrono::FixedOffset> {
    let tz = chrono::FixedOffset::east_opt(8 * 3600).expect("UTC+8");
    chrono::Utc::now().with_timezone(&tz)
}

fn today_ymd() -> String {
    now_beijing().format("%Y%m%d").to_string()
}

// ─── i看牙 ────────────────────────────────────────────────

pub async fn cmd_departments() -> Result<()> {
    let mut api = Api::new()?;
    let data = api
        .dental("GetNeeds", false, |s| Ok(parse::q_needs(s)))
        .await?;
    let me = api.dental_session().await?;
    println!("{}", "i看牙 — 口腔科预约项目".bold().cyan());
    for p in parse::parse_needs(&data) {
        let status = if p.bookable {
            p.status.green()
        } else {
            p.status.dimmed()
        };
        println!("  {:>2}  {}  [{}]", p.need, p.name, status);
        if let Some(n) = p.note {
            println!("      {}", n.dimmed());
        }
    }
    println!(
        "\n患者：{}{}",
        if me.name.is_empty() {
            "（资料里没有姓名）"
        } else {
            &me.name
        },
        if me.phone.is_empty() {
            "  （没有手机号，预约前先在 i看牙 网页的「我的」里填写）"
                .yellow()
                .to_string()
        } else {
            String::new()
        }
    );
    let kids: Vec<String> = me
        .children
        .iter()
        .enumerate()
        .filter(|(_, n)| !n.is_empty())
        .map(|(i, n)| format!("{}={n}", i + 1))
        .collect();
    if !kids.is_empty() {
        println!("儿童资料（儿童口腔用 --child）：{}", kids.join("  "));
    }
    println!("{}", parse::RULES.dimmed());
    println!("{}", "下一步：hospital doctors --need <编号>".dimmed());
    Ok(())
}

pub async fn cmd_doctors(need: u64, all: bool) -> Result<()> {
    let mut api = Api::new()?;
    let data = api
        .dental("GetDoctor", false, |s| Ok(parse::q_doctors(s, need)))
        .await?;
    let doctors = parse::parse_doctors(&data);
    println!("{} {}", "医生".bold().cyan(), parse::need_name(need));
    if let Some(n) = parse::need_note(need) {
        println!("  {}", n.dimmed());
    }
    let mut shown = 0;
    for d in doctors.iter().filter(|d| all || d.left > 0) {
        shown += 1;
        let left = if d.left > 0 {
            format!("余号 {}", d.left).green()
        } else {
            "无号".dimmed()
        };
        println!(
            "  {:>4}  {}  {}  {}{}",
            d.doctor,
            d.name.bold(),
            d.dept,
            left,
            d.fee
                .map(|f| format!("  医事服务费 {f} 元"))
                .unwrap_or_default()
        );
        if !d.profile.is_empty() {
            println!("        {}", d.profile.dimmed());
        }
    }
    if shown == 0 {
        println!(
            "  （没有有号的医生{}）",
            if all { "" } else { "，加 --all 看全部" }
        );
    }
    println!(
        "{}",
        "下一步：hospital slots --need <项目> --doctor <医生编号>".dimmed()
    );
    Ok(())
}

pub async fn cmd_slots(need: u64, doctor: u64) -> Result<()> {
    let mut api = Api::new()?;
    let data = api
        .dental("GetYyrq", false, |s| Ok(parse::q_slots(s, need, doctor)))
        .await?;
    let now = now_beijing();
    let slots = parse::parse_slots(&data, now.year(), now.month());
    println!(
        "{} {} 医生 {doctor}",
        "可约时段".bold().cyan(),
        parse::need_name(need)
    );
    if slots.is_empty() {
        println!("  （没有可约时段）");
    }
    for s in &slots {
        println!(
            "  {} {} {}  {}",
            s.date,
            s.time.bold(),
            s.weekday,
            format!("号源 {}", s.yyxh).dimmed()
        );
    }
    println!(
        "{}",
        "预约：hospital book --need <项目> --doctor <医生> --slot <号源>（时间是看诊开始时间，请准时到院）".dimmed()
    );
    Ok(())
}

pub async fn cmd_mine() -> Result<()> {
    let mut api = Api::new()?;
    let data = api
        .dental("GetApptList", false, |s| Ok(parse::q_appts(s)))
        .await?;
    let list = parse::parse_appointments(&data);
    println!("{}", "我的牙科预约".bold().cyan());
    if list.is_empty() {
        println!("  （没有预约）");
    }
    for a in &list {
        let status = if a.cancellable {
            a.status.green()
        } else {
            a.status.dimmed()
        };
        println!(
            "  {}  {}  {}  {}  [{}]  {}",
            a.time.bold(),
            a.project,
            a.doctor,
            a.patient,
            status,
            format!("预约序号 {}", a.yyxh).dimmed()
        );
    }
    println!("{}", parse::RULES.dimmed());
    Ok(())
}

pub async fn cmd_book(
    need: u64,
    doctor: u64,
    slot: u64,
    child: Option<u8>,
    yes: bool,
) -> Result<()> {
    let mut api = Api::new()?;
    // 和页面打开预约框时一样，先重读这位医生的空闲时段
    let data = api
        .dental("GetYyrq", false, |s| Ok(parse::q_slots(s, need, doctor)))
        .await?;
    let now = now_beijing();
    let slots = parse::parse_slots(&data, now.year(), now.month());
    let Some(chosen) = slots.iter().find(|s| s.yyxh == slot) else {
        bail!("这个时段已经没有号了，请用 `hospital slots` 重新看看");
    };
    let docs = api
        .dental("GetDoctor", false, |s| Ok(parse::q_doctors(s, need)))
        .await?;
    let doc_name = parse::parse_doctors(&docs)
        .into_iter()
        .find(|d| d.doctor == doctor)
        .map(|d| d.name)
        .unwrap_or_else(|| format!("医生 {doctor}"));
    // 预约参数在这里就检查（儿童口腔、手机号），预览和真正预约用同一套规则
    let me = api.dental_session().await?;
    let query = parse::q_book(&me, need, slot, child)?;
    let patient = query
        .iter()
        .find(|(k, _)| *k == "name")
        .map(|(_, v)| v.clone())
        .unwrap_or_default();

    println!("{}", "i看牙预约".bold().cyan());
    println!("  项目  {}", parse::need_name(need));
    println!("  医生  {doc_name}");
    println!(
        "  时间  {} {} {}（看诊开始时间，请准时到院）",
        chosen.date, chosen.time, chosen.weekday
    );
    println!("  患者  {patient}");
    if !yes {
        println!(
            "\n{} 这只是预览，没有预约。确认无误后加 --yes。退号需提前 4 小时，爽约将暂停一个月的网上预约",
            "[预览]".yellow()
        );
        return Ok(());
    }
    api.dental("Upload", true, |s| parse::q_book(s, need, slot, child))
        .await?;
    println!(
        "{} 已预约。费用在医院支付；用 `hospital mine` 查看",
        "[done]".green().bold()
    );
    Ok(())
}

pub async fn cmd_cancel(yyxh: u64, yes: bool) -> Result<()> {
    let mut api = Api::new()?;
    // 只取消自己预约记录里、页面还给取消按钮的预约
    let data = api
        .dental("GetApptList", false, |s| Ok(parse::q_appts(s)))
        .await?;
    let list = parse::parse_appointments(&data);
    let Some(row) = list.iter().find(|a| a.yyxh == yyxh) else {
        bail!("预约记录里没有这个预约（预约序号 {yyxh}）");
    };
    println!(
        "  {}  {}  {}  [{}]",
        row.time.bold(),
        row.project,
        row.doctor,
        row.status
    );
    if !row.cancellable {
        bail!("这个预约现在是「{}」，不能取消", row.status);
    }
    if !yes {
        println!(
            "\n{} 这只是预览，没有取消。加 --yes 取消（需在就诊前 4 小时以上）",
            "[预览]".yellow()
        );
        return Ok(());
    }
    api.dental("UpdateAppt", true, |s| Ok(parse::q_cancel(s, yyxh)))
        .await?;
    println!("{} 已取消", "[done]".green().bold());
    Ok(())
}

// ─── 报告 ─────────────────────────────────────────────────

const HEALTH: &str = "/hospital/ctrl/health";
const LAB: &str = "/hospital/ctrl/laboratoryScience";

fn dash(d: &str) -> String {
    format!("{}-{}-{}", &d[0..4], &d[4..6], &d[6..8])
}

/// 列出某一类报告：(标题列表, 体检的年份)
async fn list_reports(
    api: &mut Api,
    kind: Kind,
    year: Option<&str>,
    from: Option<&str>,
    to: Option<&str>,
    code: Option<&str>,
) -> Result<(Vec<parse::Report>, String)> {
    if kind == Kind::Health {
        let years = parse::parse_years(
            &api.reports_post(&format!("{HEALTH}/listAllDirs.do"), &vec![], code)
                .await?,
        );
        let year = match year {
            Some(y) => y.to_string(),
            None => match years.first() {
                Some(y) => y.clone(),
                None => return Ok((vec![], String::new())),
            },
        };
        let v = api
            .reports_post(
                &format!("{HEALTH}/listAllFiles.do"),
                &parse::q_health_files(&year)?,
                code,
            )
            .await?;
        let label = format!("{year} 年（有体检报告的年份：{}）", years.join("、"));
        return Ok((parse::parse_reports(&v, kind), label));
    }
    let today = today_ymd();
    let end = to
        .map(|d| d.replace('-', ""))
        .unwrap_or_else(|| today.clone());
    let start = match from {
        Some(d) => d.replace('-', ""),
        None => (now_beijing() - chrono::Duration::days(182))
            .format("%Y%m%d")
            .to_string()
            .max(parse::LAB_MIN_DATE.to_string()),
    };
    let query = parse::q_lab_files(kind, &start, &end, &today)?;
    let v = api
        .reports_post(&format!("{LAB}/listAllFiles.do"), &query, code)
        .await?;
    Ok((
        parse::parse_reports(&v, kind),
        format!("{} 至 {}", dash(&start), dash(&end)),
    ))
}

pub async fn cmd_reports(
    kind: Kind,
    year: Option<&str>,
    from: Option<&str>,
    to: Option<&str>,
    code: Option<&str>,
) -> Result<()> {
    let mut api = Api::new()?;
    let (reports, label) = list_reports(&mut api, kind, year, from, to, code).await?;
    println!("{} {label}", format!("{}报告", kind.name()).bold().cyan());
    if reports.is_empty() {
        println!("  （没有报告）");
    }
    for r in &reports {
        println!("  {}", r.title);
    }
    if !reports.is_empty() {
        println!(
            "{}",
            "下载：hospital report --kind <类型> --date <YYYYMMDD> [--n 第几份] --out <文件>"
                .dimmed()
        );
    }
    Ok(())
}

pub struct ReportArgs<'a> {
    pub kind: Kind,
    pub date: &'a str,
    pub year: Option<&'a str>,
    pub n: usize,
    pub out: &'a Path,
    pub force: bool,
    pub code: Option<&'a str>,
}

pub async fn cmd_report(args: ReportArgs<'_>) -> Result<()> {
    let date = args.date.replace('-', "");
    if !parse::valid_ymd(&date) {
        bail!("--date 要写成 YYYYMMDD（`hospital reports` 里的日期）");
    }
    if args.out.exists() && !args.force {
        bail!(
            "{} 已存在；换个文件名，或加 --force 覆盖",
            args.out.display()
        );
    }
    let mut api = Api::new()?;

    // 和页面一样先列出当天的报告，再用 key 下载：key 不用用户知道
    let (reports, query_year) = match args.kind {
        Kind::Health => {
            let y = args
                .year
                .map_or_else(|| date[0..4].to_string(), str::to_string);
            let v = api
                .reports_post(
                    &format!("{HEALTH}/listAllFiles.do"),
                    &parse::q_health_files(&y)?,
                    args.code,
                )
                .await?;
            (parse::parse_reports(&v, args.kind), Some(y))
        }
        _ => {
            let q = parse::q_lab_files(args.kind, &date, &date, &today_ymd())?;
            let v = api
                .reports_post(&format!("{LAB}/listAllFiles.do"), &q, args.code)
                .await?;
            (parse::parse_reports(&v, args.kind), None)
        }
    };
    let Some(report) = reports
        .iter()
        .find(|r| r.date.as_deref() == Some(date.as_str()) && r.n == args.n)
    else {
        bail!("没有找到这份报告，请用 `hospital reports` 刷新列表再试");
    };

    let rand = parse::download_rand(chrono::Utc::now().timestamp_millis(), rand_u64());
    let query = parse::q_download(args.kind, query_year.as_deref(), &report.key, &rand)?;
    let path = match args.kind {
        Kind::Health => format!("{HEALTH}/downloadFile.do"),
        _ => format!("{LAB}/downloadFile.do"),
    };
    let pdf = api.report_download(&path, &query, args.code).await?;
    write_private(args.out, &pdf, args.force)?;
    println!(
        "{} 已保存「{}」到 {}（{} KB，仅本人可读）",
        "[done]".green().bold(),
        report.title,
        args.out.display(),
        pdf.len() / 1024
    );
    Ok(())
}

fn rand_u64() -> u64 {
    u64::from(chrono::Utc::now().timestamp_subsec_nanos()) * 2_654_435_761 % (1 << 52)
}

/// 写文件，权限 600（Unix）；已存在且没有 `force` 时不覆盖
fn write_private(path: &Path, bytes: &[u8], force: bool) -> Result<()> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true);
    if force {
        opts.create(true).truncate(true);
    } else {
        opts.create_new(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(path)
        .with_context(|| format!("无法写入 {}", path.display()))?;
    f.write_all(bytes)
        .with_context(|| format!("写入 {} 失败", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_write_refuses_to_overwrite() {
        let dir = std::env::temp_dir().join(format!("pku-hospital-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("r.pdf");
        write_private(&f, b"%PDF-1", false).unwrap();
        assert!(write_private(&f, b"x", false).is_err());
        write_private(&f, b"%PDF-2", true).unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"%PDF-2");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&f).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn dash_date() {
        assert_eq!(dash("20261128"), "2026-11-28");
    }
}
