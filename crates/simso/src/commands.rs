//! 子命令实现。写操作（add / submit / cancel）默认只预览，加 `--yes` 才真的提交。

use crate::api::Api;
use crate::parse::{self, Factor, VisitorDraft};
use anyhow::{bail, Result};
use colored::Colorize;
use pkuinfo_common::{credential, otp};
use std::io::IsTerminal;

const V: &str = "/stuaffair/epiVisitorAppt";
const E: &str = "/stuaffair/epiApply";

fn today_beijing() -> String {
    let tz = chrono::FixedOffset::east_opt(8 * 3600).expect("UTC+8");
    chrono::Utc::now()
        .with_timezone(&tz)
        .format("%Y%m%d")
        .to_string()
}

fn print_visitor(v: &parse::Visitor) {
    let state = match v.state.as_str() {
        "审核通过" => v.state.green(),
        "审核未通过" => v.state.red(),
        "未提交" => v.state.yellow(),
        _ => v.state.cyan(),
    };
    println!(
        "  {} {} {}  {}  访客 {} {}  [{}]{}",
        v.date.bold(),
        v.time,
        v.gate,
        v.reason,
        v.visitor,
        v.phone,
        state,
        if v.cancellable { "  可取消" } else { "" }
    );
    if let Some(why) = &v.reject_reason {
        println!("      驳回原因：{}", why.red());
    }
    println!("      {} {}", "编号".dimmed(), v.sqxxid.dimmed());
}

// ─── 访客 ─────────────────────────────────────────────────

pub async fn cmd_form() -> Result<()> {
    let mut api = Api::new().await?;
    let form = parse::parse_form(&api.get(&format!("{V}/getSqzt"), &[("flag", "")]).await?)?;
    println!("{}", "燕园访客预约".bold().cyan());
    if !form.open {
        println!(
            "  {} {}",
            "暂不开放：".red(),
            form.closed_message.as_deref().unwrap_or("")
        );
    }
    println!("  可约日期：{}", form.dates.join("  "));
    println!("  可选校门：{}", form.gates.join("  "));
    println!(
        "  入校时间：{}–{}（30 分钟一档）",
        form.time_from, form.time_to
    );
    let n = |x: Option<u32>| x.map_or("?".into(), |v| v.to_string());
    println!(
        "  规则：每天最多 {} 人次，每月最多 {} 人次，最多提前 {} 天；{}",
        n(form.per_day),
        n(form.per_month),
        n(form.days_ahead),
        if form.second_factor {
            "提交时需要二次验证（手机令牌或短信）"
        } else {
            "提交时无需二次验证"
        }
    );
    if let Some(t) = &form.release_time {
        println!("  新一天的名额每天 {t} 放出");
    }
    for t in &form.tips {
        println!("  {} {t}", "·".dimmed());
    }

    let recent = parse::parse_recent(&api.get(&format!("{V}/getJqyyrList"), &[]).await?);
    if !recent.is_empty() {
        println!("\n{}", "最近的访客".bold());
        for p in &recent {
            println!(
                "  {}  {}  证件 {}",
                p.name,
                p.phone,
                parse::mask_id(&p.id_number)
            );
        }
    }
    let contacts = parse::parse_contacts(&api.get("/commbiz/lxfs/getLxfs", &[]).await?);
    if contacts.is_empty() {
        println!(
            "\n{} 还没有保存联系方式，预约前请先在学生信息服务的访客预约页面添加手机号",
            "!".yellow()
        );
    } else {
        println!("\n我的联系方式：{}", contacts.join("  "));
    }
    Ok(())
}

pub async fn cmd_list(limit: u32) -> Result<()> {
    let mut api = Api::new().await?;
    let size = limit.to_string();
    let v = api
        .get(
            &format!("{V}/getSqxxHis"),
            &[("pageSize", size.as_str()), ("pageNum", "1")],
        )
        .await?;
    let (total, list) = parse::parse_visitors(&v, &today_beijing());
    println!("{} 共 {total} 条访客预约", "访客预约".bold().cyan());
    if list.is_empty() {
        println!("  （没有记录）");
    }
    for v in &list {
        print_visitor(v);
    }
    Ok(())
}

pub struct AddArgs<'a> {
    pub date: &'a str,
    pub time: &'a str,
    pub gate: &'a str,
    pub reason: &'a str,
    pub name: &'a str,
    pub phone: &'a str,
    pub id_number: Option<&'a str>,
    pub my_phone: Option<&'a str>,
    pub code: Option<&'a str>,
    pub yes: bool,
}

