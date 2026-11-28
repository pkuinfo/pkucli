---
name: repair
description: "我要报修 (wxsp.pku.edu.cn/bxsp2020, 校园环境与后勤报修平台) CLI。当用户要报修宿舍/教室/楼里的东西（灯坏了、水管漏水、空调、门锁、网络除外）、查我的报修记录和处理进度、提交报修单时使用此 skill。提交默认只预览，加 --yes 才会真的通知后勤。网络故障报修是电话（不在这里）；人员/电话查询用 people。Also use when dealing with portal appId=bxsp, `/bxsp2020/ctrl/sheet/retrPrivateSheets.do` or `submitPersonalApply.do`."
version: 1.0.0
---

# repair - 我要报修 CLI

Client for 校园环境与后勤报修平台 (`wxsp.pku.edu.cn/bxsp2020`, portal page 我要报修). Reachable off campus. The form is free text: a phone number, the exact address and a description of at most 200 characters.

## Safety rules

- `submit` files a real request that staff act on, under the user's own name and student ID. Without `--yes` it only prints a preview. Show the user the exact phone, address and description and add `--yes` only after a clear yes.
- The reporter's student ID always comes from the login session, never from an argument: the service answers a history query for any `personId` it is sent, so the CLI never takes one from the user. QR login has no student ID, so use `repair login -p`.
- Never ask for or handle the password: credentials come from the OS keyring (`info-auth store`) or `PKU_USERNAME` / `PKU_PASSWORD`.

## Architecture

- **Crate**: `crates/campus-services/` (bin `repair`, module `src/repair.rs`; shares the lib with `people`); protocol in `docs/portal-services-api.md` §5
- **Auth**: IAAA `portal2017` → portal → `appSysRedir.do?appId=bxsp` → `http://wxsp.pku.edu.cn/bxsp2020/ssoLogin.do?appID=hq_bxsp&token=` (upgraded to https, redirects followed manually on that host) → `JSESSIONID`. 401 / redirect / login-page HTML → one silent re-login.
- **API**: `POST /bxsp2020/ctrl/sheet/retrPrivateSheets.do?personId=<xh>&status=all` (history) and `POST …/submitPersonalApply.do` (multipart: `applyResource=微信`, `applyPersonId`, `applyName`, `applyCellphone`, `applyContactphone`, `applyAddress`, `applyContent`, `applyPicture=undefined` — in that order, as the page sends it without a photo). No categories or location lists. The detail call and the staff calls are not used.

## Key Source Files

- `src/lib.rs` — both Clap CLIs and dispatch
- `src/session.rs` — shared portal sign-in for both services
- `src/api.rs` — HTTP (query / JSON / multipart) with one re-login
- `src/parse.rs` — pure parsers and form rules with unit tests on `fixtures/`
- `src/repair.rs` — subcommands; remembers the reporter's name in `profile.json`

## CLI Commands

| Command | 用途 |
|---------|-----|
| `login -p` / `status` / `logout` | 登录 / 状态 / 退出 |
| `list [--status all] [-n 30] [--json]` | 我的报修单和处理进度 |
| `submit --phone … --address … --content … [--other-phone …] [--name …] [--yes]` | 提交报修（默认预览）；`--name` 第一次必填，之后记住 |

## Typical Agent Flows

```bash
repair list
repair submit --phone 138xxxxxxxx --address "理科1号楼 304 室" --content "走廊灯管坏了"   # 预览 → 用户确认
repair submit … --yes
```

## Development Notes

- 所有文案中文；错误用 `anyhow::Result` + `.context("中文描述")`
- State in `~/.config/info/repair/`
- `submitPersonalApply.do` is read from the site's JS, not exercised live; the history row field names are unverified (the sample account had none), so `list --json` shows the raw rows
