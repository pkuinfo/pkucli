# Portal services — web APIs (场馆预约, 访客, 班车, 出入校, 校医院, 报修, 讲堂, 人员查询, 四六级)

Captured from the official web clients on 2026-11-28, signed in through the info portal
(`portal.pku.edu.cn/portal2017`), on the campus network. Read calls were exercised; every write
endpoint below is marked **from JS, not exercised** and was read out of the site's JavaScript
only. Companion to [portal-apps-api.md](portal-apps-api.md) (饭小北, 小北, 小北智学, 智慧场馆
read side, 畅行清华); the portal hand-off itself is described there in §0.

| Service (portletId) | Host | Hand-off → session | Off campus | Verdict |
|---|---|---|---|---|
| 智慧场馆 booking (`venues`) | `epe.pku.edu.cn` | see portal-apps-api.md §3 | yes | booking feasible with user-solved click captcha |
| 学生预约访客 (`sadEpiVisitorAppt`) | `simso.pku.edu.cn` | `/ssapi/simsoLogin` → `SESSION` + `sid` | yes | read feasible; submit needs OTP/SMS |
| 新燕园班车预约 (`processBiz_473`) | `wproc.pku.edu.cn` (via `process.pku.edu.cn`) | `pku-seal/login` → `PHPSESSID` | **process.pku.edu.cn no** | feasible, no captcha |
| 学生出入校 (`stuCampusExEnReq`) | `simso.pku.edu.cn` | same as 访客 | yes | read feasible; apply = form + upload |
| i看牙 (`dentistAppointment`) | `http://222.29.72.252` | hand-off token = `sessionKey` | **no** | feasible (campus only, plain HTTP) |
| 智能导诊 (`zhdz`) | `zhdz.w.pku.edu.cn` | none (anonymous) | yes | **broken** (chat API 500) |
| 体检/检验/检查报告 (`healthRecord`, `laboratoryScience`, `laboratoryScienceR`) | `http://222.29.72.252:8080/hospital` | `portalSSOLogin.do` → `JSESSIONID` | **no** | **OTP wall** (手机令牌 / SMS) |
| 我要报修 (`repair`) | `wxsp.pku.edu.cn/bxsp2020` | `ssoLogin.do` → `JSESSIONID` | yes | feasible; free-text form |
| 讲堂购票 (`ticketBook`) | `portal.pku.edu.cn/publicQuery` | — | — | **no API**: a QR code to the WeChat account 北大讲堂票务 |
| 人员查询 (`personQuery`) | `portal.pku.edu.cn/publicQuery` | `ssoLogin.do` → `JSESSIONID` | yes | search feasible; detail is staff-only |
| 考试中心成绩查询 (`ecCet46Score`) | `simso.pku.edu.cn` | same as 访客 | yes | feasible, one call |
| 北大网盘 (`pkuPan`) | `disk.pku.edu.cn` | AnyShare | — | already in pkucli `disk` |

Raw samples (personal data replaced by `<placeholders>`) are in the session scratchpad under
`services/<service>/`.

Placeholders: `<T>` = portal hand-off token (32 hex, single use, expires within minutes; a
simso token was refused as `token过期` about 8 minutes after it was issued), `<xh>` = student ID.

---

## 1. 智慧场馆 booking flow (`epe.pku.edu.cn/venue-server`)

Read side, sign-in and the request signing are in portal-apps-api.md §3. This section adds the
write flow, taken from the bundles `chunk-1114c466` (step one + captcha), `chunk-2cb4a94c` (step
two), `chunk-a384c9a6` (pay) and `chunk-276e65d0` (my orders). PKU's route `/venue-reservation/:id`
loads `1114c466 + 2cb4a94c`.

All POSTs are `application/x-www-form-urlencoded` and signed like the GETs (the form fields are the
signed pairs). Answers are `{ code: 200, message, data }`.

### 1.1 PKU config facts (from `chingo.*.js`, module `db60`)

- `schoolCode: PKU`, `captchaType: CLICK_WORD` (`"clickWord"`; the other type `blockPuzzle` is not
  used at PKU).
- `payList`: 电子校园卡 (`payType 1`, recommended), platform (`8`), wallet balance (`9`, needs a pay
  password, MD5(MD5(pwd))), offline (`5`, ticket admins only).
- `PAY_STATUS`: `1` unpaid, `2` paid, `3` refunding, `4` refunded, `5` refund failed.

### 1.2 Inputs from `day/info`