pub async fn cmd_add(args: AddArgs<'_>) -> Result<()> {
    let mut api = Api::new().await?;
    let form = parse::parse_form(&api.get(&format!("{V}/getSqzt"), &[("flag", "")]).await?)?;

    // 证件号：参数里给的，否则从最近访客里按姓名 + 手机找
    let id_number = match args.id_number {
        Some(id) => id.to_string(),
        None => {
            let recent = parse::parse_recent(&api.get(&format!("{V}/getJqyyrList"), &[]).await?);
            parse::find_known_id(&recent, args.name, args.phone).unwrap_or_default()
        }
    };
    if id_number.is_empty() {
        bail!(
            "需要访客的证件号（--id-number）；最近访客里没有 {} 的记录",
            args.name
        );
    }
    // 本人手机：参数里给的，否则取已保存的第一个联系方式
    let my_phone = match args.my_phone {
        Some(p) => p.to_string(),
        None => parse::parse_contacts(&api.get("/commbiz/lxfs/getLxfs", &[]).await?)
            .into_iter()
            .next()
            .unwrap_or_default(),
    };
    let draft = VisitorDraft {
        date: args.date.to_string(),
        time: args.time.to_string(),
        gate: args.gate.to_string(),
        reason: args.reason.to_string(),
        name: args.name.to_string(),
        phone: args.phone.to_string(),
        id_number,
        my_phone,
    };
    parse::validate_draft(&form, &draft)?;

    println!("{}", "访客预约（燕园）".bold().cyan());
    println!("  入校   {} {}  {}", draft.date, draft.time, draft.gate);
    println!("  事由   {}", draft.reason);
    println!(
        "  访客   {}  手机 {}  证件 {}",
        draft.name,
        draft.phone,
        parse::mask_id(&draft.id_number)
    );
    println!("  我的手机 {}", draft.my_phone);
    if !args.yes {
        println!(
            "\n{} 这只是预览，没有提交。确认无误后加 --yes：保存申请并提交审核（提交需要二次验证）",
            "[预览]".yellow()
        );
        return Ok(());
    }

    let saved = api
        .post_json(&format!("{V}/saveSqxx"), &parse::sqxx_body(&draft))
        .await?;
    let sqxxid = parse::parse_saved_id(&saved)?;
    println!("{} 申请已保存（编号 {sqxxid}），接着提交", "[+]".green());
    submit_saved(&mut api, &sqxxid, args.code).await
}

/// 提交一份已保存的申请：按网站的逻辑先问二次验证方式，再带验证码提交
async fn submit_saved(api: &mut Api, sqxxid: &str, code: Option<&str>) -> Result<()> {
    if let Some(code) = code {
        return finish_submit(api, sqxxid, Some(code)).await;
    }
    let sent = api
        .get(&format!("{V}/sendEcyzCode"), &[("sqxxid", sqxxid)])
        .await?;
    match parse::parse_factor(&sent)? {
        Factor::None => finish_submit(api, sqxxid, None).await,
        Factor::Otp => {
            if let Some(code) = otp::fresh_otp(api.config_dir()).await? {
                println!("{} 已自动填入手机令牌", "[otp]".cyan());
                return finish_submit(api, sqxxid, Some(&code)).await;
            }
            let code = ask_code(Factor::Otp, sqxxid)?;
            finish_submit(api, sqxxid, Some(&code)).await
        }
        factor => {
            let code = ask_code(factor, sqxxid)?;
            finish_submit(api, sqxxid, Some(&code)).await
        }
    }
}

/// 向用户要验证码：交互终端或 `PKU_SMS_CODE` 时直接问；否则报错并说明怎么继续（给 Agent 用）
fn ask_code(factor: Factor, sqxxid: &str) -> Result<String> {
    let has_env = std::env::var("PKU_SMS_CODE").is_ok_and(|v| !v.trim().is_empty());
    if has_env || std::io::stdin().is_terminal() {
        return credential::resolve_sms_code(&format!("请输入{}：", factor.label()));
    }
    bail!(
        "需要{}。申请已保存（编号 {sqxxid}）；拿到验证码后运行：simso visitor submit {sqxxid} --code <验证码> --yes",
        factor.label()
    )
}

async fn finish_submit(api: &mut Api, sqxxid: &str, code: Option<&str>) -> Result<()> {
    let mut query = vec![("sqxxid", sqxxid)];
    if let Some(c) = code {
        query.push(("code", c));
    }
    api.get(&format!("{V}/submitSqxx"), &query).await?;
    println!(
        "{} 已提交，进入审核流程（还没有通过；用 `simso visitor list` 看审核状态）",
        "[done]".green().bold()
    );
    Ok(())
}

