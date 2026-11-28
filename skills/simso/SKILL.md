---
name: simso
description: "学生信息服务 (simso.pku.edu.cn) CLI。当用户问 预约访客、访客入校、家人/朋友来学校怎么进校门、访客预约记录/审核结果/能不能取消、燕园访客名额、出入校状态/申请记录/刷脸能进哪些校区、四六级成绩/CET-4/CET-6 分数 时使用此 skill。访客预约要二次验证（手机令牌自动填入，否则向用户要短信验证码）。教学网成绩/作业成绩用 course，选课用 elective，课表用 treehole，体育场馆预约用 venues，班车预约用 shuttle。Also use when dealing with `/ssapi/simsoLogin`, portal appId=simso-biz&p1=…, the `sid`/`_sk` query parameters, or `epiVisitorAppt` / `epiApply` / `ec/cet46` endpoints."
version: 1.0.0
---

# simso - 学生信息服务（访客预约 / 出入校 / 四六级）CLI

Client for 学生信息服务 (`simso.pku.edu.cn`), the portal's student-affairs site: 燕园 visitor appointments, campus entry/exit status, and the CET-4/6 score lookup.

## Safety rules

- `visitor add`, `visitor submit` and `visitor cancel` change real records (a visitor application goes to review and the gate staff see it). Without `--yes` they only print a preview. Never invent visitor data: ask the user for the visitor's name, phone, ID number, date, time, gate and reason, show the full details, and add `--yes` only after a clear yes.
- The visitor's ID number is personal data: use `visitor form` (masks it) rather than echoing it back.
- CET scores are sensitive: run `cet` only when the user asks.
- Never ask for or handle the password: credentials come from the OS keyring (`info-auth store`) or `PKU_USERNAME` / `PKU_PASSWORD`. Do not print `session.json` (it holds the session id).

## Architecture

- **Crate**: `crates/simso/`; protocol in `docs/portal-services-api.md` §2
- **Auth**: IAAA app `portal2017` → portal → `appSysRedir.do?appId=simso-biz&p1=sadEpiVisitorAppt` (no redirect follow) → one-time token (expires in ~8 min, redeemed at once) → `GET /ssapi/simsoLogin?token=&page=` → `{ sid, xh }` + `SESSION` cookie. Every call is `/ssapi/<path>?sid=&_sk=<学号>` with `X-Requested-With: XMLHttpRequest`. errorCode 2/3/5 or HTTP 401 → one silent re-login (keyring/env only).
- **Second factor** (visitor submit): `sendEcyzCode` answers `byz` (none) / `opt` (IAAA 手机令牌) / `sms` / `wx`. For `opt` the CLI uses a bound TOTP secret (`otp.json` in `~/.config/info/<any tool>/`, found by `common::otp::fresh_otp`) when there is one; otherwise it prompts for the code (or reads `PKU_SMS_CODE`). A code belongs to one application and lives 2 minutes (SMS) or 30 s (OTP).

## Key Source Files

- `src/lib.rs` — Clap CLI + dispatch
- `src/login.rs` — portal hand-off → simsoLogin, sid/xh in `session.json`
- `src/api.rs` — HTTP with `sid` / `_sk`, one re-login on session loss
- `src/parse.rs` — pure parsers and form rules (visitor form, drafts, states, second factor, entry status, CET) with unit tests on `fixtures/`
- `src/commands.rs` — subcommands, the save → send code → submit flow

## CLI Commands

| Command | 用途 |
|---------|-----|
| `login -p` / `status` / `logout` | 登录（keyring → env → 交互）/ 状态 / 退出 |
| `visitor form` | 可约日期、校门、入校时间（30 分钟一档）、名额规则、最近访客（证件号已打码）、我的联系方式 |
| `visitor list [-n 20]` | 我的访客预约：状态（未提交 / 未审核 / 审核通过 / 审核未通过 + 原因）、是否可取消 |
| `visitor add --date YYYY-MM-DD --time HH:mm --gate 南门 --reason … --name … --phone … [--id-number …] [--my-phone …] [--code …] [--yes]` | 预约访客（默认预览；`--yes` 保存并提交，需二次验证） |
| `visitor submit <sqxxid> [--code N] [--yes]` | 提交一份已保存的申请 |
| `visitor cancel <sqxxid> [--yes]` | 取消「已提交、未审核」的预约（默认预览） |
| `entry` | 出入校：刷脸可通行的校区、能否申请出入校 / 园区往返、申请记录（申请要填表上传，在网页里做） |
| `cet` | 四六级成绩（总分、听力、阅读、写作翻译、口试等级；仅供参考） |

## Typical Agent Flows

```bash
simso visitor form                        # 可约日期 / 校门 / 规则
simso visitor add --date 2026-11-29 --time 10:00 --gate 南门 --reason 父母探望 \
  --name 张三 --phone 138xxxxxxxx --id-number <证件号>     # 预览 → 给用户确认
simso visitor add … --yes                 # 确认后；非交互环境若需要验证码会报错并给出下一步
simso visitor submit <sqxxid> --code 123456 --yes          # 拿到验证码后继续
simso visitor list                        # 看审核结果
simso cet
```

When stdin is not a terminal and no code is available, `visitor add --yes` saves the application, then stops with the exact `visitor submit <sqxxid> --code <验证码> --yes` command to run once the user reads out the code.

## Development Notes

- 所有文案中文；错误用 `anyhow::Result` + `.context("中文描述")`
- State in `~/.config/info/simso/` (`session.json` holds sid + student ID, `cookies.json` the `SESSION` cookie)
- Write endpoints (`saveSqxx`, `sendEcyzCode`, `submitSqxx`, `cancelSubmit`) are read from the site's JS, not exercised live; verify the first real run with the user watching
