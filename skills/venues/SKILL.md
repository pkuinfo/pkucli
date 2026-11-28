---
name: venues
description: "智慧场馆 (epe.pku.edu.cn) —— 北大体育场馆 CLI（只读）。当用户问 健身房/游泳馆现在人多吗、体育馆实时人数、羽毛球场/网球场/篮球场/乒乓球/台球/壁球/排球场 还有没有空场、哪个时段能约、邱德拔/五四/一体/二体/理教健身中心 场地预约情况、我约了哪些场地、场馆开放时间调整通知、怎么预约体育场地 时使用此 skill。只查询，不代为下单：提交预约需要点选验证码，由用户本人在浏览器完成（`venues open` 给出链接）。研讨室/教室预约用 bdkj。Also use when dealing with `/venue-server/api/*`, the md5 request signature (app-key / timestamp / sign), IAAA app `ty` → ggtypt/dologin → sso_pku_token → api/login → roleLogin, or the `cgAuthorization` header."
version: 1.0.0
---

# venues - 智慧场馆（北大体育场馆）CLI

Read-only client for PKU's sports venue system: live head counts, sports and bookable sites, the free/taken grid per court and hour, the user's bookings, and notices.

## Rules

- **Booking is not automated.** Submitting needs a click captcha (`/api/captcha/*`); the CLI never solves it and never submits orders. Show the free slots, then give the user the link from `venues open <site>` so they book it themselves.
- New days open at 12:00 (`reservationHour`); a site can be viewed for today + 3 days.

## Architecture

- **Crate**: `crates/venues/`; protocol in `docs/portal-apps-api.md` §3
- **Auth**: IAAA app `ty`, redirect `https://epe.pku.edu.cn/ggtypt/dologin` → `GET /ggtypt/dologin?_rand&token` → cookie `sso_pku_token` → `POST /venue-server/api/login` (header `sso-token`) → `data.token.access_token` → `POST /venue-server/roleLogin roleid=3` (学生) → token sent as `cgAuthorization` on every call. Expiry from the JWT `exp`; one silent re-login on 401.
- **Signature**: headers `app-key`, `timestamp` (ms), `sign = md5(W + path + Σ sorted key+value + timestamp + " " + W)`; path is after `/venue-server`, GET adds `nocache=<timestamp>` first, objects/empty/null values are skipped (`parse::sign`, unit-tested against a vector checked with the site's `window.setSign`).
- **Calls**: `handler/monitor_inside_count`, `front/website/codes/code_keys?codeKeys=sport_type`, `reservation/campus/venue/info?sportType=`, `reservation/day/info?venueSiteId&searchDate&hasReserveInfo=1` (`reservationStatus` 1 = free, 4 = sold), `orders/mine`, `front/website/init` (notices + site directory).

## Key Source Files

- `src/lib.rs` — Clap CLI; `src/commands.rs` — commands, site resolution, slot grid
- `src/login.rs` — IAAA → sso → role login; `src/api.rs` — signed requests, re-login
- `src/parse.rs` — signature, envelope, JWT exp, crowd / sports / sites / day grid / notices / orders parsers; unit tests on `fixtures/` (real captures, booking token blanked)

## CLI Commands

| Command | 用途 |
|---------|-----|
| `login -p` / `status` / `logout` | 登录 / 状态 / 退出 |
| `crowd` | 各场馆实时在场人数 |
| `sports [项目]` | 运动项目及可预约场地（含场地 id、开放时间、片数、电话） |
| `slots <场地id或名字> [--date YYYY-MM-DD]` / `free` | 每片场地每小时 ○ 可约 / × 已满 / - 不可约，及空闲时段汇总 |
| `orders [--page N] [-n 20]` / `mine` | 我的预约 |
| `notices [-n 6] [--full]` | 通知公告（开放时间调整等） |
| `open <场地>` | 网页预约地址 `https://epe.pku.edu.cn/venue/venue-reservation/<siteId>` |

Site names resolve fuzzily: `60`, `羽毛球场`, `五四 羽毛球`, `邱德拔羽毛球`; ambiguous names list the candidates.

```bash
venues crowd                         # 健身房现在人多吗
venues slots 五四 羽毛球 --date 2026-11-29
venues open 86                       # hand the booking to the user
```

## Development Notes

- `orders/mine` had no captured sample with orders: fields are parsed leniently (tradeNo/orderNo, venueName/siteName/spaceName, startDate/endDate, orderStatusName…)
- State in `~/.config/info/venues/` (`session.json` holds the cgAuthorization JWT)