`GET /api/reservation/day/info?venueSiteId=&searchDate=&hasReserveInfo=1` (sample
`services/venues/day-info.json`):

- `reservationDateSpaceInfo[date]` is a list of courts. Each court has `id` (= **spaceId**),
  `spaceName`, `venueSpaceGroupId`, and one key per time slot id (= **timeId**, from
  `spaceTimeInfo[].id`) with `{ reservationStatus (1 free, 4 taken), orderFee, startDate, endDate, … }`.
- `orderParamView: { isCaptchaCheck: 1, phone, isForceBindMobile, buddyList }`
- `siteParam: { venueSiteId, buddyNumMin, buddyNumMax (5), reservationHour (12) }`
- `token` (e.g. `687d1171-…-…467`). PKU's desktop flow never sends it (see 1.4); the other
  flow (`order/info`) does.
- `isFee: 1` when the site charges.

Buddies: `GET /api/buddies` (paged, `content: [{ id, name, userUid, userRoleId, userId }]`) lists
saved companions; `GET /api/users/check_uid?uid=<学工号/手机号>&queryType=…&showBuddy=1` looks one up;
`POST /api/buddies` adds one (from JS, not exercised). In the form a buddy id is
`int(String(userRoleId)+String(userId))`; a negative id is a temporary buddy, sent by uid.

### 1.3 Captcha (AJ-Captcha "clickWord") — show it to the user

```
GET /api/captcha/get?captchaType=clickWord&clientUid=<localStorage "point">&ts=<ms>   (signed GET)
→ data: { repCode: "0000", repData: {
    originalImageBase64: "<PNG base64>",   // background, 310×155 logical px
    wordList: ["旁","直","题"],             // click these characters in this order
    token: "6dc2a7164f744bb6ae95c34ae165d07d",
    secretKey: "FASjBGKhkaYRs3Yw",          // 16-char AES key, per captcha
    jigsawImageBase64: null } }
```
`clientUid` is a client-made id `point-<uuid4>` kept in localStorage (`slider-<uuid>` for the block
type). `repCode` other than `0000` → show `repMsg`; the "invalid" code clears the image. Sample:
`services/venues/captcha-get.json` (image stripped).

The user taps the three characters. Points are scaled to the 310×155 reference box:
`x = round(310 * tapX / shownWidth)`, `y = round(155 * tapY / shownHeight)`.

```
AES(text, key) = base64( AES-128-ECB( utf8(text), utf8(key), PKCS7 ) )

POST /api/captcha/check   (from JS, not exercised)
captchaType=clickWord
pointJson=AES('[{"x":51,"y":80},{"x":130,"y":40},{"x":250,"y":99}]', secretKey)
token=<repData.token>
→ data.repCode "0000" = solved
captchaVerification = AES(token + "---" + '[{"x":…,"y":…},…]', secretKey)
```
When `secretKey` is empty the same strings are sent unencrypted. The key comes from the captcha
response, so a client only needs AES-ECB; nothing is solved automatically. A failed check
refreshes the captcha (`get` again).

### 1.4 Submit (desktop PKU flow, from JS, not exercised)

The user must tick 「已阅读并同意」 (the reservation protocol, `GET /api/protocols/code/RESERVATION_PROTOCOL`).
Clicking 提交 runs:

