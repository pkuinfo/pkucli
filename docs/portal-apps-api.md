# New portal apps — web APIs (饭小北, 小北, 小北智学, 智慧场馆, 畅行清华)

Captured from the official web clients on 2026-11-28, signed in through the info portal
(`portal.pku.edu.cn/portal2017`). All five are opened from the portal's app list; each one gets a
one-time hand-off token from the portal and turns it into its own session.

| App | Host | Portal app id | Session after the hand-off | Answer format |
|---|---|---|---|---|
| 饭小北 (canteen menus) | `rec.pku.edu.cn` | `recpku` | cookie `fanxb_auth_token` (JWT, 3 days) | JSON |
| 小北 (campus Q&A) | `xb.pku.edu.cn` | `xiaobei` | cookie `xiaobei_auth_token` (JWT, 3 days) | async turn, poll the history |
| 小北智学 (course tutors) | `zx.pku.edu.cn` | `aiassistant` | cookie session + `X-CSRF-Token` | SSE |
| 智慧场馆 (sports venues) | `epe.pku.edu.cn` | `venues` (or IAAA app `ty`) | header `cgAuthorization` (JWT) + signed requests | JSON |
| 畅行清华 (Tsinghua entry consent) | `wyqqh.pku.edu.cn` | `wyqqh` | `JSESSIONID` | HTML |

Placeholders: `<T>` = the portal hand-off token (32 hex chars, single use), `<thread>` = a 小北
thread id, `<uid>` = a 小北智学 conversation id.

## 0. The portal hand-off

With a portal session (IAAA app `portal2017` → `GET /portal2017/ssoLogin.do?_rand=…&token=<iaaa>`):

```
GET https://portal.pku.edu.cn/portal2017/util/appSysRedir.do?appId=<app id>
→ 302 Location: https://<host>/<callback>?token=<T>&_rand=…&closeOnExit=true&hiddenHeader=n
```

