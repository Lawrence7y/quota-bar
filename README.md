# quota-bar

轻量级 **Windows 任务栏 AI 套餐额度显示条**（Rust / 原生 Win32，单二进制，无运行时依赖）。

把各家 AI 编程套餐的**三窗口用量**（5小时 / 周 / 月已用百分比）和**金额类余额**（¥ / $ / credits）直接嵌在任务栏上：

```
● MiMo 63% · GO 3% · AGY 0%
```

点击弹出面板查看每家详情（三窗口 + 重置倒计时 + 余额 + 账号）；右键是完整菜单。

界面采用「石墨清单」：详情面板使用石墨灰实底、24 DIP 连续圆角、白色文字和独立 ClearType 字体；供应商与账号在左侧，额度、余额及其实际更新时间在右侧。面板设计宽度为 460 DIP、高度上限为 560 DIP，长清单通过滚动浏览。任务栏上的套餐不绘制容器框或图标底板，使用真实供应商图标、加粗文字及更醒目的进度色；状态栏不显示更新时间。全部 16 个供应商条目（含自建 WorkBuddy 网关与本机 magpie 网关）均内嵌图标，错误与等待状态也保留供应商标识。

任务栏内嵌模式保持透明；没有原生任务栏的屏幕使用统一石墨灰底的浮动额度条，并启用 ClearType，保证浅色窗口或壁纸上的文字清晰。浮动模式也不绘制单个套餐的边框。

面板底部可直接调整字号、刷新间隔及打开供应商菜单；顶部「刷新」立即请求更新。更新时间取自各账号的抓取记录，不随重绘改变；重置倒计时接在更新时间后面，与额度数值同行显示，节省竖向空间。长清单可用鼠标滚轮浏览，标题和控制区保持可见，面板不会遮挡打开它的额度条。点击面板内容不会关闭，点击外部或按 Esc 关闭。

## 安装