```
orderPin = hex( AES-128-CBC( utf8("<clientX>,<clientY>"),       // mouse position of the click
                key = utf8("c1h2i5n6g2o2k4a7"), iv = utf8("C2H3I4N5G2O3K1E4"), PKCS7 ) )
```
(the site's `keySetPassword`; the key and IV are the joined arrays `k` and `v` of the config module).

Then, with `isCaptchaCheck == 1`, the captcha (1.3) and:
```
POST /api/reservation/order/submit
venueSiteId=60
reservationDate=2026-11-29
weekStartDate=<only on week view>
reservationOrderJson=[{"spaceId":"155","timeId":"19431"}]       // + "venueSpaceGroupId" for whole-court (reservationType 1)
reservationType=<-1 → omitted>
totalAmt=… orderPrice=<price or omitted>
orderPin=<hex>
phone=<user phone>          addBuddyType=1      (2 → also manNum, childNum)
buddyIds=<id,id>            buddyUids=<uid,uid for temporary buddies>
buddyNo=<5-digit 同伴码, only when the CHECK_BUDDY_NO rule is on>
sportType=<when the site lists sports>
captchaVerification=<1.3>   captchaToken=<repData.token>
→ data: { tradeNo, id, reservationStartDate, reservationEndDate, … }
   | data.code "10001" → phone verification dialog (msg)
   | error NETWORK_AUTH → captcha again
```
The two-step variant (`POST /api/reservation/order/info` with `venueSiteId, reservationDate,
weekStartDate, reservationOrderJson, reservationType, schoolType, token` → step two → `order/submit`
with `phone, buddyIds, buddyNames, captchaVerification, tradeNo, token`) is used by other schools
and the "adjust order" page; PKU's desktop page uses the one above.

### 1.5 Pay (from JS, not exercised)

After `submit` the page goes to `/venue-reservation/<siteId>?tradeNo=<tradeNo>` (pay step):
```
GET  /api/venue/finances/order/detail?venueTradeNo=<tradeNo>   → payFee, remainSecond, orderStatus, payStatus, …
POST /api/venue/finances/order/pay
     payType=<1 校园卡 | 8 platform | 9 balance; null when payFee is 0>
     venueTradeNo=<tradeNo>  paySecret=<balance only>  couponId=  isApp=0  isWeChat=  openidKey=
→ { schoolPayUrl, payCode, payFee } | { prepayId, wxPay } | {}
```
- **Free sites:** the fee is 0, so `payType` is null and `order/pay` just confirms the order.
- **Paid sites:** `schoolPayUrl` is the campus payment page; the web opens it in a new tab and polls
  `order/detail` every 8 s until `payStatus` is `2`. A client should hand that URL to the user and
  never pay by itself.
- An unpaid order expires (`remainSecond`); `GET /api/orders/wait_order` returns the pending one
  (`data: null` when none).

### 1.6 My orders, entry code, cancel

| Call | Notes |
|---|---|
| `GET /api/orders/mine?page=0&size=20[&reservationDate=&createDate=]` | Spring page `{ content: [Order], totalElements, … }`; Order has `id, tradeNo, venueName, siteName, payStatus, expireTime, orderType, payType, amountFee, couponUseId, …` |
| `GET /api/orders/<id>` | one order |
| `GET /api/orders/code/<orderId>[?tradeNo=&isQuickAccess=1]` | entry code: `orderNoCode`, `orderUserList`, `orderDetailList`, `advanceTime/lastTime/dueTime`, `isDynamicCode` |
| `GET /api/orders/cancel_tip` | `{ tip }` to confirm before cancelling |
| `POST /api/venue/finances/order/cancel` `venueTradeNo=<tradeNo>&remark=` | cancel (from JS, not exercised). Allowed when unpaid (`payStatus 1`), or paid with no payType/coupon, or a 0-fee order |

A paid order (`payStatus 2` with a `payType`) is not cancelled directly: the web routes to the
refund page `ordersReturnCharge/<tradeNo>` (`/api/venue/finances/order/refund_detail`). Orders paid
with the campus card as a ticket purchase must be cancelled by the ticket admin.

---

## 2. simso.pku.edu.cn (学生信息服务: 访客, 出入校, 四六级)

One Vue/Vite site for many student services; the portal sends every one of them through the same
login. Off campus: reachable (checked from a Hong Kong server).

### 2.1 Sign-in

```
GET https://portal.pku.edu.cn/portal2017/util/portletRedir.do?portletId=<id>
→ 302 appSysRedir.do?appId=simso-biz&p1=<id>            (学生出入校 → page sadEpidemicAccess.html)
→ 302 https://simso.pku.edu.cn/pages/index.html?page=<id>.html&token=<T>&_rand=…

GET /ssapi/simsoLogin?token=<T>&page=<id>.html        (header X-Requested-With: XMLHttpRequest)
→ { success: true, sid: "<uuid><xh>", xh: "<xh>" }
  Set-Cookie: SESSION=<base64 uuid>; Path=/ssapi; HttpOnly      route=<lb>
  failure: { success: false, errorCode: 2, msg: "token过期" }
```
The page then redirects to `<page>?_sk=<xh>`. Every later call is `GET|POST /ssapi/<path>` with the
`SESSION` cookie, header `X-Requested-With: XMLHttpRequest`, and query `sid=<sid>&_sk=<xh>`
(the web also stores `sid` as a cookie). Answers: `{ code: 1, success, msg, row, timestamp }`.
`errorCode` 2 login failed, 3 session gone, 4 no permission, 5 session shared, 6 SMS not verified.
`GET /ssapi/getLoginInfo` → `{ xm, xhzgh, xsmc, xsdm, sfxn, sid }`.

### 2.2 学生预约访客 (`sadEpiVisitorAppt.html`,燕园)

Index: three campuses. `GET /stuaffair/epiVisitorAppt/checkPerm` → `row: { xbbPerm, ydxyPerm,
xyyPerm }` ("y"/"n"). 燕园 is this module; 燕东新园 and 新燕园 are other pages
(`bwbYdxyVisitorAppt.html`, `bwbCpVisitorAppt.html`) not covered here.

| Call | Returns |
|---|---|
| `GET /stuaffair/epiVisitorAppt/getSqzt?flag=home` (`flag=` on the form) | `row: { hasPerm, ksqrq: [{label, value: "20261128"}] (bookable days), ksqxm: [{label, value}] (gates), dayTips, monthTips, yysjTips (HTML), jbxx (my profile), glsz (rules) }` |
| `GET /stuaffair/epiVisitorAppt/getSqxxHis?pageSize=10&pageNum=1` | PageHelper `row: { list: [Sqxx], total, pageNum, pages, hasNextPage }` |
| `GET /stuaffair/epiVisitorAppt/getSqxx?sqxxid=` | one application |
| `GET /stuaffair/epiVisitorAppt/checkSqrq?sqrq=YYYYMMDD` | is the date allowed (`success`/`msg`) |
| `GET /stuaffair/epiVisitorAppt/getJqyyrList` | recent visitors `[{ byyrxm, byyrzjh, byyrlxdh }]` for the picker |
| `GET /stuaffair/epiVisitorAppt/qryyxz` | acknowledge the booking notice (预约须知) |

`glsz` (rules): `sfyxyy` y/n (booking open), `bkyyts` (message when closed, e.g. 暂不允许预约访客),
`xsyyrsDay: 3`, `xsyyrsMonth: 8` (visitors per day / month), `tqyyts: 4` (days ahead),
`ksqrxkssj/ksqrxjssj: 08:00/20:00` (entry time range, 30-min steps), `kfyysj: 08:00` (quota release
time), `sfecyz: y` (second-factor check on submit), `yyxztc` (show the notice popup).

`Sqxx` (the form, also the list item): `sqxxid`, `yyrq` 预约入校日期 (`YYYYMMDD` from `ksqrq`),
`yysj` 预约入校时间 (`HH:mm`), `yyxm` 预约入校校门 (from `ksqxm`), `yysy` 预约事由, `byyrxm`
被预约人姓名, `byyrzjh` 被预约人证件号 (6–18 chars), `byyrlxdh` 被预约人手机 (11 digits),
`lxdh` my phone, plus server fields `tjbz` (submitted), `shbz` (审核状态, e.g. 审核未通过),
`shyj` (rejection reason).

Writes (from JS, not exercised):
1. `POST /stuaffair/epiVisitorAppt/saveSqxx` JSON body = Sqxx (with `sqxxid` when editing) →
   `row: <new sqxxid>`. Saving alone does not book; the page then asks to submit.
2. `GET /stuaffair/epiVisitorAppt/sendEcyzCode?sqxxid=` → `row: { type, flag }`:
   `type "byz"` = no second factor needed; `"opt"` = enter the IAAA 手机令牌; `"sms"` = a code was
   texted to the portal phone (valid 2 min). `flag false` = sending failed.
3. `GET /stuaffair/epiVisitorAppt/submitSqxx?sqxxid=&code=<OTP or SMS code>` → success.
4. Cancel: `GET /stuaffair/epiVisitorAppt/cancelSubmit?sqxxid=`.

The second factor is the IAAA TOTP for accounts with 手机令牌 bound, so an app holding the user's
TOTP secret (the `authenticator` plugin) can fill it; otherwise the user types the SMS code.

### 2.3 学生出入校 (`sadEpiAccessApply.html`)

A face-gate permission service: `getJrsqxx` lists the campuses where the user's face already opens
the gates (permanent); the forms request a one-day 出入校 pass or a 园区往返 (between campuses)
trip. Two form types: `applyType=""` (出入校申请) and `applyType=yqwf` (园区往返申请).

| Call | Returns |
|---|---|
| `GET /stuaffair/epiApply/getJrsqxx` | `row: { kcryq: "昌平新校区、燕园" (gates I can pass), sfyxsq, crxqx, yqwfqx (y/n permissions), sqkssj/sqjssj "06:00"/"22:00", tips }` |
| `GET /stuaffair/epiApply/getSqzt?applyType=` | `row: { sfyxsq, defaultCrxrq: "20261128", jbxx }` |
| `GET /stuaffair/epiApply/getCode?applyType=` | option lists: `crxsy` 事由, `crxdd` 起终点, `crxxm` 校门 (grouped by opening hours), `yq`/`ssyq` 园区, `qdbc/zdbc` shuttle runs, `gjdq`, `ssxzqh`, `bjqx`, `beforeDays: 1` |
| `GET /stuaffair/epiApply/getSqxxHis?pageNum=1` | `row: [Sqxx]` |
| `GET /stuaffair/epiApply/getSqxx?sqbh=` · `getZmclxx?sqbh=` (attachments) · `getLastApplyInfo?sqbh=` | detail |
| `GET /stuaffair/epiApply/getYqwfDefaultInfo?crxrq=` | defaults for a 园区往返 day |
| `GET /stuaffair/epiApply/applyCheck?crxrq=` · `newApplyCheck?applyType=` | pre-checks |
| `GET /stuaffair/epiApply/getDjsBySsdm?ssdm=` · `getXjsdm?ssdm=&djsdm=` | province → city → district |

Sqxx fields: `sqbh`, `crxrq` 出入校日期, `crxqd`/`crxzd` 起点/终点, `qdxm`/`zdxm` 起点/终点校门,
`qdbc`/`zdbc` 班次, `crxsy` 事由, `crxjtsx` 具体事项, `crxxdgj` 详细轨迹, `yddh` 手机, `dzyx` 邮箱,
`ssyq`/`ssl`/`ssfjh` 宿舍园区/楼/房间, `yqc`/`yqr` (园区 out/in lists), `gjdqm` (156), `ssdm/djsm/xjsm/jd`
(address), `tjbz`, `shbz`, `shyj`.

Writes (from JS, not exercised): `POST /stuaffair/epiApply/saveSqxx?applyType=` (JSON Sqxx) →
`POST uploadZmcl` (multipart, proof files) / `removeZmcl?clid=` → `GET submitSqxx?sqbh=`.
`POST getPhoto` returns the face photo; `POST downloadZmcl?clid=` an attachment. There is no cancel
call in the bundle.

### 2.4 考试中心成绩查询 (`ecCet46Score.html`)

One call, nothing to write:
```
GET /ssapi/ec/cet46/stuScore/getStuBasicAndScoreInfo
→ { success, basicInfo: { xh, xm, xslb, xsmc, xsdm, zjh },
    scoreList: [{ ksrq: "2023-06", bskmmc: "（2）英语六级笔试", bscj: "557" (total), tl: "183" (听力),
                  yd: "211" (阅读), zw: "163" (写作翻译), zh: "0", kycj: "B+" | "--" (口试),
                  bszkzh: "" (准考证号), cjid }],
    majorTestScore: [] }      // 专四/专八
```
CET-4/6 only; 「该成绩仅供参考，最终成绩以证书为准」.

---

## 3. 新燕园班车预约 (`wproc.pku.edu.cn`)

The portlet `processBiz_473` is not in the portal's app list any more (`portletRedir` answers
E99). It is app 473 of 网上办事大厅 (`process.pku.edu.cn`): `type 4`, `url:
https://process.pku.edu.cn/v2/reserve/special_info?id=4`, a topic page with two links that open the
reservation module on `wproc.pku.edu.cn`.

