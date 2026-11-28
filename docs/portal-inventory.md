# Info-portal app inventory (2026-11-28)

Source: `portal2017/account/retrBizCenterAll.do` (128 apps visible to a student account) and the
portal's own usage ranking `bizcenter/userlog/getUserAccStat.do` (visits, 2026-10-29 → 11-28; top 20
only) plus its top search keywords. "Covered" = already in pkucli and/or a pku-harness plugin.

## Top 20 by visits (30 days)

| # | App (portletId) | Visits | Status |
|---|---|---|---|
| 1 | 我的邮箱 (mail) | 207,848 | covered: pkucli `mail`, plugin `mail` |
| 2 | APP-付款码 (payCode) | 178,946 | covered: plugin `wallet` (付款码), pkucli `campuscard` |
| 3 | 校园卡 (cardM) | 176,899 | covered: `wallet`, `campuscard` |
| 4 | APP-我的 (Mine) | 128,658 | app chrome, n/a |
| 5 | 教学网 (jxwBB) | 120,210 | covered: `courses`, pkucli `course` |
| 6 | **学生预约访客 (sadEpiVisitorAppt)** | 97,997 | **not covered** |
| 7 | APP-手机令牌 (optCode) | 96,822 | covered: plugin `authenticator` (TOTP) |
| 8 | **网上办事大厅 (process)** | 61,203 | **not covered** (171 workflows) |
| 9 | **智慧场馆 (venues)** | 50,174 | in progress (read + booking hand-off) |
| 10 | APP-扫一扫 (scanCode) | 48,119 | n/a |
| 11 | 教工预约访客 | 43,372 | staff only |
| 12 | APP-校内公告 (announcement) | 37,539 | covered: plugin `notices` (portal notices not yet) |
| 13 | 财务部经费 (projFin) | 35,727 | staff mostly; `finance` covers personal income |
| 14 | 我的课表 (coursetable) | 23,708 | covered: `timetable`/`course-sync` |
| 15 | 我的成绩 (myscores) | 23,392 | covered: `grades` |
| 16 | APP-认证码 (authCode) | 23,282 | n/a |
| 17 | 空闲教室 (freeclassroom) | 20,971 | covered: `classrooms`, pkucli `portal free-classroom` |
| 18 | 个人收入 (income) | 20,851 | covered: `finance` |
| 19 | **人员查询 (personQuery)** | 19,616 | **not covered** |
| 20 | **新燕园班车预约 (processBiz_473)** | 19,229 | timetable only (`shuttle`); **booking not covered** |

Top searches include 预约 16.9k, qoder 12.8k, 班车 5.7k, 体测 3.0k, i看牙 3.0k, 体检 2.8k, 浴卡 2.6k,
退课 2.2k, 三院 2.2k, 网盘 2.1k, 入校 1.6k, 智慧场馆 1.5k, 清华 1.4k, 饭小北 1.3k, 树洞 0.9k.

## Student-relevant apps not covered yet

| Area | Apps |
|---|---|
| Access & booking | 学生预约访客, 新燕园班车预约, 学生出入校, 新燕园学生预约, 会议场馆查询 |
| Health (校医院) | i看牙 (牙科预约), 智能导诊, 体检报告, 检验报告, 检查报告, 三院门诊便捷报销, 就近医院申请, 学生心理健康 |
| Life & logistics | 我要报修, 讲堂购票 (百周年讲堂), 水电暖缴费 / 新燕园缴电费 (wallet has only a guide), 校园卡招领, 车辆送站 |
| Study & admin | 网上办事大厅 (forms), 学工部业务, 研究生院业务, 考试中心成绩查询 (四六级), 专四专八报名, 海外学习项目, 课程介绍, 导师介绍, 学位论文提交, 离校 |
| Directory & tools | 人员查询, 规章制度库, 正版软件, 北大网盘 (pkucli `disk` only), 云学堂 / 燕云直播 |
| AI | 饭小北 / 小北 / 小北智学 (in progress), 北大问学, DeepSeek, Qoder (额度申请), 大模型试验场, medseek, Xplore, AI4S |

## Skipped (staff / admin / niche)

党费, 智慧党建, 组织工作, 网上办公, 设备管理, 试剂管理, 大型仪器共享, 采购进程, 公房管理, 收费立项,
基金会经费, 收费平台管理, 等保定级, ASec 安管平台, 短信平台, 融媒体, 继续教育, 离退休管理, 外国专家管理,
党代表提案, 学科项目审核, 档案管理, 户口管理, 数据共享 API, 智能合同管理.
