---
name: fanxb
description: "饭小北 (rec.pku.edu.cn) —— 北大食堂菜单 CLI。当用户问 吃什么、今天吃什么、食堂菜单、今日菜单、某食堂（学一/学五/农园/家园/燕南/松林/佟园/艺园…）有什么菜、哪里有牛肉面/某道菜、早餐/午餐/晚餐推荐、十佳菜肴、菜好不好吃/评分、食堂月度好评榜、食堂现在人多不多/拥挤吗、食堂几点开门/还开着吗/开餐时间、我收藏的菜、给菜评分/收藏 时使用此 skill。校园卡余额和消费记录不在这里（见 campuscard）；校园规章、办事流程问答请用 xiaobei。Also use when dealing with the langbase platform (`/_api/fanxb/catalog/*`), portal hand-off appId=recpku, or the `fanxb_auth_token` cookie."
version: 1.0.0
---

# fanxb - 饭小北（北大食堂菜单）CLI

Client for 饭小北 (`rec.pku.edu.cn`), the official PKU canteen app: today's dishes in every canteen, the current meal's picks, live crowd levels, opening hours, ratings, the monthly leaderboard, and the user's favorites.

## Safety rules

- `fav add|rm` and `rate` change the user's own data. Without `--yes` they only print a preview. Add `--yes` only after the user asked for that exact change.
- Never ask for or handle the password: credentials come from the OS keyring (`info-auth store`) or `PKU_USERNAME` / `PKU_PASSWORD`.

## Architecture

- **Crate**: `crates/fanxb/`; protocol in `docs/portal-apps-api.md` §1
- **Auth**: IAAA app `portal2017` → `portal2017/ssoLogin.do` → `GET portal2017/util/appSysRedir.do?appId=recpku` (no redirect follow) → one-time token in `Location` → `POST /_api/public/iaaa/finish {"token"}` → cookie `fanxb_auth_token` (JWT, 3 days). Shared helper: `pkuinfo_common::portal`. On HTTP 401 the CLI logs in again once silently (keyring/env only).
- **API**: JSON under `/_api/fanxb/catalog` (`menus`, `recommendations/now`, `recipes/<key>`, `canteens`, `leaderboard/monthly`), personal `/_api/fanxb/favorites` and `/_api/fanxb/reactions/<key>`. `/menus?canteen=` takes a canteenKey, so the CLI resolves names via `/canteens` first. Dates are Beijing time.

## Key Source Files

- `src/lib.rs` — Clap CLI + dispatch
- `src/login.rs` — portal hand-off login, session (3-day TTL), silent re-login
- `src/api.rs` — HTTP with one re-login on 401
- `src/parse.rs` — pure parsers (Dish, Menu, Canteen, Leaderboard, favorites) + canteen name resolution, unit tests on `fixtures/` (real captures)
- `src/display.rs`, `src/commands.rs`

## CLI Commands

| Command | 用途 |
|---------|-----|
| `login -p` / `status` / `logout` | 登录（keyring → env → 交互）/ 状态 / 退出 |
| `menu [-q 关键词] [--meal breakfast\|lunch\|dinner] [-c 食堂] [--honored] [--sort rating\|favorites] [-n 20] [--offset N] [--date YYYY-MM-DD]` | 今日菜单（全校几千道，务必用筛选缩小范围） |
| `recommend [--exclude k1,k2]` | 当前这一餐的「今日推荐」（`--exclude` 换一批） |
| `canteens [名字] [--open]` | 食堂人流（空闲/适中/拥挤 + 人数）、是否营业、当前/下一餐时段、各区域开餐时间 |
| `dish <recipe_key>` | 一道菜详情：评分分布、口味、辣度、营养、荣誉 |
| `top [--month YYYY-MM]` | 月度好评榜（至少 20 人评分） |
| `favorites` | 我的收藏 |
| `fav add <key> [--yes]` / `fav rm <key> [--yes]` | 收藏 / 取消收藏（默认预览） |
| `rate <key> <1-5> [--yes]` | 评分（默认预览） |

Each dish line ends with its `recipe_key` (dimmed), used by `dish`, `fav`, `rate`.

## Typical Agent Flows

```bash
fanxb recommend                          # "中午吃什么？"
fanxb menu --meal dinner -q 牛肉 -n 10    # 晚饭哪里有牛肉
fanxb menu -c 学一 --sort rating          # 学一今天什么好吃
fanxb menu --honored                     # 十佳菜肴
fanxb canteens --open                    # 现在哪些食堂开着、人多不多
fanxb rate <key> 5                       # preview → confirm with the user → add --yes
```

## Development Notes

- 所有文案中文；错误用 `anyhow::Result` + `.context("中文描述")`
- State in `~/.config/info/fanxb/` (`session.json` holds only uid + expiry; the JWT lives in `cookies.json`)
- `/recipes/<key>`, favorites and leaderboard shapes were not all captured: parsers accept `{item: Dish}` / `{recipe: Dish}` wrappers