### 3.1 Sign-in

```
1. portal → appSysRedir.do?appId=process → https://process.pku.edu.cn/site/login/cas-login?token=<T>
   → PHPSESSID (process)
2. GET https://process.pku.edu.cn/site/pku-seal/login?targetAppId=wproc&redirect_url=https://wproc.pku.edu.cn/v2/reserve/hallView?id=1
   → 302 https://wproc.pku.edu.cn/v2/reserve/hallView?id=1&token=<T2>
3. GET https://wproc.pku.edu.cn/api/login/main?redirect_url=…&token=<T2> → 301
   GET https://wproc.pku.edu.cn/site/login/cas-login?redirect_url=…&token=<T2> → 302 + PHPSESSID (wproc), vjuid, vjvd, vt
```
(The portal link nests `redirect_url` twice; one level works.) Calls send the `PHPSESSID` cookie
and `X-Requested-With: XMLHttpRequest`. Answers: `{ e: 0, m: "操作成功", d }`; `e != 0` = error
`m`. The whole API map is `window.appConfig.apis` on the page.

Off campus: `wproc.pku.edu.cn` answers, **`process.pku.edu.cn` does not** (timeout from Hong Kong),
so step 1–2 need the campus network or VPN.

### 3.2 Calls

| Call | Returns |
|---|---|
| `GET /site/reservation/get-setting?hall_id=1&time=<ISO>&resource_name=` | hall `班车预约`, `resource: [{ id, name }]` (8 routes, e.g. 7 燕园校区→新燕园校区, 4 新燕园校区→燕园校区, 2/3/5/6 via 200号/西二旗/肖家河, 13/14 新燕园↔200号), `school: [{ name, child: [stops] }]` |
| `GET /site/reservation/list-page?hall_id=1&time=YYYY-MM-DD&resource_name=&resource_id=&min_capacity=&max_capacity=&p=1&page_size=0` | routes with a week grid `table[<resourceId>]: [Cell]`, plus `json_address` (stop), `capacity`, `reservation_total` |
| `GET /site/reservation/resource-info?resource_id=7` | one route: `periodList` (JSON string of departures `{ id (= time_id), text: "07:00" }`), rules (`json_allow_range`: 7 days ahead, `cancel_conf`, `single_time_cancel: 1`, `is_verify: 0` = no captcha, `show_reason: 0`, `json_sign_conf` (爽约 rules, QR check-in)), `apply_status` |
| `GET /site/reservation/resource-info-margin?resource_id=7&start_time=YYYY-MM-DD&end_time=YYYY-MM-DD` | seat grid `d[<resourceId>]: [Cell]` |
| `GET /site/reservation/my-list-time?p=1&page_size=10&status=&sort_time=true&sort=&date_sta=&date_end=` | my bookings `{ total, data: [...] }` (empty for this account) |
| `GET /site/reservation/get-sign-qrcode` · `get-sign-info` · `POST /site/reservation/sign` | boarding check-in (QR) |