从 [Releases](https://github.com/Lawrence7y/quota-bar/releases/latest) 下载 `QuotaBar-Setup-*.exe`（Inno Setup 打包）；也可自行 `cargo build --release`。

## 特性

- **任务栏原生嵌入**：`WS_CHILD + SetParent(Shell_TrayWnd)`，不是悬浮窗、不是托盘图标；按托盘图标簇位置自适应宽度，**左右可停靠、永不遮挡托盘图标**；Explorer 崩溃 1 秒内自愈。
- **多屏**：每块显示器的任务栏各嵌一条（含 `Shell_SecondaryTrayWnd` 枚举），可在菜单切回「仅主屏」；Per-Monitor V2 DPI，混合缩放/负坐标副屏均正确。
- **低内存**：无 tokio / 无 GUI 框架，阻塞 HTTP + 单轮询线程 + GDI 绘制；`opt-level=z` + LTO + strip + 静态 CRT，常驻约 20–30 MB，空闲 CPU ≈ 0。
- **完全独立的凭证体系**：密钥存 Windows 凭据管理器（DPAPI 文件兜底），OAuth 自带登录，不依赖任何第三方工具的配置目录。
- **每家都能多账号**：同一个 provider 可添加任意多个账号（API key / Cookie 直接加；Antigravity / Codex 走浏览器登录），每个账号**各自独立抓取、独立成行**，可在菜单里**逐账号勾选是否显示在状态栏**。同一家多账号时状态栏标签和托盘悬浮提示会带上**账号短标签**（邮箱 @ 前段截 4 字，如 `AGY·ye26`），一眼区分是哪个号。
- **Antigravity 额度分组**：把 Gemini 模型、第三方模型（Claude / GPT）、Gemini4（Argon）三种额度**分池显示**，可在菜单「供应商管理 → Google Antigravity → 额度分组」**逐池勾选是否显示**。Gemini / 第三方各含 5 小时 + 周两窗，Gemini4 只有周窗；状态栏上**每个账号 × 每个池是一个独立模块**（模块内 5h / 周两根血条），**可直接拖动**：拖到另一个模块上换位、拖到另一台显示器的任务栏上分屏显示（如 Gemini 额度放主屏、第三方放副屏）。隐藏的池不参与顶层"最紧张"数值与低额度告警。
- **菜单分工明确**：右键「**供应商管理**」只列**已添加**的供应商（点进去逐账号勾选 / 添加 / 移除）；「**添加供应商**」列出全部供应商（点开＝再加一个账号或登录）。没添加过的既不进管理列表也不上条。
- **过期套餐自动隐去**：上游明确告知套餐已过期（MiMo `tokenPlan/detail.expired`、StepFun `subscription.expired_at` 已过）时整行不上条/不进面板（`config.json` 的 `hide_expired_plans: false` 可关掉）。
- **凭据失效会提醒**：Cookie / 会话过期时弹一次托盘气泡（含更新指引），恢复后再次失效会重新提醒 —— 不用自己盯着才发现额度不更新了。
- **套餐 + 金额双模型**：缺失数值一律 `None`，绝不默认填 0（0% 是合法观测值，只能来自上游）。

## 支持的额度来源

| Provider | 套餐三窗口 | 金额余额 | 凭证 |
|---|---|---|---|
| 小米 MiMo（大陆） | ✅ | ✅（需平台 cookie） | 平台 Cookie（多账号） |
| 小米 MiMo（新加坡） | ✅ | — | 平台 Cookie（多账号） |
| OpenCode Go | ✅ | 视响应（useBalance 标志） | API key（多账号） |
| Google Antigravity | ✅ | ✅ credits（视响应） | **OAuth 登录（多账号）** |
| ChatGPT / Codex (OpenAI) | ✅ 5小时 / 周 | ✅ credits（视响应） | **OAuth 登录（多账号）** |
| 智谱 GLM / Z.AI | ✅ | ✅ credits | API key（多账号） |
| Kimi Code | ✅ | — | API key（月窗另需 cookie） |
| Command Code | ✅ | — | API key（多账号） |
| DeepSeek | — | ✅ 余额 | API key（多账号） |
| OpenRouter | ✅ | ✅ 余额 | API key（多账号） |
| 阶跃星辰 StepFun | ✅ 5小时 / 周 / 套餐 Credit 月池 | ✅ 余额（¥） | 平台会话 Cookie（多账号） |
| **自建 WorkBuddy 网关**（workbuddy2api） | — | ✅ 积分池合计 + 今日消耗 + cr/1M tok | 面板 api_key（网关地址可配） |
| **本机 magpie 网关** | ✅ 按上游窗口归槽 | ✅（面板明细） | **无需凭据**（接口只听回环） |

> 首期核心为 MiMo / OpenCode Go / Antigravity（默认启用）；其余在配置中按需启用。
> Claude / Grok 预留于模型层（可录入凭据，但上游额度接口尚未接入）。

## 构建

```powershell
cargo build --release     # 需要 Rust 1.88+（edition 2024 + let-chains）与 MSVC 工具链
cargo test                # 367 个单测，全部离线可跑（含真实开窗的输入框测试与真 HMENU 菜单结构回读）
                          # 另有 5 个 #[ignore]：需真机 Edge/Chrome 的 CDP 抓 Cookie 用例
```

产物：`target\release\quota-bar.exe`（静态 CRT，单文件，可直接拷走）。

## 使用

```text
quota-bar                    启动（任务栏内嵌条 + 托盘）
quota-bar json               抓一轮并打印 JSON（调试 / 与 dsh 插件比对）
quota-bar providers          列出全部 provider id（含凭据形态）
quota-bar setkey <id> <key|->  设置 API key（覆盖为唯一账号并启用；`-` = 从 stdin 读）
quota-bar setcookie <id> <cookie|->      设置平台 Cookie（同上；`-` = 从 stdin 读）
quota-bar addaccount <id> <key|cookie|-> [账号名]   追加账号（多账号；`-` = 从 stdin 读）
quota-bar rmaccount <id> <账号id|前缀>             移除账号
quota-bar setkey|setcookie <id> --delete           删除该 provider 的全部账号
quota-bar enable <id> / disable <id>
quota-bar login <id>                   OAuth（antigravity / chatgpt）或网页登录（mimo / step）
quota-bar logout <id>                  OAuth 活动账号登出
quota-bar accounts <id>               列出账号（* = 活动账号）
quota-bar switch <id> <aid>           切换活动账号（OAuth 类）
quota-bar baseurl <url>               设置自建网关地址（workbuddy，默认 192.168.1.68:7863）
quota-bar enable magpie               启用本机 magpie 网关额度（无需凭据）
quota-bar --help
```

示例：

```powershell
quota-bar setcookie mimo "<平台 cookie>"   # 小米 MiMo（平台接口只认 Cookie）
quota-bar addaccount mimo "<另一个号的 cookie>" "小号"   # 同一家多账号
quota-bar setkey opencode-go sk-xxxx       # OpenCode Go
quota-bar login antigravity                # 浏览器授权（回环 127.0.0.1:51121，支持粘贴回调兜底）
quota-bar login chatgpt                    # OpenAI/ChatGPT 授权（codex 为兼容别名）（回环 localhost:1455）
quota-bar accounts codex                   # 看已登录的账号
quota-bar enable deepseek                  # 启用 DeepSeek 余额
quota-bar                                  # 开跑
```

### 菜单（右键条 / 托盘图标）

```text
显示额度条 / 位置 / 多屏显示 / 字号 / 样式 / 轮询间隔 / 立即刷新
─────────────────────────────────────────────
供应商管理 ▸          只列**已添加**的供应商
    小米 MiMo ▸
        ✓ 在状态栏显示          （该供应商总开关）
        ✓ 主号 / ✓ 备用        （逐账号勾选：决定它上不上条）
        ＋ 添加账号…（Cookie）  （再添一个号：粘贴新 Cookie）
        移除账号 ▸ 主号 / 备用
    Google Antigravity ▸  ✓ 在状态栏显示 / ✓ 邮箱 ● / ＋ 登录新账号 / 移除账号 ▸
                            额度分组 ▸  ✓ Gemini 模型（5小时 + 周） / ✓ 第三方模型（5小时 + 周） / ✓ Gemini4 模型（周）
添加供应商 ▸          全部 16 家（✓ = 已添加；点开＝再加一个账号或登录）
─────────────────────────────────────────────
低额度气泡通知 / 开机自启 / 退出
```

### 环境变量（免配置兜底，keyring 未设时按序查找）

| Provider | 变量 |
|---|---|
| 小米 MiMo | `XIAOMI_MIMO_API_KEY` / `MIMO_API_KEY` / `MI_MIMO_API_KEY` / `XIAOMI_API_KEY` |
| 小米 MiMo SG | `XIAOMI_MIMO_SG_API_KEY` / `MIMO_SG_API_KEY` / … |
| OpenCode Go | `OPENCODE_GO_API_KEY` / `OPENCODE_API_KEY` |
| MiMo 平台余额（可选） | `MIMO_USAGE_COOKIE`（platform.xiaomimimo.com 的 Cookie，DevTools → Network → `/api/v1/balance`） |
| 阶跃星辰 StepFun | `STEPFUN_OASIS_TOKEN`（platform.stepfun.com 的 `Oasis-Token` cookie 值） |
| 智谱 / Z.AI | `GLM_API_KEY` / `ZHIPU_API_KEY` / `ZAI_API_KEY` …（`quota-bar providers` 查看） |
| DeepSeek / OpenRouter / Kimi / Command Code | `DEEPSEEK_API_KEY` / `OPENROUTER_API_KEY` / `KIMI_API_KEY` / `COMMAND_CODE_API_KEY` … |
| Kimi 月窗（可选） | `KIMI_AUTH_COOKIE`（`kimi-auth` cookie） |
| 自建 WorkBuddy 网关 | `WORKBUDDY_API_KEY`（面板 `api_key`）/ `WORKBUDDY_BASE_URL`（网关照址，覆盖配置） |
| 本机 magpie 网关 | `MAGPIE_BASE_URL`（网关地址，覆盖配置；默认 `http://127.0.0.1:3425`） |
| Google Antigravity（OAuth 凭据） | `QUOTABAR_GOOGLE_CLIENT_ID` / `QUOTABAR_GOOGLE_CLIENT_SECRET`（**必填**，见下方说明） |

## 接入自建 WorkBuddy 网关（workbuddy2api）

把网关背后账号池的积分总览直接放到任务栏上：

```
● MiMo 63% · GO 3% · [WB logo] 余额 46963 cr / 今日 84.36 cr / 1M tok 1.77 cr
```

- **一条聚合行**：余额 = 池内全部上游账号的积分合计（`credits` 单位，不做汇率换算）；今日消耗与「每兆 token 积分」来自网关用量接口。
- **详情面板**逐段展开：余额、账号池健康（`10 / 10 健康`）、今日消耗、今日 token 量，以及**每个上游账号**一行的余额 / 今日消耗 / 异常状态（禁用、冷却中、今日未签到都会标红）。
- 网关没有 5小时/周/月的重置语义，所以三窗口恒为空，**不参与低额度百分比告警**。
- 数据来源是网关的面板 API（`/panel/api/overview` 与 `/panel/api/usage`，Bearer = 面板 `api_key`）。用量拿不到时只少几行派生指标，余额照常显示。

```powershell
quota-bar setkey workbuddy <面板 api_key>          # 写进凭据管理器
quota-bar baseurl http://192.168.1.68:7863         # 网关地址（默认就是它，换实例时才需要）
quota-bar json | Select-String workbuddy           # 核对抓取结果
```

配置项：`config.json` 的 `workbuddy_base_url`（空 = 内置默认）；环境变量 `WORKBUDDY_BASE_URL` 优先级最高，便于临时指向另一个实例。

> **传输安全提示**：内置默认是明文 `http://`（局域网自建网关）。面板 `api_key` 等于网关管理员凭据，
> 会以 `Authorization: Bearer` **明文过网**；仅建议在可信局域网这样用。公网/不可信网络请给网关启用 TLS
> （`https://` 地址）或走 SSH 隧道。程序会在首次抓到非回环 `http://` 网关时往 `debug.log` 写一条提示，
> `quota-bar baseurl` 设置明文远程地址时也会在 stderr 警告。

## 接入本机 magpie 网关

magpie 自己就在调度一批上游账号（ChatGPT/Codex、Qoder、MiniMax Code …），并把每个账号的额度窗口汇总在一个**只听回环、无需凭据**的接口 `GET {base}/v1/magpie/quotas` 上。

```
● [Q] 166*·余额 3092 cr      ● [M] 4945·余额 800 cr
     190*·余额 1900 cr            Mini·余额 800 cr
```

- **无需凭据**：启用即"已添加"（`quota-bar enable magpie`，或右键「添加供应商 → magpie 网关」）；网关地址默认 `http://127.0.0.1:3425`，可用 `config.json` 的 `magpie_base_url` 或环境变量 `MAGPIE_BASE_URL` 覆盖。
- **Codex/GPT 账号独立成格**：每个账号一个紧凑格，上方显示 5 小时额度、下方显示周额度，两行都带进度条；每格可单独拖到另一块屏幕，也可拖到另一格上换序。
- **magpie 双屏不重复**：Codex 账号格与 Qoder 等品牌模块会分配到可用屏幕；同一账号/品牌默认只出现在一块屏上，可拖动到目标屏调整。
- **其它品牌按额度类型排版**：Qoder 等纯积分账号仍按账号纵向排列；时间窗口账号按窗口行显示。
- **逐账号开关**：右键「供应商管理 → magpie 网关」逐账号勾选是否显示（账号表来自网关最近一轮抓取，隐藏的账号仍可勾回）；也可手改 `config.json` 的 `display_accounts`。
- **窗口归槽**（本程序只有 5小时 / 周 / 月三槽）：
  1. **积分型窗口**（`unit: credits` / 名称含 credit）**永不占槽** —— 积分池没有 5h/周/月的重置语义；
  2. 窗口名带时间语义 → 直接归槽（`5 hours` → 5小时，`7 days` / `week` → 周，`month` / `30 days` → 月）；
  3. 名称无时间语义 → 按 `resetsAt` 距今归槽（≤12h → 5小时，≤10 天 → 周，其余 → 月），没有重置时刻 → 月；
  4. `aside: true` 的明细窗口（`Credits` / `Add-on credits`）不占槽；
  5. 同槽多个窗口取已用更高者。
- **纯积分套餐走余额式显示**（Qoder CN / MiniMax Code 这类只有积分窗口的账号）：与自建 WorkBuddy 网关同款 —— 条上 `余额 3092 cr`，不画血条、不参与低额度百分比告警。剩余积分 = `limit - amount`（上游 `amount` 是**已用**量），没有 `amount` 时用 `limit × remaining%`，再没有就回落上游余额串；取不到就不显示余额（绝不填 0）。账号同时还有时间窗口时（Codex）仍按血条显示，积分窗口只进面板。
- **面板明细**：每个窗口另存一行（窗口名 + 上游 `display` 原文，如 `Total credits 1918 / 5000 credits`），余额串与 Codex 重置券也只进面板 —— 条上不重复占宽度。
- **网关没运行**时该供应商是一行 `http` 错误（"magpie 网关未运行或不可达"），不影响其它家。

```powershell
quota-bar enable magpie                 # 启用（无需凭据）
quota-bar json | Select-String magpie   # 核对抓取结果
```

## 配置与数据

- 配置：`%LOCALAPPDATA%\QuotaBar\config.json`（轮询间隔、左右停靠、多屏开关、字号、各 provider 开关与**账号表**、账号显示白名单、Antigravity **额度分组开关** `display_quota_groups`、`hide_expired_plans`、低额度提醒阈值/重发周期、开机自启）
- 密钥/会话：Windows 凭据管理器（服务名 `quota-bar`），回退 `%LOCALAPPDATA%\QuotaBar\secrets\*.bin`（当前用户 DPAPI）；多账号的每个账号一条（`provider/<id>/api-key/<账号id>`、`provider/<id>/cookie/<账号id>`），OAuth 账号表在 `session/<id>`
- 账号显示白名单 `display_accounts`：键 = `"<provider>:<账号id>"`；`null` = 全部显示。旧格式（裸 id，只表达 Antigravity 意图）**自动兼容**——只作用于 AGY，菜单勾选一次即整份重算为新格式
- 日志：`%LOCALAPPDATA%\QuotaBar\debug.log`（1 MiB 轮转，发布版常开）

菜单改动即时生效（写盘 → 下一轮轮询热重载 → 重绘）；CLI 改动同样在运行中热生效。

## 低额度提醒

任一窗口「剩余 ≤ 阈值」（默认 10%）→ 托盘气泡告警；恢复后再次跌破立即重告，持续低迷按重发周期（默认 30 分钟）重复。阈值与周期在 `config.json`（`low_threshold_percent` / `resend_minutes`）。

## 架构与致谢

| 模块 | 来源 |
|---|---|
| 任务栏嵌入 / heal / 多屏扩展 / GDI 绘制 / 托盘 / 菜单 | 作者自己的 `D:\Project\blue\bt-battery-bar`（MIT） |
| 三窗口解析规则 / 各家端点 / OAuth（PKCE + 回环 + 刷新） | `dsh-plugin-subscriptions`（MIT，github.com/V1ki/dsh-plugin-subscriptions） |
| 数据模型（套餐/金额双轨、缺失不填 0）/ 凭据存储 / 智谱·DeepSeek·OpenRouter 解析 | 作者自己的 `D:\Project\win`（Quota Lens） |

线程模型：UI 线程（Win32 消息循环 + 1s 自愈心跳）× 轮询线程（`recv_timeout` 阻塞，到点/kick 触发，并行抓取写 `SnapshotStore` + 脏标记）× 每 provider 抓取线程（每轮瞬态）。登录流程跑在独立后台线程，结果 `PostMessage` 回主线程。

## 许可证

本项目以 **MIT** 发布，见 [`LICENSE`](LICENSE)。

移植/参考的第三方 MIT 代码（`bt-battery-bar`、`dsh-plugin-subscriptions`、Quota Lens）
与**供应商商标图标**的归属声明见 [`THIRD-PARTY.md`](THIRD-PARTY.md)——`assets/logos/*.png`
是各服务商标识，不随 MIT 授权，再分发前请自行确认使用条款。

> **Antigravity 登录需要自备 Google OAuth 凭据。** 本仓库不内置任何 OAuth 客户端凭据（0.1.x 曾硬编码第三方凭据，已因合规风险移除）。使用 `quota-bar login antigravity` 前请先设置上表两个环境变量，否则会明确提示凭据缺失；已有 refresh token 的账号不受影响。

## 已知限制

- OpenCode `/zen/go/v1/usage` 与 MiMo `/v1/usage` 无官方样例，字段以 dsh 解析器接受集为准；余额字段（如有）解析不到时不显示，宁缺毋滥。
- **MiMo 平台会话是服务端短寿命 token**（`api-platform_serviceToken`）：过期后上游回 401 + loginUrl，客户端**无法自行续期**（无刷新端点，SSO 的 passport cookie 在 account.xiaomi.com 域下、跨域取不到）。条/面板会明确提示，按提示在「供应商管理 → 小米 MiMo → 添加账号…」重新粘贴新 Cookie 即可恢复。
- **StepFun 的额度只能走控制台会话**（`Oasis-Token`，API key 会被服务端 403 `api key not permitted for this method`）。会话段 30 分钟、设备段 30 天；程序在临近过期与 401 时各自动调一次 `RefreshToken`（无需密码）并把新 cookie 写回凭据管理器 —— 只要每半小时内跑过一轮，会话就能一直续下去；设备段满 30 天需重新登录粘贴。上游对"套餐不含的配额"返回 `0`（不是"已用完"），这类窗口整行隐藏，不会显示成 100%。
- Win11 副屏需开启「任务栏 → 在多个显示器上显示任务栏」才会存在 `Shell_SecondaryTrayWnd`；未开启时自动降级为仅主屏。
- Claude / Grok 尚未接入额度接口（可录入凭据，抓取侧给"尚未接入"提示）；「Cloud Code / Step」待确认具体产品后接入。
- 菜单里每个 provider 最多显示 6 个账号槽（超出用 `quota-bar accounts` 查看/管理）。

## ChatGPT 登录与 MiMo / Step 排查

- 右键任务栏额度条或托盘 → **添加供应商 → ChatGPT / Codex (OpenAI)（登录）**，在浏览器完成授权。也可执行 `quota-bar login chatgpt`；旧的 `login codex` 仍有效，沿用同一账号存储。
- 此项显示的是 ChatGPT 账号的 **Codex 订阅额度**（5 小时、周与 credits，以上游实际返回为准），不能据此推断 ChatGPT 网页聊天各模型的剩余消息数。登录后自动启用并加入当前账号显示列表。
- 若 Codex 菜单仍要求 API Key，正在运行的是旧版程序。退出旧实例后替换已安装的 `quota-bar.exe`，再启动新版。
- MiMo 和 Step 查询套餐需要平台会话 Cookie。只有 API Key 或仅勾选启用时，额度无法查询。右键 **添加供应商**，选择相应平台的「网页登录」，也可选「手动粘贴 Cookie」；已添加账号还需在 **供应商管理** 勾选显示。
- MiMo 手动配置：登录 [平台](https://platform.xiaomimimo.com)，F12 → Network → 选择平台 `/api/` 请求 → 复制 Cookie **请求头的值**。不要复制响应 Set-Cookie，也不要粘贴 API Key。会话失效时需重新登录并更新 Cookie。
- Step 手动配置：登录 [平台](https://platform.stepfun.com)，F12 → Application → Cookies → 复制完整 `Oasis-Token` 的值，也接受包含该字段的整条 Cookie。程序从令牌解析设备 ID，并尝试自动续期；身份已失效或设备段过期时需重新登录并更新令牌。认证重试最多一次，续期后的额度、套餐和余额查询共用新令牌。
- 可用 `quota-bar json` 检查 `error` / `message`。`no-cookie` 表示没有可读取的凭据；`auth` 表示会话失效；接口可达不代表账号授权有效。不要把 Cookie、令牌或完整凭据贴到日志或问题报告中。

## 网页登录与显示内容选择

MiMo / MiMo 新加坡 / Step 的「添加供应商」入口现在提供**网页登录**：程序打开专用 Edge（找不到时尝试 Chrome）登录窗口，你在窗口中完成平台登录后，程序自动取得会话并验证额度接口，再保存到 Windows 凭据管理器并启用账号。关闭窗口可以取消，五分钟未完成则超时。仅访问程序新建的专用浏览器配置，不读取你日常浏览器的登录资料。

此方式免去手动复制 Cookie，**底层仍是平台会话认证**。Step 官方 Step Code OAuth 返回模型调用凭据，目前未确认有对应的公开套餐额度查询接口，所以本版使用网页登录会话。会话失效时重新选择「添加账号…（网页登录）」；Step 在可续期时仍会自动刷新。已添加的供应商在管理菜单中保留「手动粘贴 Cookie…」备用入口，也仍支持 `setcookie` / `addaccount` 命令。命令行可执行 `quota-bar login mimo` 或 `quota-bar login step`。

右键 → **供应商管理 → 对应供应商 → 显示内容**，选择：

- **套餐额度和余额**：两种都显示（旧配置默认保持此行为）。
- **仅套餐额度**：显示套餐窗口，隐藏金额余额 / credits 余额。
- **仅余额**：显示金额 / credits 余额，隐藏套餐窗口与套餐档位。套餐过期不再隐藏这一余额行。

选择按供应商保存，对该供应商的所有账号生效，任务栏（紧凑图文 / 平铺数字）、详情面板和托盘悬浮提示一致，并立即刷新。原始接口数据与 `quota-bar json` 不受显示选择影响；平台未提供所选类别时显示「平台未返回套餐额度 / 余额」，不会伪造为 0。

配置保存在 `config.json` 的 `display_modes`，例如：

```json
"display_modes": {
  "codex": "plan",
  "mimo": "balance",
  "stepfun": "plan"
}
```

## Antigravity 额度分组与多账号辨识

Google Antigravity 的额度上游按**模型组**分池（`retrieveUserQuotaSummary` 的 `groups[].displayName`），程序把每个池单独显示并可独立开关：

| 池 | 上游组名 | 窗口 |
|---|---|---|
| Gemini 模型 | `Gemini Models`（含 Gemini 3.x） | 5 小时 + 周 |
| 第三方模型 | `Claude and GPT models` | 5 小时 + 周 |
| Gemini4 模型 | 含 `Gemini 4` / `Argon` 的组（付费档） | 仅 周 |

- **状态栏（chips 样式）**：**每个账号 × 每个池 = 一个独立模块**，模块内是该池的窗口血条行（5h / 周 各一根，Gemini4 只有周；标签列 `ye26·G·5h:`，多账号时带账号短标签——邮箱 @ 前段截 4 字）。宽度不足照常折叠 `+n`。
- **状态栏（text 样式）**：每个账号 × 每个池一段平铺文本（`AGY·ye26·G 0% 2%`，缺失窗口显示 `-`）。
- **模块拖拽（自由排列 + 按显示器分布）**：直接**拖动任意模块的 logo**——
  - 拖到**另一个模块**上 → 两个模块交换位置（可跨账号交错，如把备用号的 Gemini 挪到主号前面）；
  - 拖到**另一台显示器的任务栏 / 额度条**上 → 该模块钉到那台显示器（例如 Gemini 额度放主屏、第三方额度放副屏）；拖回本屏或换到别的模块上即解除/改钉。
  - 菜单等效入口：**供应商管理 → Google Antigravity → 模块显示屏**，每个（账号 × 池）一项，radio 选「跟随（所有显示器）/ 显示器n」。
  - 每台显示器都要显示额度条需先开 **多屏显示**（右键菜单；模块钉住的显示器会自动补条）。
- **面板**：每个池一行（池名显示在账号/档位位置），余额与错误信息跟该账号的首池行。
- **托盘悬浮提示**：多账号时段名带账号标签（`AGY·ye26 2% · AGY·sk01 5%`）。
- **告警**：低额度气泡按**可见池**的顶层最差值判断——隐藏的池不会触发告警；同一账号多池各自独立取最紧张窗口。
- **开关**：右键 → **供应商管理 → Google Antigravity → 额度分组**，逐池勾选；配置存 `display_quota_groups`，缺项 = 显示（旧配置零迁移）。也可手改：

```json
"display_quota_groups": {
  "third_party": false
},
"group_positions": {
  "antigravity:983960ab…#gemini": { "device": "\\\\.\\DISPLAY1" }
},
"group_order": [
  "antigravity:983960ab…#third_party",
  "antigravity:983960ab…#gemini"
]
```

> `group_positions` 键 = `"{row_key}#{池id}"`（拖拽跨屏 / 「模块显示屏」菜单写入）：值 = 目标显示器 `szDevice`，目标显示器拔掉时该模块回落到所有条上；`group_order` = 模块显示顺序（拖拽交换写入）。
> 一个账号的全部模块都钉到别的显示器时，该账号（含余额段）在原显示器上整行消失。

隐藏某池后，该账号顶层三窗口按剩余池重算（"最紧张"不再统计被隐藏的池）。`quota-bar json` 恒输出全量分组（调试视图不受显示开关影响），每行多一个 `groups` 数组：

```json
{
  "provider": "antigravity",
  "row_key": "antigravity:983960ab…",
  "account_label": "ye267@gmail.com",
  "rolling": { "percent": 5 },
  "weekly": { "percent": 2 },
  "groups": [
    { "id": "gemini", "label": "Gemini 模型", "rolling": { "percent": 5 }, "weekly": { "percent": 2 } },
    { "id": "third_party", "label": "第三方模型", "rolling": { "percent": 0 }, "weekly": { "percent": 0 } }
  ]
}
```

> 上游新增其它模型组时自动归入对应池：组名含 `gemini 4` / `argon` → Gemini4 池；含 `gemini` → Gemini 池；含 `claude` / `gpt` / `openai` → 第三方池；其余组名按原文独立成池（同样可开关）。
> 「显示内容 = 仅余额」时分组与套餐窗口一起隐藏；「仅套餐额度」保留全部分组。

## 供应商排序与显示屏选择

供应商在每个显示器上由同一条额度条统一排列，间距由程序控制；不再保存任意坐标，也不再为每家供应商创建独立停靠窗口。旧的 `x_fraction` 配置只为兼容保留，显示时忽略。

- 拖到另一个供应商图标上：交换两家的顺序。
- 拖到另一屏的任务栏或额度条上：把该供应商切换到目标屏幕，自动加入该屏的排列。
- 右键 → **供应商管理 → 对应供应商 → 排序：向前 / 向后一位**，可直接调整排序。
- 同一菜单的 **显示屏** 可选择指定屏幕，或恢复「跟随多屏显示设置」。

普通单击仍打开详情，拖动超过距离阈值才开始；Esc 可取消。顺序与显示屏选择会保存，重启后保留。每家供应商的所有账号、套餐和余额保持在一起；空间不足时会显示 `+n`，供应商仍可通过菜单排序与切换显示屏。

副屏没有可用的 Windows 任务栏窗口时，程序会在该屏右下方提供固定的备用额度条。没有分配供应商的屏幕显示「拖入供应商」，可用于跨屏拖放。拔掉目标显示器时，供应商暂时回到可用屏幕，接回后恢复。主、副屏的显示开关仍可在右键「多屏显示」中选择。

右键 **恢复默认排序和显示屏** 可恢复全部布局；供应商管理中的 **恢复默认显示屏** 只清除该家的屏幕分配。