`util/portletRedir.do?portletId=<id>` (the portal's own links) 302s to `appSysRedir.do?appId=<id>`.
The callback path differs per app (below). The token works once; a second use is refused (小北智学
answers `GET /api/validate` with 401).

## 1. 饭小北 and 小北 (one platform, "langbase")

Both are the same Nuxt app with their own deployments (JWT `iss: langbase-local`, `aud:
langbase:fanxb` / `langbase:xiaobei`). Their LLM is DeepSeek V4.1 Flash (`modelId:
deepseek-flash-guan`).

### 1.1 Sign-in

```
GET https://<host>/auth/callback?token=<T>      (the page; the exchange is the next call)
POST https://<host>/_api/public/iaaa/finish
Content-Type: application/json
{"token":"<T>"}
→ 200 JSON with the access and refresh tokens, and
  Set-Cookie: fanxb_auth_token=<access JWT>; HttpOnly; Max-Age=259200; Path=/; SameSite=strict; Secure
  (小北: xiaobei_auth_token)
```

Every `/_api/*` call accepts either that cookie or `Authorization: Bearer <access JWT>`. The access
token lasts 3 days (`exp - iat = 259200`). `POST /_api/public/token/refresh {"refreshToken": …}`
renews it; a client that keeps only the cookie can sign in again through the portal instead.
Errors: `401 {"code":"INVALID_TOKEN","data":{"msg":"Authentication required" | "Invalid token"}}`.

### 1.2 饭小北 catalog (`/_api/fanxb/catalog`)

The data behind the app. Everything is for today in Beijing time unless `date` is given.

| Call | Returns |
|---|---|
| `GET /menus?…` | `{ date, meal, items: [Dish], crowd_available, source_status }` |
| `GET /recommendations/now[?exclude=k1,k2][&lng=&lat=]` | the "今日推荐" picks for the current meal: `{ meal, items: [Dish] }` |
| `GET /recipes/<recipe_key>` | one `Dish` |
| `GET /canteens?q=<text>&with_availability=true` | `{ items: [Canteen] }` |
| `GET /canteens/<canteenKey>` | today's menu of one canteen with its `canteen_crowd` and `canteen_hours` |
| `GET /canteens/locations` | `{ items: [{ building, lng, lat }] }` |
| `GET /wheel/canteens?meal=&canteen=a,b&quiet_only=true&radius_m=` | canteens for the 选择困难 wheel, with crowd |
| `GET /wheel/candidates?meal=&canteen=&exclude=&quiet_only=&radius_m=` | dishes for the wheel |
| `GET /leaderboard/monthly[?month=YYYY-MM]` | `{ month, min_raters: 20, champion, items: [{ rank, recipe_key, name, canteen, average, rating_count }], reason }` |

`/menus` query (frontend names → wire names): `date`, `meal` (`breakfast` / `lunch` / `dinner`),
`canteen` (a **canteenKey**; a name answers 500), `stall`, `query` (free text, e.g. 牛肉), `taste`,
`spiciness`, `meat_veg`, `ingredient_type`, `nutrition`, `only_favorited=true`, `honored_only=true`
(十佳菜肴), `sort` (`rating` / `favorites`; default = near & recommended first), `order`,
`limit` (the web asks 60), `offset`, `lng`, `lat`. 2026-11-28 had 3093 dishes.

`Dish`:
```json
{ "recipe_key": "B_iFifPnfPKSVYghTUc6q", "name": "鸡汤馄饨面", "canteen": "农园一层",
  "canteen_key": "Qt9aknvG1g7FV1WSRb6ZU", "stall": "面条水饺", "meal_types": ["lunch"],
  "attributes": { "meal_type": ["午餐","晚餐"], "meat_veg": ["荤"], "cuisine": ["粤菜"],
    "spiciness": ["不辣"], "taste": ["咸","鲜"], "dish_type": ["主食"], "nutrition": ["少油","优质蛋白"],
    "ingredient_type": ["禽肉类"], "portion_size": ["大份"], "special": ["风味"], "canteen_exclusive": ["是"] },
  "honors": [{ "title": "十佳菜肴", "years": [2023] }],
  "interaction": { "favorited": false, "my_rating": null },
  "community": { "rating_count": 16, "average_rating": 4.8, "favorite_count": 9, "display_allowed": true } }
```
`average_rating` is null until enough people rated (`display_allowed`).

`Canteen`: `{ canteenKey, name, status, crowd: { level: low|medium|high, occupied, total, captured_at },
hours: { areas: [{ label, windows: [{ meal, meal_label, start, end }] }], opening: { state: open|closed,
current, next } }, menuStatus, hasMenuToday }`. Hours come from 餐饮中心《食堂开闭餐时间》.

Personal (the user's own data, writes):
- `GET /_api/fanxb/favorites` → `{ items }`; `POST /_api/fanxb/favorites` `{recipe_key}`; `DELETE /_api/fanxb/favorites/<key>`
- `GET /_api/fanxb/reactions` (my ratings); `PUT /_api/fanxb/reactions/<key>` `{kind:"rating", rating: 1–5}`; `DELETE` to clear
- `POST /_api/fanxb/usage/events` is analytics (204); a client doesn't need it.

### 1.3 小北 campus Q&A

The answers come from 小北知识库 (`knowledgeBaseId d3d6e2714e2f4ffeba49be20043ce93c`, 137 documents
from 学生手册, 研究生手册, 图书馆, 财务部, 计算中心, 保卫部, …) and a campus info tool (`isop_query`).
The knowledge base is not searchable directly (`GET /_api/user/knowledge/search` is the file
picker's and returns nothing), so a client asks the agent:

```
POST /_api/chat/conversations            {"initialName":"<question>"}
→ { item: { id: "conv_…", mainThreadId: "<thread>" }, thread: {…} }

POST /_api/chat/threads/<thread>/turns   (header Idempotency-Key: <clientMessageId>)
{ "prompt": "<question>", "clientMessageId": "<uuid>", "agentType": "general",
  "knowledgeScopes": [{ "knowledgeBaseId": "d3d6e2714e2f4ffeba49be20043ce93c", "documentTypes": [<all 14 types>] }],
  "selectedDocuments": [], "selectedCommands": [], "uploadedFiles": [],
  "preferredDeployType": "cloud", "thinkingControl": { "mode": "effort", "effort": "high" }, "mode": "default" }
→ 202 { status: "accepted", turnId: "turn:<id>", threadId, admissionRoute: "direct_input" }

GET /_api/chat/threads/<thread>/history  (poll every 1–2 s; an answer takes 20–40 s)
→ { turns: [{ id, status: "running" | "completed" | "errored" | "cancelled", assistantItemId, failure }],
    items: [{ id, type: "userMessage" | "agentMessage", content, sourceLinks: [{ target, title, evidence: [{ content }] }] }] }
```
Done when the last turn's `status` is not `running`. The answer is the item whose `id` is the
turn's `assistantItemId`: `content` is Markdown, `sourceLinks` are the cited pages. The web also
holds a live event connection; polling the history is enough. Each question becomes a
conversation in the user's 小北 history (`DELETE /_api/chat/conversations/<id>` removes it).
`GET /_api/preset-questions` lists the suggested questions by category.

## 2. 小北智学 (`zx.pku.edu.cn`)

AI tutors built on course material: 59 public courses from 18 schools (2026-11-28). Axios base `/api`,
`withCredentials`; every call sends `X-Server-Identifier: aiassistant`; POST/PUT/DELETE also send
`X-CSRF-Token: <token>`, where the token is the last `x-csrf-token` response header (any response).
Errors: `{ error_code, error_msg }`, `error_code 0` = OK, HTTP 401 + 1003 = session gone.

Sign-in: `GET /validate?token=<T>` (page), then `GET /api/validate?token=<T>` → 200 + session
cookie, user info in the body.

| Call | Purpose |
|---|---|
| `GET /course/course_info_list?permission_type=student\|assistant\|teacher\|forbidden&add_pm=1` | my courses / courses I assist / public courses (`forbidden` = not joined). Items: `{ id, display_name, owner_dept, owner_name, tags, created_at }` |
| `POST /course/join_course` `{course_id}` · `POST /course/exit_course` `{course_id}` | join / leave a public course |
| `GET /course/course_kb_list?course_id=` | the course's knowledge bases (empty unless joined) |
| `GET /file_info_list?kb_id=` | files in a knowledge base |
| `GET /get_models` | `{ models: ["DeepSeek-R1", "DeepSeek-V4-Flash"] }` |
| `POST /add_title` `{title, type: "plain"}` · `POST /course/add_title_with_course_id` `{course_id, title, type: "kb"}` | new conversation → `{ unique_id }` |
| `GET /get_titles?offset=&limit=` · `GET /course/get_titles_with_course_id?course_id=` | conversation lists |
| `GET /get_chat_history?unique_id=` | `{ chat_history: [{ role, content, timestamp, answer_model }] }` |
| `POST /delete_title` `{unique_id}` | delete a conversation |

Asking (SSE):
```
POST /api/chat
Accept: text/event-stream
{ "messages": [{ "role": "user", "content": "…", "timestamp": null, "feedback": 0, "answer_model": null, "kb": {} },
               { "role": "assistant", "content": "", "timestamp": null, "feedback": 0, "answer_model": "<model>", "kb": {} }],
  "unique_id": "<uid>", "kb_ids": [<course kb ids>], "model": "DeepSeek-V4-Flash", "task": "answer" }
→ text/event-stream:
  data: {"answer": "<think>"}  …reasoning…  data: {"answer": "</think>"}
  data: {"answer": "北京大学是…"} …
  data: {"question_timestamp": "…"}  data: {"answer_timestamp": "…"}  data: {"end": "end"}
```
`task`: `answer` (default), `summary`, `translate`, `outline`, `prompt`. The answer is the
concatenation of `answer` fields after `</think>`; `@#` in a chunk stands for a line break
(`streamLineBreak`). With a knowledge base, reference events carry the cited passages. Without
`task` the server answers `400 {"error_code":1006,"error_msg":"参数异常: task is invalid"}`.

## 3. 智慧场馆 (`epe.pku.edu.cn/venue-server`)

Vendor: 创高智联 (chingo). Front end `/venue/*`, API `/venue-server/api/*`.

### 3.1 Sign-in

Through the portal (`appSysRedir.do?appId=venues` → `/venue/login` …) or directly with IAAA:
1. IAAA app `ty`, redirect `https://epe.pku.edu.cn/ggtypt/dologin`
2. `GET /ggtypt/dologin?_rand=…&token=<iaaa>` → cookie `sso_pku_token`
3. `POST /venue-server/api/login`, header `sso-token: <sso_pku_token>` → `data.token.access_token`
4. `POST /venue-server/roleLogin` `roleid=3` (学生) → `data.token.access_token` with the role
5. Every call sends header `cgAuthorization: <that token>` (the web keeps it in localStorage `dataSix`).

### 3.2 Signed requests

Every call carries three headers (checked against the site's `window.setSign`, 2026-11-28):
```
app-key:   8fceb735082b5a529312040b58ea780b
timestamp: <ms epoch>
sign:      md5( W + path + Σ(sorted keys: key + value) + timestamp + " " + W )
           W = c640ca392cd45fb3a55b00a63a86c618, path = the part after /venue-server (e.g. /api/reservation/day/info)
```
The pairs are the GET query (including `nocache=<the same timestamp>`) or the POST form data; values
that are objects, empty, null or undefined are skipped. Answers are `{ code: 200, message, data }`.

### 3.3 Calls

| Call | Returns |
|---|---|
| `GET /api/handler/monitor_inside_count` | people inside now: `[{ venueName, siteName, inCount, siteId }]` (some sites show only "人流量较小") |
| `GET /api/front/website/codes/code_keys?codeKeys=sport_type` | sports: `{ sport_type: [{ id, codename }] }` (153 篮球, 154 足球, 155 乒乓球, 156 羽毛球, 157 健身, 159 游泳, 174 台球, 175 壁球, 176 排球, 177 网球) |
| `GET /api/reservation/campus/venue/info?sportType=<id>` | bookable sites per venue: `venueSiteInfo: { <venueId>: [{ id, venueName, siteName, openStartDate, openEndDate, isSupportReservation }] }` |
| `GET /api/front/website/venue_sites/<siteId>` | one site: hours, fees, phone |
| `GET /api/reservation/day/info?venueSiteId=&searchDate=YYYY-MM-DD&hasReserveInfo=1` | the slot grid (below) |
| `GET /api/orders/mine?page=0&size=20` | my bookings |
| `GET /api/front/website/init?catalogSite=0&articleSize=6&…` | notices (`articleList`), pictures |

`day/info`: `advanceReservationDays` (4: today + 3), `reservationDateList`, `spaceTimeInfo: [{ id,
beginTime, endTime }]` (the time slots), `reservationDateSpaceInfo: { <date>: [ { <slotId>: { spaceName,
reservationStatus, startDate, endDate } } ] }` (one object per court), `siteParam: { siteName,
venueName, buddyNumMax, reservationHour: 12 }` (new days open at 12:00), `orderParamView.isCaptchaCheck: 1`,
`token` (for submit). `reservationStatus` 1 = free; 4 = sold.

### 3.4 Booking

`POST /api/reservation/order/info` then `POST /api/reservation/order/submit` (with the day's `token`,
buddies and a solved click captcha from `GET /api/captcha/get` + `POST /api/captcha/check`), then
`POST /api/venue/finances/order/pay`. A client must not solve the captcha for the user: it should
show free courts and hand the booking itself to the user (`https://epe.pku.edu.cn/venue/venue-reservation/<siteId>`).

## 4. 畅行清华 (`wyqqh.pku.edu.cn`)

A consent page only: whether PKU shares the user's name and ID number with Tsinghua so that the
ID card opens Tsinghua's gates. The page shows 「我的当前授权状态：同意 / 不同意」 with 同意 / 不同意
buttons. There is nothing else to port; a client can show the status and link to the page.