`Cell`: `{ time_id, date, yaxis: "15:00" (departure), sub_id, row: { total: 900, margin: 840 (seats left),
status, price: 0, close_time } }`. `total 0` = no bus that day/time.

### 3.3 Book and cancel (from JS, not exercised)

```
POST /site/reservation/launch            (form)
resource_id=7
data=[{"date":"2026-11-29","period":<time_id>,"sub_resource_id":0}]
code=<only when resource.is_verify (image code)>   remarks=<only when show_reason>   deduct_num=<team size, only is_group>
position_data=<click-captcha answer, only when is_verify>
→ { e: 0, d: { appointment_id, jump_list, … } }   e: 2 = needs more steps
```
Shuttle routes have `is_verify 0`, `show_reason 0`, `is_group 0`: no captcha, so `resource_id` +
`data` are enough. The page throttles to one launch per 5 s.

```
POST /site/reservation/single-time-cancel     appointment_id=<id>&data_id[]=<hall_appointment_data_id>
```

---

## 4. 校医院 (`222.29.72.252`) — i看牙, 体检/检验/检查报告

Two apps on the campus IP `222.29.72.252`, **plain HTTP, campus network only** (no answer from
Hong Kong). The app's release build must allow cleartext to this IP or the calls fail.

### 4.1 i看牙 (`dentistAppointment`, port 80)