pub async fn cmd_submit(sqxxid: &str, code: Option<&str>, yes: bool) -> Result<()> {
    let mut api = Api::new().await?;
    let cur = parse::parse_visitor(
        api.get(&format!("{V}/getSqxx"), &[("sqxxid", sqxxid)])
            .await?
            .get("row")
            .unwrap_or(&serde_json::Value::Null),
        &today_beijing(),
    );
    print_visitor(&cur);
    if !yes {
        println!(
            "\n{} 这只是预览，没有提交。加 --yes 提交这份申请（需要二次验证）",
            "[预览]".yellow()
        );
        return Ok(());
    }
    submit_saved(&mut api, sqxxid, code).await
}

pub async fn cmd_cancel(sqxxid: &str, yes: bool) -> Result<()> {
    let mut api = Api::new().await?;
    let v = api
        .get(&format!("{V}/getSqxx"), &[("sqxxid", sqxxid)])
        .await?;
    let cur = parse::parse_visitor(
        v.get("row").unwrap_or(&serde_json::Value::Null),
        &today_beijing(),
    );
    print_visitor(&cur);
    if !cur.cancellable {
        bail!(
            "这条预约现在是「{}」，不能取消（只能取消已提交、还没审核的预约）",
            cur.state
        );
    }
    if !yes {
        println!(
            "\n{} 这只是预览，没有取消。加 --yes 取消提交这条预约",
            "[预览]".yellow()
        );
        return Ok(());
    }
    api.get(&format!("{V}/cancelSubmit"), &[("sqxxid", sqxxid)])
        .await?;
    println!("{} 已取消提交", "[done]".green().bold());
    Ok(())
}

// ─── 出入校 / 四六级 ──────────────────────────────────────

pub async fn cmd_entry() -> Result<()> {
    let mut api = Api::new().await?;
    let st = parse::parse_entry_status(&api.get(&format!("{E}/getJrsqxx"), &[]).await?);
    println!("{}", "学生出入校".bold().cyan());
    if st.open_campuses.is_empty() {
        println!("  刷脸可通行的校区：无");
    } else {
        println!("  刷脸可通行的校区：{}", st.open_campuses.join("、"));
    }
    let yn = |b: bool| {
        if b {
            "可以".green()
        } else {
            "不可以".red()
        }
    };
    println!("  出入校申请：{}", yn(st.can_apply && st.can_enter_exit));
    println!(
        "  园区往返申请：{}",
        yn(st.can_apply && st.can_shuttle_between)
    );
    if let Some(h) = &st.apply_hours {
        println!("  申请时段：{h}");
    }
    if !st.tips.trim().is_empty() {
        println!("  {}", st.tips.trim());
    }
    let hist = parse::parse_entry_history(
        &api.get(&format!("{E}/getSqxxHis"), &[("pageNum", "1")])
            .await?,
    );
    if hist.is_empty() {
        println!("\n  （没有出入校申请记录）");
    } else {
        println!("\n{}", "最近的申请".bold());
        for a in hist.iter().take(10) {
            println!(
                "  {}  {} → {}  {}  [{}]",
                a.date, a.from, a.to, a.reason, a.state
            );
            if let Some(why) = &a.reject_reason {
                println!("      驳回原因：{}", why.red());
            }
        }
    }
    println!(
        "\n{} 提交出入校申请要填表和上传材料，请在学生信息服务网页里完成",
        "提示".dimmed()
    );
    Ok(())
}

pub async fn cmd_cet() -> Result<()> {
    let mut api = Api::new().await?;
    let v = api
        .get("/ec/cet46/stuScore/getStuBasicAndScoreInfo", &[])
        .await?;
    let rows = parse::parse_cet(&v);
    println!("{}", "四六级成绩".bold().cyan());
    if rows.is_empty() {
        println!("  （没有成绩记录）");
    }
    let n = |x: Option<u32>| x.map_or("-".to_string(), |v| v.to_string());
    for r in &rows {
        println!(
            "  {}  {}  总分 {}  听力 {}  阅读 {}  写作翻译 {}{}",
            r.date,
            r.exam,
            n(r.total).bold(),
            n(r.listening),
            n(r.reading),
            n(r.writing),
            r.oral
                .as_ref()
                .map(|o| format!("  口试 {o}"))
                .unwrap_or_default()
        );
    }
    println!("{}", "该成绩仅供参考，最终成绩以证书为准".dimmed());
    Ok(())
}
