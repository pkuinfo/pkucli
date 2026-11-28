---
name: shuttle
description: "新燕园班车预约 (wproc.pku.edu.cn) CLI，只能在校园网内使用。当用户问 燕园到新燕园/昌平校区的班车、通勤班车还有没有座、班车余座/几点发车、预约班车、取消班车预约、我约了哪趟班车、200号校区班车、肖家河/西二旗班车预约 时使用此 skill。预约和取消默认只预览，加 --yes 才执行。体育场馆预约用 venues，研讨室预约用 bdkj，访客预约用 simso。Also use when dealing with process.pku.edu.cn / wproc.pku.edu.cn, portal appId=process, `pku-seal/login`, `/site/reservation/launch`, or the `PHPSESSID` of the 网上办事大厅."
version: 1.0.0
---

# shuttle - 新燕园班车预约 CLI（仅校园网）

Client for the 燕园–新燕园 commuter shuttle reservation (`wproc.pku.edu.cn`, hall 1 of 网上办事大厅): seats left per departure, the user's bookings, book and cancel. Free for PKU students; boarding is checked by QR scan, and five missed check-ins block booking.

## Safety rules

- **Campus network only.** The sign-in goes through `process.pku.edu.cn`, which does not answer off campus; the CLI then says so plainly. Never route it through a proxy or VPN (the client uses none).
- `book` and `cancel` change a real reservation. Without `--yes` they only print a preview. Add `--yes` only after the user confirmed route, date and time (or which booking to cancel).
- `cancel` only touches a booking that is in the user's own `mine` list.
- Never ask for or handle the password: credentials come from the OS keyring (`info-auth store`) or `PKU_USERNAME` / `PKU_PASSWORD`.

## Architecture

- **Crate**: `crates/shuttle/`; protocol in `docs/portal-services-api.md` §3
- **Auth**: IAAA `portal2017` → portal → `appSysRedir.do?appId=process` → `process.pku.edu.cn/site/login/cas-login?token=` (PHPSESSID) → `GET process/site/pku-seal/login?targetAppId=wproc&redirect_url=<hallView>` → 302 `…&token=T2` → `GET wproc/api/login/main?…&token=T2` → wproc `PHPSESSID`. Hops are followed manually and stay on those two hosts (`common::portal::follow_hops`). Session loss (e = 10042 / 100421, 401, redirect to login) → one silent re-login.
- **API**: `{ e, m, d }` (`e != 0` = error `m`; `e = 2` on launch = an extra verification the CLI cannot do). `resource-info-margin` gives the seat grid per route; `launch` (form: `resource_id`, `data=[{"date","period":time_id,"sub_resource_id":0}]`, empty `code`/`remarks`/`position_data`); `single-time-cancel` (`appointment_id`, `data_id[i]`). Routes: 7 燕园→新燕园, 4 新燕园→燕园, 6/2 via 200号, 5/3 via 肖家河/西二旗, 13/14 新燕园↔200号.

## Key Source Files

- `src/lib.rs` — Clap CLI + dispatch
- `src/login.rs` — three-step sign-in, off-campus error
- `src/api.rs` — HTTP with one re-login on session loss
- `src/parse.rs` — pure parsers and form builders (seat grid, launch/cancel forms, bookings, cancel guard) with unit tests on `fixtures/`
- `src/commands.rs`

## CLI Commands

| Command | 用途 |
|---------|-----|
| `login -p` / `status` / `logout` | 登录（需要校园网）/ 状态 / 退出 |
| `routes` | 线路编号和名称（不联网） |
| `seats [-r 7,4] [--date YYYY-MM-DD] [--days N] [--upcoming]` | 每班车余座（默认今天，北京时间，燕园→新燕园和新燕园→燕园；可提前 7 天约） |
| `mine [-n 20] [--json]` | 我的班车预约（含 `id`） |
| `book -r 7 --date YYYY-MM-DD --time HH:mm [--yes]` | 预约（先核对座位表：班次存在、有座、没发车；默认预览） |
| `cancel <appointment_id> [--data-id N …] [--yes]` | 取消（默认取消该预约的全部时段；默认预览） |

## Typical Agent Flows

```bash
shuttle seats --upcoming                 # 今天还有哪几班、余几座
shuttle seats -r 7 --date 2026-11-30     # 某天燕园→新燕园
shuttle book -r 7 --date 2026-11-30 --time 07:00      # 预览 → 给用户确认
shuttle book -r 7 --date 2026-11-30 --time 07:00 --yes
shuttle mine; shuttle cancel <id> --yes
```

## Development Notes

- 所有文案中文；错误用 `anyhow::Result` + `.context("中文描述")`
- State in `~/.config/info/shuttle/` (the cookie jar holds both PHPSESSIDs)
- `launch` / `single-time-cancel` are read from the site's JS, not exercised live; the row shape of `my-list-time` is unverified (the sample account had none), so `mine --json` shows the raw rows