Sign-in: the portal redirects to `http://222.29.72.252/login/iaaaback.html?token=<T>`, which calls
```
POST /api/api/accounts/validate?sessionKey=<T>
→ { errCode: "0", user: { token, userid, username, phone, identityType: "学生", children1..3 } }
```
and keeps `token` (equal to `<T>`) and `userid` (= `<xh>`) in localStorage. Every call is a
`POST` with query parameters only, `sessionKey=<token>&uid=<xh>`; no cookie. Answers:
`{ Head: { ErrorNo: "0", ErrorStr, Token }, Data: { Needs, Doctor, YYRQ, List, … } }`.

| Call | Returns |
|---|---|
| `POST /api/Appt/GetNeeds?sessionKey=&uid=` | `Data.Needs`: rows of two specialties `{ text, value, Online: "可预约"\|"无号", text2, value2, Online2 }` (19 洗牙, 20 牙周, 21 补牙, 22 根管, 23 镶牙, 24 种牙, 25 正畸初诊, 26 拔牙, 28 保持器, 29 儿童) |
| `POST /api/Appt/GetDoctor?sessionKey=&need=<value>&uid=` | `Data.Doctor: [{ text: "颌面外科-<name>\t余号-12", value: "57", memo: "医事服务费-30元", IsFav, profile }]` |
| `POST /api/Appt/GetYyrq?sessionKey=&uid=&need=&doctor=<value>` | `Data.YYRQ: [{ text: "12-01 08:00\t星期二", value: "2164931" (= yyxh) }]` free start times |
| `POST /api/Appt/GetApptList?sessionKey=&uid=` | `Data.List: [{ XH (yyxh), Name, Need, Doctor, YYRQ, Status, Type, IsRemark }]` |
| `POST /api/Appt/savefavorites` / `delfavorites?sessionKey=&needid=&userid=&doctor=` | favourite doctors (from JS) |

