---
name: people
description: "人员查询 (portal.pku.edu.cn/publicQuery) CLI。当用户问 某人是哪个院系/单位的、查一个人在不在校（按姓名或单位）、某院系有哪些人、学校有哪些单位/部门 时使用此 skill。学生账号只能看到姓名、单位、类别（在职/离退/博士后/劳动合同制/本专科学生/硕士生/博士生），看不到电话和办公室，不要承诺能查联系方式。报修用 repair，邮箱通讯录用 mail。Also use when dealing with portal appId=portalPublicQuery&p1=personQuery, `/publicQuery/ctrl/common/personQuery/query.do` or `retrDeptList.do`."
version: 1.0.0
---

# people - 人员查询 CLI

Client for the portal's 人员查询 (`portal.pku.edu.cn/publicQuery`): search the university directory by name and/or unit. Reachable off campus. Read-only.

## Safety rules

- Search is read-only. A student account gets name, unit and category only; the detail page (`showDetail.do`, phone / office) is staff-only and is not used. Do not promise contact data.
- Searches return real people: query only what the user asked for and do not compile lists across searches.
- Never ask for or handle the password: credentials come from the OS keyring (`info-auth store`) or `PKU_USERNAME` / `PKU_PASSWORD`.

## Architecture

- **Crate**: `crates/campus-services/` (bin `people`, module `src/people.rs`; shares the lib with `repair`); protocol in `docs/portal-services-api.md` §6.1
- **Auth**: IAAA `portal2017` → portal → `appSysRedir.do?appId=portalPublicQuery&p1=personQuery` → `/publicQuery/ssoLogin.do?moduleID=…&token=` → `JSESSIONID`. 401 / redirect / login-page HTML → one silent re-login.
- **API**: `GET /publicQuery/ctrl/common/util/retrDeptList.do` (354 units `{id, jc, name}`; the CLI resolves a unit by full name, then abbreviation, then substring) and `POST /publicQuery/ctrl/common/personQuery/query.do` JSON `{nameAbbr, deptId, deptName, name, personType}` → `{ success, results, rows: [{personName, deptName, personType}] }`. Needs a name or a unit.

## Key Source Files

- `src/lib.rs` — both Clap CLIs and dispatch
- `src/session.rs` — shared portal sign-in for both services
- `src/api.rs` — HTTP with one re-login
- `src/parse.rs` — pure parsers (units, unit resolution, query body, people) with unit tests on `fixtures/`
- `src/people.rs` — subcommands

## CLI Commands

| Command | 用途 |
|---------|-----|
| `login -p` / `status` / `logout` | 登录 / 状态 / 退出 |
| `search [姓名] [-u 单位] [-c 类别] [-n 30]` | 按姓名和/或单位查人（至少给一个）；显示总人数，超出 `-n` 的要加条件缩小 |
| `units [名字]` | 单位列表（可按名字过滤），用来确认单位的写法 |

## Typical Agent Flows

```bash
people search 张三 -u 物理学院
people search -u 物理学院 -c 本专科学生 -n 10
people units 学院
```

## Development Notes

- 所有文案中文；错误用 `anyhow::Result` + `.context("中文描述")`
- State in `~/.config/info/people/`
