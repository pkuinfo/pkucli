---
name: hospital
description: "校医院 (222.29.72.252) CLI，只能在校园网内使用：i看牙口腔科预约（项目/医生/余号/可约时间、我的牙科预约、预约、取消）和体检/检验/检查报告（列出、下载 PDF 到指定文件）。当用户问 洗牙/补牙/拔牙/看牙/口腔科/牙科预约、校医院预约、体检报告、检验报告、检查报告、验血结果 时使用此 skill。预约和取消默认只预览，加 --yes 才执行；报告需要二次验证（手机令牌自动填入，否则短信验证码）。智能导诊（症状分诊）已损坏，不在这里。Also use when dealing with portal appId=dentistAppointment / healthRecord, `/api/Appt/*`, `portalSSOLogin.do`, or `validOTPCode.do`."
version: 1.0.0
---

# hospital - 校医院（i看牙 / 体检检验检查报告）CLI（仅校园网）

Client for the campus hospital's two systems on `222.29.72.252`: i看牙 (dental booking, port 80) and the health / lab / exam reports (port 8080, `/hospital`). Both are plain HTTP on the campus network only.

## Safety rules

- **Campus network only, plain HTTP, one host.** Every request goes through an allow-list in `client.rs` (`guard`): only `http://222.29.72.252` (80) and `http://222.29.72.252:8080`; anything else is refused, including every redirect hop. No proxy, no VPN. Off campus the CLI says it cannot reach the hospital.
- `book` and `cancel` change a real appointment. Without `--yes` they only print a preview. Name the project, doctor, date and time to the user and add `--yes` only after a clear yes. The time is the start of the visit; cancelling needs 4+ hours of notice and a no-show suspends online booking for a month. One first-visit number per week.
- Reports are medical data. `reports` prints dates and titles only; `report` writes the PDF to the file the user names (`--out`, mode 600, refuses to overwrite without `--force`) and never prints the content. Do not read the PDF back unless the user asked you to.
- Never ask for or handle the password or the user's 手机令牌 secret: credentials come from the OS keyring (`info-auth store`) or `PKU_USERNAME` / `PKU_PASSWORD`. A 6-digit code the user reads out is passed with `--code` (or `PKU_SMS_CODE`) and is never stored.

## Architecture

- **Crate**: `crates/hospital/`; protocol in `docs/portal-services-api.md` §4
- **i看牙 auth**: IAAA `portal2017` → portal → `appSysRedir.do?appId=dentistAppointment` → `http://222.29.72.252/login/iaaaback.html?token=T` → `POST /api/api/accounts/validate?sessionKey=T` → `{ user: { token, userid, username, phone, children1..3 } }` kept in `session.json`. Every call is `POST /api/Appt/<op>?sessionKey=&uid=…` (query only, no cookie): `GetNeeds`, `GetDoctor?need=`, `GetYyrq?need=&doctor=`, `GetApptList`, `Upload?id=&name=&yyxh=&phone=` (book), `UpdateAppt?yyxh=` (cancel). Reads re-login once on a lost session; writes are never replayed.
- **Reports auth**: `appSysRedir.do?appId=healthRecord` → `http://222.29.72.252:8080/hospital/portalSSOLogin.do?moduleID=…&token=` → `JSESSIONID`, signed in on demand (separately from i看牙 so one 手机令牌 code is not used twice in a window).
- **Second factor**: `GET getCheckCodePass.do` → `{ checkCodePass, otpBind, mobileMask }`. If not passed: `otpBind` → `POST validOTPCode.do?otpCode=` with the bound TOTP (found by `common::otp::fresh_otp`) or a code from the user; else `POST sendSMSCode.do` then `validSMSCode.do?smsCode=`. Reports: `POST health/listAllDirs.do`, `health/listAllFiles.do?year=`, `laboratoryScience/listAllFiles.do?type=Lis|Ris&startDate=&endDate=` (from 2022-09-01), `GET …/downloadFile.do?…&key=&_rand=` (PDF).

## Key Source Files

- `src/lib.rs` — Clap CLI + dispatch
- `src/client.rs` — HTTP client and the address allow-list (`guard`), unit-tested
- `src/login.rs` — i看牙 and report sign-ins
- `src/api.rs` — i看牙 calls, the second-factor gate, report calls
- `src/parse.rs` — pure parsers and query builders (needs, doctors, slots, appointments, gate, report numbering) with unit tests on `fixtures/`
- `src/commands.rs`

## CLI Commands

| Command | 用途 |
|---------|-----|
| `login -p` / `status` / `logout` | 登录 i看牙（需要校园网）/ 状态 / 退出 |
| `departments` | 口腔科项目（19 洗牙 … 29 儿童口腔）有没有号、患者资料、儿童资料 |
| `doctors --need N [--all]` | 项目的医生、余号、医事服务费 |
| `slots --need N --doctor D` | 医生可约的时间（每个有「号源」） |
| `mine` | 我的牙科预约（预约序号、状态、能否取消） |
| `book --need N --doctor D --slot S [--child 1-3] [--yes]` | 预约（重读时段后预览；儿童口腔要 `--child`） |
| `cancel <预约序号> [--yes]` | 取消（只取消自己记录里还能取消的，默认预览） |
| `reports [--kind health\|lab\|exam] [--year Y] [--from D] [--to D] [--code N] [--sms]` | 报告列表（体检默认最新一年，检验/检查默认近半年） |
| `report --kind K --date YYYYMMDD [--n 1] [--year Y] --out FILE [--force] [--code N] [--sms]` | 下载 PDF 到 FILE |

## Typical Agent Flows

```bash
hospital departments                      # 哪个项目有号
hospital doctors --need 26                # 拔牙的医生
hospital slots --need 26 --doctor 57
hospital book --need 26 --doctor 57 --slot 2164931       # 预览 → 给用户确认
hospital book --need 26 --doctor 57 --slot 2164931 --yes
hospital reports --kind lab               # 第一次会要二次验证
hospital report --kind lab --date 20261101 --out ~/lab-20261101.pdf
```

SMS is never sent automatically. A bound 手机令牌 is filled in silently (sends nothing). Otherwise, in a terminal the CLI asks "是否发送到你的手机？[y/N]" first; non-interactive it stops and tells you to ask the user, then re-run with `--sms` (sends one text) and, once the user reads out the code, with `--code <验证码>` (sends nothing). If the session drops after a code was used, ask the user again; never add `--sms` on your own.

## Development Notes

- 所有文案中文；错误用 `anyhow::Result` + `.context("中文描述")`
- State in `~/.config/info/hospital/`
- `Upload`, `UpdateAppt`, `validOTPCode.do`, `validSMSCode.do`, the report listings and downloads are read from the site's JS, not exercised live (the gate stopped the research); the report `key` format is inferred from the pages' date logic
- 智能导诊 (`zhdz.w.pku.edu.cn`) answered 500 on 2026-11-28 and is not supported