Writes (from JS, not exercised):
- Book: `POST /api/Appt/Upload?sessionKey=&id=<xh>&name=<patient name>&yyxh=<YYRQ value>&phone=<phone>`
  (`name` = a linked child's name for 儿童口腔) → `Head.ErrorNo 0` = booked.
- Cancel: `POST /api/Appt/UpdateAppt?sessionKey=&uid=&yyxh=<XH>` (cancel at least 4 h before;
  a no-show suspends online booking for a month).
- `POST /api/Appt/SetPhone`, `SetChildren` edit the profile.

Rules on the page: one first-visit number per week; numbers for the same weekday next week open
daily at 09:00.

### 4.2 体检报告 / 检验报告 / 检查报告 (port 8080, `/hospital`)

```
portal → appSysRedir.do?appId=<healthRecord|laboratoryScience|laboratoryScienceR>
→ http://222.29.72.252:8080/hospital/portalSSOLogin.do?moduleID=<id>&token=<T> → 302 + JSESSIONID
   → /hospital/#/health/healthList | #/laboratoryScience/laboratoryScienceList/Lis (检验) | …/Ris (检查)
```
AngularJS; calls are `POST` with query parameters and the `JSESSIONID` cookie.

**Second factor wall.** Every report page first calls
`GET /hospital/ctrl/account/getCheckCodePass.do` → `{ checkCodePass: false, otpBind: true,
mobileMask: "136****xxxx" }` and asks for the IAAA 手机令牌 (`otpBind true`) or an SMS code
(`otpBind false` → `POST sendSMSCode.do`). The research stopped there; no code was entered.

| Call | Notes |
|---|---|
| `POST /hospital/ctrl/account/validOTPCode.do?otpCode=<6 digits>` | from JS; sets `checkCodePass` for the session |
| `POST /hospital/ctrl/account/sendSMSCode.do` · `validSMSCode.do?smsCode=` | SMS variant (from JS) |
| `POST /hospital/isUserLogged.do` | `{ success, userId, userName, accessFromApp }` |
| `POST /hospital/ctrl/health/listAllDirs.do` | years with 体检 reports `rows: [{ name: "2026" }, …]` |
| `POST /hospital/ctrl/health/listAllFiles.do?year=` | `rows: [{ key, … }]`; the date is the 8-digit run in `key` (from JS) |
| `GET /hospital/ctrl/health/downloadFile.do?year=&key=&_rand=` | the PDF (from JS) |
| `POST /hospital/ctrl/laboratoryScience/listAllFiles.do?type=Lis\|Ris&startDate=YYYYMMDD&endDate=YYYYMMDD` | 检验 (Lis) / 检查 (Ris); `key` = `<a>_<b>_<YYYYMMDD>_…` (from JS; a dashed date answers 「起始日期格式不对」) |
| `GET /hospital/ctrl/laboratoryScience/downloadFile.do?type=&key=&_rand=` | the PDF (from JS) |

Note: `listAllDirs.do` answered before the OTP step (it returned the list of years), so the gate
may be enforced per call rather than per session. It was not probed further. An app that holds the
user's TOTP secret can pass the gate with `validOTPCode.do` the same way the user would.

### 4.3 智能导诊 (`zhdz`)

`https://zhdz.w.pku.edu.cn/` (Vue). The portal 302s straight to it with no token; it is anonymous.
A chat that maps symptoms to departments:
```
POST /api/v1/daozhen-chat   (JSON, header X-Custom-Header: foobar)
{ userId: "user_<ms>", chatType: "normal"|"options"|"addition", query, addition, symptom: [values],
  age: 5|10|…|80 (bucket upper bound), sex: "male"|"female" }
→ { chatType: "normal"|"addition" → content (text)
            | "options" → symptomOptions: [{ symptomName, value }] (ask again with chatType "options")
            | "link" → links: [{ linkName, url }], conversationId }
POST /api/v1/daozhen-feedback-choose { userId, conversationId, feedback: 1|0 }
```
**Broken on 2026-11-28:** both test questions answered `500 Internal Server Error`. It is not a
booking system (no slots, no appointments); the links point to department pages.

---

## 5. 我要报修 (`wxsp.pku.edu.cn/bxsp2020`)

`repair` is a portal page (`#/biz/repair`) with four links: 校园环境与后勤报修平台 (`appId=bxsp`),
网络报修 (phone only), 万柳报修 (`appId=wl_bxsp`), 200号校园报修 (`appId=cp_bxsp`). The main one:
```
appSysRedir.do?appId=bxsp → http://wxsp.pku.edu.cn/bxsp2020/ssoLogin.do?appID=hq_bxsp&token=<T>
→ 307 https → 302 /bxsp2020/ctrl/index.jsp;jsessionid=… + JSESSIONID
```
Off campus: reachable. AngularJS (`REQUEST_URL_BXSP = /bxsp2020`); POSTs with query parameters.

There are no categories or location lists: the form is free text.

| Call | Returns |
|---|---|
| `POST /bxsp2020/ctrl/sheet/retrPrivateSheets.do?personId=<xh>&status=all` | `{ success, results, rows: [Sheet] }` (empty for this account; it also answered with an empty `personId`) |
| `POST /bxsp2020/ctrl/sheet/getSheetInfoBySheetId.do?sheetId=` | one request (from JS) |

Submit (from JS, not exercised): `POST /bxsp2020/ctrl/sheet/submitPersonalApply.do`, multipart:
`applyResource=微信`, `applyPersonId=<xh>`, `applyName=<name>`, `applyCellphone=<phone, required>`,
`applyContactphone=<other phone>`, `applyAddress=<详细地址, required>`, `applyContent=<≤200 chars,
required>`, `applyPicture=<optional JPEG, resized by the page>` → `{ success }`. The worker-side
calls (`retrWorker*`, `orderSheetByWorker`, `acceptSheetByWorker`, `finishSheetByWorker`,
`rejectSheetByWorker`) are staff-only. `/bxsp2020/getUserInfo.do` (referenced by the JS) is 404.

---

## 6. publicQuery (`portal.pku.edu.cn/publicQuery`): 人员查询, 讲堂购票

```
appSysRedir.do?appId=portalPublicQuery&p1=<personQuery|pkuhallTicket>
→ /publicQuery/ssoLogin.do?moduleID=<…>&token=<T> → 302 + JSESSIONID
```

### 6.1 人员查询

| Call | Returns |
|---|---|
| `GET /publicQuery/ctrl/common/util/retrDeptList.do` | 354 units `rows: [{ id: "00004", jc, name: "物理学院" }]` |
| `POST /publicQuery/ctrl/common/personQuery/query.do` JSON `{ nameAbbr, deptId, deptName, name, personType }` | `{ success, results, msg, rows: [{ personId, personName, deptName, personType }] }`. Needs `deptId` or `name`. `personType`: 在职, 离退, 博士后, 劳动合同制, 本专科学生, 硕士生, 博士生 |
| `GET /publicQuery/ctrl/common/personQuery/getPrevResult.do` | the last search, same shape |
| `GET /publicQuery/ctrl/common/personQuery/getQueryRole.do` | `{ success: false }` for a student → no detail page |
| `GET /publicQuery/ctrl/common/personQuery/showDetail.do?seqNo=<row index>` | `items` (phone, office, …); **staff only** |

So a student gets name, unit and category only; no contact data.

### 6.2 讲堂购票

`ssoLogin.do?moduleID=pkuhallTicket` → `ctrl/common/pkuhall/redirectToTicketBook.do` → a static page
(`#/pkuhall/ticket`) that only shows a QR code: 「微信扫描二维码，关注"北大讲堂票务"，购买电影和演出票」.
There is no show list, availability or order API behind the portal; ticketing lives inside the
WeChat official account.

---

## 7. 北大网盘 (`pkuPan`)

The portal sends `http://disk.pku.edu.cn/sso?token=<T>` (502 on 2026-11-28); it is the AnyShare
deployment that pkucli `crates/disk` already signs into through IAAA (`app_id=anyshare`).
