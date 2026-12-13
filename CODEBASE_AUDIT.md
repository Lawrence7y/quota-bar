# quota-bar 代码库深度审计报告

- 审计日期：2026-12-02
- 审计对象：`D:/Project/quota-bar`，分支 `master`
- 审计方式：只读静态审计；未修改源码、配置或环境，未执行构建、测试、安装或迁移
- 唯一写入文件：本报告 `CODEBASE_AUDIT.md`
- 证据约定：`文件:行号` 均指向本次工作区实际内容；`[已证实]` 表示可由代码直接确认，`[推测]` 表示依赖运行时条件或外部约定

## Executive Summary

1. **项目本质**：这是一个 Windows 原生任务栏 AI 额度聚合器，不是 Web 服务。Rust 单二进制通过 `WS_CHILD + SetParent` 嵌入 Explorer 任务栏，轮询 15 个 provider ID，其中 13 个有真实抓取实现，Claude/Grok 仍是占位实现。证据：`Cargo.toml:7`、`src/main.rs:17-28`、`src/providers/mod.rs:295-368`、`src/model.rs:44-60`。
2. **核心链路是清楚的，但集中在少数巨文件**：UI 线程、轮询线程、每 provider 瞬态线程、OAuth 登录线程、UI Automation 线程共同工作；`src/strip/mod.rs` 2650 行、`src/strip/layout.rs` 2153 行、`src/providers/mimo.rs` 1693 行，是最主要的复杂度与变更风险集中区。
3. **最危险的数据丢失路径是 CLI 覆盖凭据**：`setkey`/`setcookie` 先删除所有旧账号及其 keyring 值，再写入新凭据；若新写入失败，函数直接返回错误且不保存配置，磁盘配置仍指向已被删除的旧凭据。证据：`src/main.rs:202-219`、`src/main.rs:355-371`、`src/accounts.rs:159-184`。
4. **OAuth 刷新失败分类过于激进**：Antigravity 与 Codex 把 token 端点的任意 HTTP 400/401/403 都视为永久失败，并删除存储中的账号/会话；一次客户端配置错误、权限变化或临时 403 就可能造成重新登录。证据：`src/oauth/antigravity.rs:93-98,308-316,359-363`、`src/oauth/codex.rs:256-262,376-379,414-418`。
5. **凭据与配置持久化缺少事务和错误传播**：GUI `App::commit` 忽略 `Settings::save()` 返回值；网页登录忽略配置保存结果；普通账号删除忽略 keyring 删除错误；OAuth `persist` 忽略保存错误。证据：`src/strip/mod.rs:1494-1508`、`src/browser_login.rs:195-199`、`src/accounts.rs:180-184`、`src/oauth/mod.rs:366-372`。
6. **安全面有三个重点**：网页登录创建的 Chromium profile 从不清理，会话 Cookie 可能长期留在 `%LOCALAPPDATA%\QuotaBar\browser-login`；WorkBuddy 默认用明文 HTTP 向局域网地址发送管理员 Bearer；Antigravity OAuth client credential 硬编码在源码。证据：`src/browser_login.rs:132-139,206-209`、`src/providers/workbuddy.rs:29,60-81,133-136`、`src/oauth/antigravity.rs:53`。
7. **并发写是真实架构缺口**：配置与 OAuth 账号表都是“读取—修改—整体写回”，没有跨进程锁；GUI、CLI、轮询刷新可同时写同一份 JSON。`auth_msg` 也是单槽，后台线程在 UI 消费结果前就清除 `auth_running`，存在结果覆盖窗口。证据：`src/config.rs:447-470`、`src/oauth/mod.rs:354-372`、`src/strip/mod.rs:1780-1793`。
8. **核心 provider 的尾延迟被低估**：Antigravity 每条路径最多 2 host × 2 body，失败后还有两个 legacy 路径，单账号最坏可发起约 12 次请求；每次 agent 超时 20 秒，可能导致整轮额度长时间不刷新。证据：`src/providers/antigravity.rs:624-671,745-778`、`src/providers/mod.rs:280-287`。
9. **测试数量不错，但不是安全网**：静态统计为 354 个 `#[test]`，其中 5 个 `#[ignore]`，默认 349 个，与 README 一致；纯解析和布局测试较扎实，但 `main.rs`、`panel.rs`、轮询线程、真实配置 I/O、HTTP/OAuth 传输层几乎没有测试，且部分测试会读写真实 keyring/环境变量。证据：`README.md:56-57`、`src/oauth/mod.rs:986-995`、`src/providers/mod.rs:500-530`。
10. **第一步不应重写，而应先“止血 + 锁行为”**：优先修复凭据覆盖事务、OAuth 永久失败判定、保存/删除错误传播，并围绕这些路径补特征测试；之后再拆 `strip/mod.rs`、提取共享 provider 解析层、消除 `config ↔ providers` 与 `oauth::antigravity ↔ providers::antigravity` 循环依赖。

## 1. 审计范围、方法与限制

### 1.1 已实际检查

- 全部 40 个 Rust 文件，包括核心大文件的完整实现与内嵌测试。
- `Cargo.toml`、`Cargo.lock`、`.cargo/config.toml`、`.github/workflows/ci.yml`、Inno Setup 脚本。
- 全部 27 个测试 fixture、README、第三方声明、忽略规则。
- Git 状态、索引与历史可用性。
- 所有 `use crate::` 依赖、线程/锁/全局状态、文件 I/O、网络端点、Win32 入口与消息处理。

### 1.2 明确限制

- **没有 Git 历史**：仓库当前没有任何提交，`git log` 返回 “does not have any commits yet”；所有文件处于首次暂存状态。因此无法给出真实 churn、 blame、长期未改文件或近期变更重心，只能使用文件规模、依赖扇入与测试集中度作为静态热点代理。
- **未执行构建或测试**：遵守只读约束，未运行 `cargo build/test/clippy`，未启动 GUI，未访问真实 provider。所有运行时风险均标注为 `[推测]` 或说明触发条件。
- **未验证上游实时协议**：provider 端点、字段与 OAuth 行为以代码和 fixture 为准；上游是否仍按此约定返回，需要联网契约测试确认。

## 2. 第一阶段：全局摸底与考古

### 2.1 语言与规模

| 指标 | 数值 | 证据 |
|---|---:|---|
| 跟踪文件 | 95 | `git ls-files` |
| Rust 文件 | 40 | `git ls-files '*.rs'` |
| Rust 总行数 | 26,822 | 对跟踪的 `.rs` 文件逐行统计 |
| 其中生产代码约 | 18,001 行 | 按首个 `#[cfg(test)]` 切分 |
| 其中内嵌测试约 | 8,821 行 | 同上 |
| 跟踪文本总行数 | 29,950 | 排除 PNG 二进制 |
| JSON fixture | 27 | `tests/fixtures/*.json` |
| PNG 资产 | 15 | `assets/logos/*.png` |
| 默认测试 | 349 | `#[test]` 354 个，`#[ignore]` 5 个 |
| 集成测试文件 | 0 | `tests/` 下只有 fixture |

### 2.2 Top 15 God Files（仅 Rust 源码）

| 排名 | 文件:行数 | 行数 | 主要职责 | 风险点 |
|---:|---|---:|---|---|
| 1 | `src/strip/mod.rs:1-2650` | 2650 | App 状态、Win32 消息循环、实例同步、嵌入自愈、布局、绘制、菜单、登录、托盘、清理 | 46 处 `unsafe`，几乎依赖所有业务模块 |
| 2 | `src/strip/layout.rs:1-2153` | 2153 | 额度语义到绘制段、折叠、拖拽键、面板行投影 | 业务语义与 GDI 度量混杂，52 个测试 |
| 3 | `src/providers/mimo.rs:1-1693` | 1693 | MiMo 平台抓取 + 旧 `norm_mimo` + 多 provider 共享工具 | 约 900 行遗留解析器，承担共享工具 hub |
| 4 | `src/strip/menu.rs:1-1571` | 1571 | 动态 HMENU 构建、命令 ID 映射 | 25 处 `unsafe`，魔法 ID 区段较多 |
| 5 | `src/providers/antigravity.rs:1-1294` | 1294 | AGY summary/legacy 抓取、分组、重试、OAuth 会话投影 | 重试放大、legacy 分槽、panic 行身份丢失 |
| 6 | `src/config.rs:1-1231` | 1231 | Settings、兼容迁移、账号表、持久化 | 配置模型反向依赖 provider；保存非事务 |
| 7 | `src/providers/command_code.rs:1-1060` | 1060 | Command Code 抓取 + 第二套 `norm_mimo` | 与 MiMo 解析器大量复制，已经出现语义漂移 |
| 8 | `src/oauth/mod.rs:1-1017` | 1017 | OAuth 账号表、迁移、upsert、切换、删除 | 单条 JSON 整体读写，损坏数据按空表处理 |
| 9 | `src/poll.rs:1-997` | 997 | 轮询线程、SnapshotStore、过滤、告警 | 状态机与告警去重集中，缺少线程级测试 |
| 10 | `src/providers/stepfun.rs:1-879` | 879 | StepFun Cookie、续期、RPC、解析 | 外部协议细节多，续期写回失败被降级 |
| 11 | `src/model.rs:1-779` | 779 | ProviderId、快照、窗口、金额、分组 | 模型较清晰，但 `fetched_at` 语义不一致 |
| 12 | `src/oauth/antigravity.rs:1-778` | 778 | Google PKCE、token 刷新、项目发现 | 与 provider 互相调用，硬编码 client credential |
| 13 | `src/strip/geometry.rs:1-741` | 741 | DPI、任务栏/托盘定位、多屏枚举 | 14 处 `unsafe`，过宽时可越过托盘边界 |
| 14 | `src/oauth/codex.rs:1-719` | 719 | OpenAI PKCE、JWT claim、token 刷新 | 与 AGY 复制，永久失败分类同样激进 |
| 15 | `src/strip/graphite.rs:1-634` | 634 | 面板数据行与 GDI 绘制 | 倒计时使用抓取时快照，不随时间递减 |

### 2.3 如何真正跑起来

**最小构建条件**

1. Windows x64；crate 使用 Win32、keyring Windows-native、注册表与 GDI，不能直接在 Linux/macOS 编译。证据：`.github/workflows/ci.yml:3-5`、`Cargo.toml:11-25`。
2. Rust ≥ 1.88，MSVC 工具链。证据：`Cargo.toml:4-6`。
3. 执行 `cargo build --locked --release`；首次构建需要可访问 crates.io 或已有 Cargo 缓存。证据：`Cargo.toml:37-45`、`.github/workflows/ci.yml:43-44`。
4. 静态 CRT 由 `.cargo/config.toml:1-2` 注入；发布产物为 `target\release\quota-bar.exe`。证据：`README.md:60`。
5. `panic = "unwind"` 是承重配置，不能为了体积改成 `abort`。证据：`Cargo.toml:42-45`、`src/strip/mod.rs:2438-2451`、`src/poll.rs:168-176`。

**最小运行条件**

1. `%LOCALAPPDATA%` 可写，用于 `config.json`、日志、DPAPI 回退和浏览器登录 profile。证据：`src/config.rs:372-377`、`src/secrets.rs:96-101`、`src/dblog.rs:19-24`。
2. 至少一个 provider 已配置凭据；否则显示层按“启用 ∩ 已添加”门控，任务栏条保持隐藏。证据：`src/providers/mod.rs:242-278`、`src/strip/mod.rs:404-450`。
3. 能访问对应 provider 的 HTTPS 端点；WorkBuddy 还要求网关可达。证据：`src/providers/workbuddy.rs:27-29,108-121`。
4. OAuth 登录需要系统浏览器；MiMo/StepFun 网页登录需要本机 Edge 或 Chrome。证据：`src/oauth/antigravity.rs:509-537`、`src/browser_login.rs:9-25,128-153`。
5. 安装包不是运行必需；只有分发时需要 Inno Setup 6.7.x。证据：`installer/quota-bar.iss:1-4`。

**CI 与交付**

- CI 仅在 `windows-latest` 运行：Clippy `-D warnings` → `cargo test --locked` → release build。证据：`.github/workflows/ci.yml:15-44`。
- 不运行 `cargo fmt --check`，注释明确说明是为避免手工排版产生巨量无关 diff。证据：`.github/workflows/ci.yml:35-36`。
- 没有 Docker、数据库、消息队列、服务端配置或 `.env` 模板。
- 安装包版本与 crate 版本分别硬编码，存在发布漂移风险。证据：`Cargo.toml:3`、`installer/quota-bar.iss:14`。

### 2.4 配置、密钥与外部依赖

- 密钥主路径是 Windows Credential Manager，服务名 `quota-bar`；失败时回退到当前用户 DPAPI 文件。证据：`src/secrets.rs:1-8,13-33,70-126`。
- 配置文件只存 `secret_ref`，不存 API key/Cookie 明文。证据：`src/config.rs:1-5,24-45`。
- 环境变量是免配置兜底，完整名单见 `src/model.rs:133-163`、`src/providers/mod.rs:128-135`、`src/providers/command_code.rs:31-36`、`src/providers/kimi_code.rs:40-45`、`src/providers/zhipu.rs:34-51`。
- 未发现跟踪文件中的真实用户 API key、私钥或 JWT；发现一项硬编码 OAuth client credential（本报告不复制其值），位置为 `src/oauth/antigravity.rs:53`。
- WorkBuddy 默认地址是硬编码局域网 `http://192.168.1.68:7863`。证据：`src/providers/workbuddy.rs:27-29`。

### 2.5 Git 考古结论

- 当前仓库无提交，无法计算 Churn Hotspots、blame 或“ fossil zone”。
- 静态热点代理：`src/strip/mod.rs`、`src/strip/layout.rs`、`src/providers/mimo.rs`、`src/strip/menu.rs`、`src/providers/antigravity.rs`。
- 静态“化石区”候选：MiMo 旧 `norm_mimo`、OAuth 单账号兼容路径、Claude/Grok placeholder、`x_fraction` 旧字段、无调用方的 `oauth::save_session`。这些区域不建议在无特征测试时直接删除。

## 3. 第二阶段：真实架构与核心链路还原

### 3.1 系统入口盘点

| 入口类型 | 入口 | 说明 | 证据 |
|---|---|---|---|
| GUI 主入口 | `main()` 无参数 | 单实例检查 → DPI → Settings/SnapshotStore/Poll → Win32 消息循环 | `src/main.rs:35-64` |
| CLI | `quota-bar json` | 同步抓取一轮并输出 JSON，绕过 UI 显示过滤 | `src/main.rs:148-161` |
| CLI | `setkey` / `setcookie` / `addaccount` / `rmaccount` | 凭据与账号管理 | `src/main.rs:163-379` |
| CLI | `enable` / `disable` / `login` / `logout` / `accounts` / `switch` / `baseurl` / `providers` | 配置、OAuth、网关与 provider 管理 | `src/main.rs:381-605` |
| Win32 消息 | `wndproc` | strip/helper 分流，所有消息先过 `guarded` 防 FFI panic | `src/strip/mod.rs:2454-2475` |
| Win32 消息 | `panel_wndproc` | 独立额度面板 | `src/strip/panel.rs:567-583` |
| Win32 消息 | `prompt::wndproc` | 凭据输入模态框 | `src/strip/prompt.rs:402-441` |
| 系统广播 | `TaskbarCreated`、`WM_DISPLAYCHANGE`、`WM_SETTINGCHANGE`、`WM_DPICHANGED` | Explorer 重建、热插屏、DPI 变化 | `src/strip/mod.rs:2092-2135` |
| 定时器 | helper 1s tick / 500ms recreate retry | 自愈、告警、重绘、重建 | `src/strip/mod.rs:99-103,1407-1439,2047-2067` |
| 临时 HTTP 服务 | `127.0.0.1:51121/oauth-callback` | Antigravity OAuth 回环 | `src/oauth/antigravity.rs:572-607` |
| 临时 HTTP 服务 | `127.0.0.1:1455/auth/callback` | Codex OAuth 回环 | `src/oauth/codex.rs:486-515` |
| 临时 CDP 客户端 | Chromium `127.0.0.1:<random>` | 读取专用浏览器 profile 的 Cookie | `src/browser_login.rs:65-112,141-175` |
| 外部定时任务 | 无 | 没有 cron、消息队列消费者或服务端常驻监听 | 全仓静态扫描 |

### 3.2 模块依赖图（Mermaid）

```mermaid
graph TD
    MAIN["main<br/>CLI / GUI 引导"] --> PROV["providers::mod<br/>registry / run"]
    MAIN --> POLL["poll<br/>轮询 / SnapshotStore"]
    MAIN --> STRIP["strip::mod<br/>App / Win32 宿主"]

    POLL --> CFG["config<br/>Settings / 持久化"]
    POLL --> PROV
    STRIP --> CFG
    STRIP --> POLL
    STRIP --> PROV
    STRIP --> OAUTH["oauth<br/>账号表 / PKCE"]
    STRIP --> ACC["accounts<br/>账号视图"]
    STRIP --> BLOGIN["browser_login<br/>Cookie 登录"]

    ACC --> CFG
    ACC --> OAUTH
    ACC --> PROV
    ACC --> SEC["secrets<br/>keyring / DPAPI"]

    PROV --> CFG
    PROV --> MODEL["model<br/>ProviderSnapshot"]
    PROV --> OAUTH
    PROV --> SEC
    OAUTH --> MODEL
    OAUTH --> SEC

    CFG -.->|DEFAULT_BASE_URL| PROV
    OAUTHAGY["oauth::antigravity"] -.->|with_headers| PROVAGY["providers::antigravity"]
    PROVAGY -.->|tokens / session| OAUTHAGY

    MIMO["providers::mimo<br/>旧解析器 + 共享工具"] --> OPENCODE["providers::opencode_go"]
    MIMO --> PROVAGY
    MIMO --> CODEX["providers::codex"]
    MIMO --> STEP["providers::stepfun"]
    LOOP["oauth::loopback"] -.->|now_ms| MIMO

    STRIP --> LAYOUT["strip::layout"]
    STRIP --> MENU["strip::menu"]
    STRIP --> PANEL["strip::panel"]
    STRIP --> DOCK["strip::docking"]
    STRIP --> DRAG["strip::dragging"]
    STRIP --> TRAY["strip::tray"]
```

### 3.3 循环依赖与跨层调用

| 类型 | 依赖链 | 证据 | 评价 |
|---|---|---|---|
| 循环依赖 | `config → providers::workbuddy::DEFAULT_BASE_URL → providers::mod → config::Settings` | `src/config.rs:340-351`、`src/providers/mod.rs:24` | 配置模型不应知道 provider 实现；只为拿一个默认 URL |
| 循环依赖 | `oauth::antigravity → providers::antigravity::with_headers → oauth::{account_tokens,session,...}` | `src/oauth/antigravity.rs:498-505`、`src/providers/antigravity.rs:676-685,811-848` | OAuth 登录与额度抓取互相侵入 |
| 跨层调用 | `oauth::loopback → providers::mimo::now_ms` | `src/oauth/loopback.rs:272,301` | 通用时间工具放错模块 |
| 跨层调用 | `strip::menu → accounts / oauth / providers` | `src/strip/menu.rs:33-37` | UI 直接读取应用服务，绕过 App 门面 |
| 跨层调用 | `browser_login → providers::{mimo,stepfun}` | `src/browser_login.rs:114-123` | 登录编排依赖具体 provider 来验证 Cookie |
| 上帝模块 | `strip::mod` 依赖 config/poll/providers/oauth/accounts/browser_login 等 | `src/strip/mod.rs:77-91` | 事实上的应用层，但承担 Win32、状态机、布局、账号、登录全部职责 |

Rust 允许这些模块循环，因此编译器不会报警；但它们使单测替换、边界划分和未来拆包更困难。

### 3.4 核心数据流：启动、轮询与显示

```mermaid
flowchart TD
    A["main()"] --> B{"有 CLI 参数？"}
    B -- 是 --> C["handle_cli()<br/>json / setkey / login ..."]
    B -- 否 --> D["single_instance_taken()"]
    D --> E["Settings::load()"]
    E --> F["SnapshotStore::new()"]
    F --> G["poll::spawn()"]
    G --> H["strip::run()"]
    H --> I["helper / tray / sync_instances / heal_all"]
    I --> J["poll.kick() 首轮"]
    J --> K["poll_loop / run_cycle"]
    K --> L["Settings::load() 磁盘权威"]
    L --> M["providers::registry()<br/>解析 keyring / env / OAuth 账号"]
    M --> N["providers::run()<br/>每 provider 瞬态线程"]
    N --> O["fetch / fetch_multi<br/>HTTP + 解析"]
    O --> P["filter_display_accounts"]
    P --> Q["filter_expired_plans"]
    Q --> R["filter_quota_groups"]
    R --> S["notify_credential_failures / evaluate_alerts"]
    S --> T["SnapshotStore::replace_all"]
    T --> U["dirty = true"]
    U --> V["UI tick / content()"]
    V --> W["screen_content 按屏过滤"]
    W --> X["layout::build_segments_ordered"]
    X --> Y["GDI paint / panel / tray tooltip"]
```

关键事实：

- 轮询线程每轮从磁盘重载 Settings，GUI 与 CLI 共享同一配置文件。证据：`src/poll.rs:186-205`。
- provider 抓取在 Settings 锁外并行；`run()` 按构建顺序 join，保证行序稳定。证据：`src/poll.rs:191-197`、`src/providers/mod.rs:399-433`。
- “存储即视图”：账号白名单、过期套餐、AGY 分组过滤都发生在入 SnapshotStore 之前，条、面板、告警读同一份结果。证据：`src/poll.rs:193-205,272-337`。
- UI 的 `content()` 再按 `DisplayMode` 投影，并按显示器筛选 provider/module。证据：`src/strip/mod.rs:411-450,218-241`。

### 3.5 核心控制流：OAuth / Cookie 登录

```mermaid
flowchart TD
    A["菜单 / CLI login"] --> B{"credential_kind"}
    B -- OAuth --> C["PKCE + state"]
    C --> D["打开系统浏览器"]
    D --> E["回环监听 / 粘贴兜底"]
    E --> F["token 交换"]
    F --> G["AccountsFile::upsert + set_active"]
    G --> H["secrets::put(session/provider)"]
    H --> I["PostMessage MSG_AUTH_DONE"]
    I --> J["App::on_auth_done / commit"]

    B -- Cookie --> K["启动专用 Edge / Chrome profile"]
    K --> L["轮询 DevToolsActivePort"]
    L --> M["CDP Network.getCookies"]
    M --> N["provider fetch 验证"]
    N --> O["accounts::add + Settings::save"]
    O --> I
```

风险点：

- OAuth 账号表整体 JSON 存于单条 keyring；刷新、删除、登录都是整表读改写。证据：`src/oauth/mod.rs:17-26,107-125,354-372`。
- Cookie 登录 profile 创建后没有生产清理路径。证据：`src/browser_login.rs:132-139,206-209`。
- 登录结果通过单槽 `auth_msg` 传递，且 `auth_running` 在 UI 消费前清零。证据：`src/strip/mod.rs:1780-1793`。

### 3.6 核心数据流：多账号、分组与跨屏

```mermaid
flowchart TD
    A["Settings.providers[id].accounts"] --> B["credentials() 逐账号解析"]
    B --> C["AccountProvider 包装 row_key"]
    D["OAuth AccountsFile"] --> E["account_tokens 逐账号刷新"]
    E --> F["AGY / Codex fetch_multi 并行"]
    C --> G["ProviderSnapshot[]"]
    F --> G
    G --> H["row_key 去重 / SnapshotStore"]
    H --> I["AGY groups 按 display_quota_groups 过滤"]
    I --> J["screen_content 按 provider_positions / group_positions 路由"]
    J --> K["每屏 build_segments_ordered"]
    K --> L["拖拽 / 菜单写 provider_order / group_order / positions"]
    L --> M["Settings::save + poll.kick"]
    M --> H
```

### 3.7 隐式状态与副作用清单

| 类别 | 状态 / 副作用 | 位置 | 说明 |
|---|---|---|---|
| 配置文件 | `%LOCALAPPDATA%\QuotaBar\config.json` | `src/config.rs:372-470` | 每轮轮询重载；GUI/CLI 多写者；临时文件固定为 `config.json.tmp` |
| 损坏备份 | `config.json.bad` | `src/config.rs:83-89,379-393` | 解析失败时改名；备份失败被忽略 |
| 凭据 | Windows Credential Manager `quota-bar` | `src/secrets.rs:70-83` | API key、Cookie、OAuth 整表 |
| 凭据回退 | `%LOCALAPPDATA%\QuotaBar\secrets\<sha256>.bin` | `src/secrets.rs:85-126` | DPAPI 加密；临时文件固定 `.bin.tmp` |
| OAuth 会话 | `session/antigravity`、`session/codex` | `src/secrets.rs:66-68`、`src/oauth/mod.rs:354-364` | 单条 JSON 存整张账号表 |
| 日志 | `debug.log` / `debug.log.1` | `src/dblog.rs:19-57` | 1 MiB 轮转；锁仅进程内 |
| 浏览器 profile | `%LOCALAPPDATA%\QuotaBar\browser-login/<provider>-<random>` | `src/browser_login.rs:132-139` | 生产路径未删除 |
| 浏览器进程 | 专用 Edge/Chrome 子进程 | `src/browser_login.rs:141-153,206-208` | 只 kill 父进程，未清理进程树 |
| 注册表读 | `HKLM\...\TimeZoneInformation\ActiveTimeBias` | `src/providers/mimo.rs:980-994`、`src/providers/workbuddy.rs:178-199`、`src/strip/layout.rs:836-847` | 前三者分别每次请求、每次抓取、进程内缓存 |
| 注册表写 | `HKCU\...\Run\QuotaBar` | `src/strip/mod.rs:2481-2509` | 开机自启；写失败仍记录成功 |
| 全局 UI | `APP: OnceLock<Arc<App>>` | `src/strip/mod.rs:105-106` | wndproc 全局分流 |
| 全局 UI | `BUSY`、`GUI_LOCK` | `src/strip/prompt.rs:51-52,454-459` | 模态框防重入 / 测试串行 |
| 全局缓存 | docking UIA cache + worker | `src/strip/docking.rs:19-63` | 永不清除旧 taskbar 条目 |
| 全局缓存 | logo bitmap caches | `src/strip/logos.rs:30-47,87-112` | 按 provider×像素尺寸缓存，刻意不释放 |
| 全局缓存 | timezone bias | `src/strip/layout.rs:836-847` | 改时区需重启才更新 |
| 共享内存 | SnapshotStore `RwLock` + atomics | `src/poll.rs:19-37` | UI/轮询共享快照、dirty、配置代次、单槽告警 |
| 线程 | UI / poll / provider / auth / docking / OAuth stdin | `src/poll.rs:137-147`、`src/providers/mod.rs:399-415`、`src/strip/mod.rs:1738-1794`、`src/strip/docking.rs:31-56`、`src/oauth/loopback.rs:276-286` | OAuth stdin 线程可能永久阻塞并泄漏 |
| 外部服务 | 各 provider HTTPS API | 见附录 A | 无数据库、无 MQ、无常驻 HTTP 服务 |

## 4. 第三阶段：“屎山”病灶与高危地雷审计

### 4.1 严重度定义

- **P0**：触发路径明确，可能造成凭据/数据丢失或实质安全暴露；应立即修复。
- **P1**：高概率 correctness / availability / security 问题，或核心链路缺少必要保护；应尽快止血。
- **P2**：边界鲁棒性、资源泄漏、可维护性或文档漂移；排入中长期演进。
- 所有“影响”均区分代码已证实的行为与需要运行时条件的推测。

### 4.2 P0：立即拆弹

| 严重度 | 类别 | 文件:行号 | 问题描述 | 潜在影响 | 建议动作 |
|---|---|---|---|---|---|
| P0 | 数据丢失 | `src/main.rs:202-219`、`src/main.rs:355-371`、`src/accounts.rs:159-184` | `[已证实]` `setkey`/`setcookie` 覆盖前先逐条删除旧账号和 keyring 值，再调用 `accounts::add`；若新写入失败，直接返回 Err 且不 `settings.save()`。磁盘配置仍指向已被删除的旧凭据。 | 用户丢失旧 API key/Cookie；重启后显示“凭据缺失”；失败操作反而破坏原可用状态。 | 改为“先写新凭据 → 再原子切换配置 → 成功后才删旧凭据”；失败时保留旧账号。补失败注入特征测试。 |
| P0 | 凭据丢失 | `src/oauth/antigravity.rs:93-98,308-316,359-363`、`src/oauth/codex.rs:256-262,376-379,414-418` | `[已证实]` token 端点任意 400/401/403 都被 `is_permanent_refresh_error` 判为永久失败，随后从账号表删除该会话。是否所有 403 都真的不可恢复 `[推测]`。 | 客户端配置错误、权限变化或临时上游 403 会删除 refresh token，迫使用户重新登录。 | 只对明确 `invalid_grant`/`invalid_token` 删会话；通用 400/401/403 保留并展示可重试错误。补分类表测试。 |
| P0（条件） | 安全 | `src/providers/workbuddy.rs:27-29,60-81,133-136` | `[已证实]` WorkBuddy 默认是远端明文 `http://`，面板 `api_key` 以 Bearer 发送；代码只记录一次警告，不阻断。 | 在不可信 LAN 上可被嗅探或中间人读取网关管理员凭据。默认 provider 未启用，但启用后风险直接。 | 默认改为 `https://` 或 `http://127.0.0.1`；远端 HTTP 要求显式 opt-in，并在发送前阻断或强警告。 |
| P0（条件） | 安全/隐私 | `src/browser_login.rs:132-139,206-209` | `[已证实]` 网页登录创建持久 Chromium profile，成功、失败、超时后均不删除；仅测试路径有 `remove_dir_all`。 | 平台会话 Cookie 与浏览器状态长期留在磁盘；多次登录累积目录与敏感数据。 | 用 RAII guard 在函数退出时终止进程树并删除已验证路径下的 profile；失败也要清理。 |

### 4.3 P1：低风险止血与高优先级修复

| 严重度 | 类别 | 文件:行号 | 问题描述 | 潜在影响 | 建议动作 |
|---|---|---|---|---|---|
| P1 | 持久化 | `src/strip/mod.rs:1494-1508`、`src/browser_login.rs:195-199` | `[已证实]` GUI `commit` 与网页登录都忽略 `Settings::save()` 的 bool 返回值，仍按成功更新内存、kick、提示。 | 用户以为设置/账号已保存，重启后丢失；keyring 可能残留孤立凭据。 | 保存失败时回滚内存或明确进入“未持久化”状态；GUI 气泡/CLI 非零退出。 |
| P1 | 并发 | `src/config.rs:447-470`、`src/oauth/mod.rs:354-372`、`src/secrets.rs:103-113` | `[已证实]` 配置、OAuth 账号表、DPAPI 回退都使用固定临时文件做 read-modify-write，无跨进程锁。并发交错 `[推测]`。 | GUI 与 CLI 同时修改时互相覆盖；OAuth 刷新与登录/删除可能丢账号或写回旧 token。 | 引入单写者仓库或文件锁 + 唯一临时文件；OAuth 刷新按 provider 串行化。 |
| P1 | 数据完整性 | `src/oauth/mod.rs:163-184,354-357,461-470` | `[已证实]` 无法识别的 OAuth JSON 被当作空账号表；`logout` 看到空表会直接清存储。没有损坏备份。 | 半损/未知格式会话可能在下一次写入时被永久覆盖。 | 区分 NotFound / Corrupt；损坏时保留原始值并备份，禁止自动清空。 |
| P1 | 迁移 | `src/oauth/mod.rs:163-176`、`src/oauth/codex.rs:41-54` | `[已证实]` `migrate` 不接收 provider 参数，先用 `GoogleSession` 解析任何根级带 `access_token` 的 JSON。若旧 Codex 单账号格式存在，`id_token`/`account_id` 会被丢弃 `[推测：是否存在旧格式数据]`。 | Codex 账号 ID 与 claim 丢失，后续请求头可能错误，迁移后无法登录。 | 按 provider 分派迁移；为 Codex 旧格式补专门迁移与测试。 |
| P1 | 删除语义 | `src/accounts.rs:180-184`、`src/main.rs:175-184,329-337` | `[已证实]` 普通账号删除忽略 keyring 删除错误；CLI `--delete` 忽略逐条删除错误并返回 0。 | 配置称已删除但凭据仍留在系统；安全撤销失败被掩盖。 | 删除失败返回错误并保留配置；CLI 汇总失败并非零退出。 |
| P1 | OAuth 持久化 | `src/oauth/mod.rs:366-372,434-470`、`src/oauth/antigravity.rs:376-381` | `[已证实]` `persist`、AGY 刷新回写忽略保存/清除错误，但上层仍报告成功。 | 登出/移除后会话可能复活；刷新成功后新 token 未落盘，反复刷新。 | 将 `Result` 透传到 UI/CLI；失败时保留旧状态并提示。 |
| P1 | 安全 | `src/oauth/antigravity.rs:50-54` | `[已证实]` OAuth client credential 硬编码；是否属于保密型 client secret `[推测]`。 | 若可撤销/可滥用，源码泄露即凭据泄露；轮换需改代码重新发版。 | 确认 Google client 类型；保密型则移出源码并做安全配置/轮换，公开型也在文档中明确其非保密性。 |
| P1 | 可用性 | `src/providers/antigravity.rs:624-671,745-778`、`src/providers/mod.rs:280-287` | `[已证实]` AGY 每条路径最多 4 次请求，三条路径最坏约 12 次；429/503 也继续重试，无退避。 | 单账号最坏约 240 秒；整轮 UI 数据陈旧，且可能放大限流。 | 设置单账号总 deadline、最多 2–3 次请求、指数退避；429 尊重 Retry-After。 |
| P1 | 配置读取 | `src/config.rs:379-395` | `[已证实]` `read_to_string` 的所有错误都回退默认配置，只有 JSON 解析错误才备份。 | 临时权限/占用错误会被当成“无配置”，随后保存可能覆盖原文件。 | 区分 NotFound 与 IOError；IOError 时保留旧内存配置、告警并禁止覆盖。 |
| P1 | 测试隔离 | `src/oauth/mod.rs:986-995`、`src/providers/mod.rs:500-530` | `[已证实]` 测试读取真实 keyring/env；`logout(DeepSeek)` 还会删除真实 `session/deepseek`。环境变量存在时若干断言会失败。 | 测试不是 hermetic，可能污染用户凭据，CI/本机结果不可比。 | 注入 SecretVault 与临时 `LOCALAPPDATA`；测试环境清除 provider env；禁止访问真实 keyring。 |
| P1 | UI 几何 | `src/strip/geometry.rs:445-457,586-595`、`src/strip/mod.rs:1009-1019` | `[已证实]` 当条宽大于托盘前空间时，placement 将宽度钳到整个任务栏宽，可能越过托盘左沿；测试只断言不超出任务栏。 | 极窄任务栏或托盘几何突变时遮挡托盘图标，违反“永不遮挡”。 | 宽度始终钳到 `right_edge - left`；空间不足时隐藏/折叠，而非扩大覆盖托盘。 |
| P1 | 时间语义 | `src/providers/mimo.rs:94-99,1193-1199,1425-1429` | `[已证实]` 无时区 ISO 串按 UTC 解析；MiMo `currentPeriodEnd`  fixture 正是无时区串。若上游表示本地时间 `[推测]`，倒计时会偏移时区。 | 月窗重置时间错误，中国时区可能差 8 小时。 | 明确上游时区约定；本地时间按系统时区解析，并用真实样例钉测试。 |
| P1 | 多账号正确性 | `src/providers/mod.rs:341-346`、`src/providers/kimi_code.rs:77-101` | `[已证实]` 所有 Kimi API key 账号共享同一个 `KIMI_AUTH_COOKIE` 查询月窗；Cookie 与账号绑定关系 `[推测]`。 | 多账号时月窗可能显示另一个账号的额度。 | 月窗 Cookie 改为逐账号凭据；无法绑定时明确禁用多账号月窗。 |
| P1 | 自启状态 | `src/strip/mod.rs:1622-1627,2481-2508` | `[已证实]` `RegSetValueExW`/`RegDeleteValueW` 返回值被忽略，仍写“set/removed”日志；配置状态也可能与注册表不一致。 | 用户以为开机自启已生效，实际没有；或反之。 | 返回 `Result`，失败时回滚配置并提示；启动时核对注册表与配置。 |

### 4.4 P2：边界缺陷、资源与 maintainability

| 严重度 | 类别 | 文件:行号 | 问题描述 | 潜在影响 | 建议动作 |
|---|---|---|---|---|---|
| P2 | 并发 | `src/strip/mod.rs:1729-1793` | `[已证实]` 后台线程 PostMessage 后立即清 `auth_running`；`auth_msg` 是单槽。第二次登录可在第一次结果被 UI 消费前覆盖它 `[推测：具体交错]`。 | 登录结果丢失、错误账号状态、提示错乱。 | 结果入队，UI 消费后再清运行位；或使用序号 + Vec。 |
| P2 | 行身份 | `src/providers/antigravity.rs:852-858`、`src/providers/codex.rs:295-301` | `[已证实]` 每账号线程 panic 的兜底快照 `row_key` 为空，丢失账号/邮箱。 | 多账号 panic 行归并为一个 provider 行，无法定位故障账号。 | join 错误时用原 `account_id/email` 构造错误行。 |
| P2 | 资源泄漏 | `src/strip/tray.rs:124-130` | `[已证实]` 托盘图标删除使用 `DeleteObject(HGDIOBJ)`，而创建/更新使用 `DestroyIcon(HICON)`。 | 退出时 HICON 可能未正确释放。 | 统一使用 `DestroyIcon`。 |
| P2 | 线程泄漏 | `src/oauth/loopback.rs:276-286` | `[已证实]` stdin 读取线程 detached，登录成功/超时后不取消。 | GUI 进程多次登录累积阻塞线程。 | 使用可取消 stdin/通道，或明确只在 CLI 启动 stdin 线程。 |
| P2 | 兼容性 | `src/oauth/codex.rs:489-496` | `[已证实]` redirect URI 用 `localhost`，listener 只绑定 `127.0.0.1`。浏览器优先解析到 `::1` 时 `[推测]` 回调失败。 | Codex 登录在部分 Windows/浏览器环境不可用。 | listener 同时绑定 IPv4/IPv6，或 redirect 与 bind 统一为 `127.0.0.1`。 |
| P2 | 安全熵 | `src/oauth/pkce.rs:22-41`、`src/config.rs:103-116` | `[已证实]` RNG 失败时 PKCE 使用时间+地址 xorshift，账号 ID 使用 32 位时间/地址混合。 | 极端 RNG 故障下 PKCE 可预测，账号 ID 碰撞率升高。 | 安全令牌生成失败应 fail closed；账号 ID 用 128 位随机或重试。 |
| P2 | 解析 | `src/providers/antigravity.rs:448-455`、`src/providers/antigravity.rs:317` | `[已证实]` legacy `parse_model_quotas` 固定 `default_kind = Session`，即使 labels 含 weekly/monthly 也不参与分槽。 | legacy 回退时周/月额度可能全部显示成 5 小时 `[推测：legacy 是否含非 session 窗口]`。 | 有结构化 window 时按 `quota_window_kind` 分槽；无信息才回退 Session。 |
| P2 | 文档漂移 | `README.md:286`、`src/config.rs:146-153`、`src/strip/mod.rs:950-953,1014-1016,1038-1041` | `[已证实]` 文档与注释称旧 `x_fraction` 被忽略，代码仍用它计算 preferred x。 | 旧配置仍影响布局，行为与文档不符。 | 明确“保留并继续兼容”或真正忽略；补测试固定语义。 |
| P2 | 时间语义 | `src/model.rs:460-479`、`src/poll.rs:68-70`、`src/strip/tray.rs:199-203` | `[已证实]` 占位快照也带当前 `fetched_at`；托盘 tooltip 取所有行最大值，可能显示“刚刚更新”但实际从未抓取。AGY 快照在请求前创建，时间戳也不是完成时间。 | 更新时间误导用户；不同 provider 的 `fetched_at` 语义不一致。 | 占位 `fetched_at=0`；统一为抓取完成时间或明确为开始时间。 |
| P2 | UI 倒计时 | `src/strip/graphite.rs:251-254` | `[已证实]` 面板优先使用存储的 `reset_in_sec`，不会随面板重绘递减。 | 轮询间隔较长时倒计时看起来静止。 | 有 `resets_at` 时按当前时间计算；仅倒计时字段接受快照语义。 |
| P2 | 告警状态 | `src/poll.rs:154-156,236-269,356-397` | `[已证实]` 告警状态只遍历当前快照，不清理已消失账号的 key。 | 历史账号状态无限增长；同 row_key 以后重现时可能抑制首次告警。 | 每轮按当前 row_key 集合裁剪状态表。 |
| P2 | 数值健壮性 | `src/providers/deepseek.rs:143-159`、`src/providers/openrouter.rs:183-189` | `[已证实]` DeepSeek 未知币种默认 USD；多个 parser 接受字符串 `NaN/inf` 或不限幅金额。 | 异常上游值显示为错误币种或 `¥NaN`。 | 已知币种白名单；所有金额/百分比过滤 finite 并校验范围。 |
| P2 | 发布 | `Cargo.toml:3`、`installer/quota-bar.iss:14` | `[已证实]` crate 与安装包版本分别硬编码。 | 发版时版本漂移，安装包元数据错误。 | 单一版本源生成安装脚本或 CI 校验一致。 |
| P2 | 文档 | `README.md:56-57`、`src/strip/docking.rs:216-217,269-270,290-291`、`src/strip/dragging.rs:303-305`、`src/browser_login.rs:215-217` | `[已证实]` README 把 5 个 ignored 测试都描述为 CDP Cookie 用例；实际只有 1 个是浏览器 CDP，3 个依赖真实任务栏，1 个是原生拖拽。 | 用户误解测试覆盖与运行条件。 | 按真实依赖分组描述 ignored 测试。 |

### 4.5 承重墙与“切斯特顿栅栏”：不要盲目删改

| 区域 | 证据 | 为什么不能盲改 |
|---|---|---|
| `panic = "unwind"` | `Cargo.toml:42-45`、`src/strip/mod.rs:2438-2451`、`src/poll.rs:168-176` | wndproc 与轮询线程靠 `catch_unwind` 防止单个 panic 带走任务栏/轮询。改 `abort` 会直接失去兜底。 |
| `WS_CHILD + SetParent` 嵌入 | `src/strip/mod.rs:855-895` | 涉及 Explorer 父子关系、消息广播、DPI、坐标与自愈；注释解释了为何不用 AppBar。替换为 AppBar/普通悬浮窗会改变工作区与焦点行为。 |
| 每秒 heal 与 TaskbarCreated 重建 | `src/strip/mod.rs:740-853,2092-2103` | Explorer 重启会销毁 child window；这套逻辑保证 1 秒内自愈。删掉会留下永久无条状态。 |
| 非置顶降级 | `src/strip/mod.rs:872-911` | 嵌入失败时回到非 topmost 浮动条，避免遮挡全屏视频/游戏。 |
| 缺失值保持 `None` | `src/model.rs:1-4,227-254`、`src/model.rs:597-625` | “缺失”与“0%”是不同业务语义；默认填 0 会伪造额度用尽并触发错误告警。 |
| AGY 结构化字段优先 + 5 小时数字边界 | `src/providers/antigravity.rs:179-267,987-1122` | 真实回归：description 中 “15 hours/25 hours” 曾抢占 5h 槽。简化成正则或拼接字符串会复发。 |
| WorkBuddy `ActiveTimeBias` 的 `u32 as i32` | `src/providers/workbuddy.rs:170-199,461-494` | UTC+8 的补码若直接转 i64 会把“今日”起点算到 04:16，导致今日消耗少算。 |
| 旧配置归一与显示白名单兼容 | `src/config.rs:56-80,609-645,916-978` | 旧 `secret_ref`、裸账号 ID、缺字段配置都有真实迁移语义；删除会重置用户账号/显示选择。 |
| 删除账号前先清 `secret_ref` 镜像 | `src/config.rs:549-562` | 不清镜像会被 `normalize` 重新物化，已删除账号“复活”。 |
| 色键字体质量与 AGY Hub UA | `src/strip/paint.rs:14-26`、`src/providers/antigravity.rs:30-39` | 都是真实 Windows/Google 兼容性踩坑结论；改动会产生花屏、403/429。 |
| `guard` 包围所有 wndproc | `src/strip/mod.rs:2438-2475`、`src/strip/panel.rs:567-583`、`src/strip/prompt.rs:405-441` | Rust panic 跨 `extern "system"` 会终止进程；这是 UI 进程的最后防线。 |

### 4.6 结构性债务

| 严重度 | 类别 | 文件:行号 | 问题描述 | 潜在影响 | 建议动作 |
|---|---|---|---|---|---|
| P1 | 上帝模块 | `src/strip/mod.rs:291-327,477-552,560-987,1407-1837,1932-2138` | App 同时管理窗口、消息、布局、账号、登录、托盘、拖拽、自愈、DPI、自启。 | 任意小改动风险扩散；无法独立测试；锁顺序难推理。 | 拆 `AppState`、`WindowHost`、`LayoutCoordinator`、`AuthCoordinator`、`TrayController`。 |
| P1 | 重复解析器 | `src/providers/mimo.rs:538-899`、`src/providers/command_code.rs:189-578` | 两套约 700 行 `norm_mimo` 复制，已出现字符串数字、时间格式、边界处理差异。 | 修一处漏一处；provider 行为不可解释地分叉。 | 提取共享 `quota_parse` crate/module，provider 只声明字段映射。 |
| P1 | 共享工具放错位置 | `src/providers/mimo.rs:6-8,34-258`、`src/providers/opencode_go.rs:9-12`、`src/oauth/loopback.rs:272,301` | 通用 ISO/数字/HTTP/时间工具挂在 MiMo 下，OAuth 反过来依赖 provider。 | 形成隐式 hub 与循环；无法独立复用。 | 新建 `util::{time,json,http}`，消除 provider→provider 工具依赖。 |
| P2 | 配置模型反向依赖 | `src/config.rs:340-351`、`src/providers/mod.rs:24` | Settings 为默认 WorkBuddy URL 引用 provider 实现。 | 配置层无法独立测试/复用；模块循环。 | 默认 URL 移到配置常量或 provider spec 数据。 |
| P2 | 魔法 ID 与手工菜单 | `src/strip/menu.rs:40-100,679-814` | HMENU 命令用连续数字区段与取模映射，类型安全弱。 | 新增 provider/账号槽容易越界或串号；测试需记住布局公式。 | 引入 typed `MenuCmd` 构建器与集中 ID 分配器。 |
| P2 | 超长函数 | `src/strip/mod.rs:560-645,920-987,1081-1405`、`src/providers/mimo.rs:538-899` | 单函数跨越数百行，混合快照、锁、Win32、业务分支。 | 认知负担高，特征测试难以隔离。 | 先抽纯函数，再逐步移动 I/O。 |
| P2 | 版本与协议知识分散 | `src/providers/*`、`src/oauth/*` | 端点、UA、header、字段别名、错误信封、协议注释遍布各 provider。 | 上游变化排查困难，缺少契约测试。 | 建 provider spec + 录制响应契约测试。 |

### 4.7 僵尸代码与烂尾重构

| 严重度 | 类别 | 文件:行号 | 问题描述 | 潜在影响 | 建议动作 |
|---|---|---|---|---|---|
| P1 | 遗留死代码 | `src/providers/mimo.rs:6-12,538-899,1227-1232` | `norm_mimo` 生产路径不再调用，仅测试保留；`MimoProvider.api_key` 也不再使用。文件用 `#![allow(dead_code)]` 压音。 | 约 900 行 fossil 持续增加理解与维护成本，掩盖真实生产路径。 | 移到 `legacy/` 或测试 fixture 工具；确认不再需要后删除。 |
| P2 | 旧单账号路径 | `src/providers/antigravity.rs:674-686,807-819`、`src/providers/codex.rs:237-269` | `run()` 总是调用 `fetch_multi`，AGY/Codex 的旧 `fetch` 生产不可达，但仍保留并依赖旧 `session()` 投影。 | 新旧语义并存，测试可能验证错误路径。 | 明确 trait 为 `fetch_rows`，旧路径仅适配 CLI 或删除。 |
| P2 | 无调用 API | `src/oauth/mod.rs:389-394` | `save_session` 注释明确“当前 crate 内无调用方”，靠 `#[allow(dead_code)]` 保留。 | 提供绕过账号表的旧写通道，未来易误用。 | 删除或迁到显式 legacy 模块。 |
| P2 | 未接入功能 | `src/providers/mod.rs:352-355,371-384`、`src/model.rs:100-110` | Claude/Grok 有 UI、logo、凭据形态，但 fetch 恒返回 unsupported。 | 用户可配置却永远无数据，形成“半成品功能”。 | 明确 feature flag/隐藏入口，或完成实现；不要长期占位。 |
| P2 | 旧坐标字段 | `src/config.rs:146-154`、`src/strip/mod.rs:950-953,1014-1016,1038-1041` | `x_fraction` 文档说忽略，代码仍使用。 | 兼容字段实际是隐藏行为，后续重构容易误判。 | 二选一：真正废弃并迁移，或文档改为兼容读取。 |
| P2 | 测试专用生产 API | `src/model.rs:241-260`、`src/strip/layout.rs:278-290,933-939` | `new_percent`、`rate_limited`、`build_segments`、`fold_segments` 主要服务测试。 | 生产 API 表面被测试需求污染。 | 移到 `test_support` 或保留但明确标注。 |

### 4.8 文档与实现差异

| 严重度 | 类别 | 文件:行号 | 问题描述 | 潜在影响 | 建议动作 |
|---|---|---|---|---|---|
| P1 | 安全承诺 | `README.md:148-151`、`src/providers/workbuddy.rs:29,64-81` | README 说明默认明文并警告；代码也确实只警告，但未强提示到 GUI 菜单层。 | 文档知道风险，用户实际配置时可能只看到 stderr/日志。 | 在添加 WorkBuddy 账号的 GUI 流程中强制确认。 |
| P2 | 布局语义 | `README.md:286`、`src/strip/mod.rs:950-953,1014-1016,1038-1041` | `x_fraction` 声称忽略，实际参与 preferred x 计算。 | 旧配置行为不可预测。 | 修正文档或代码。 |
| P2 | 测试说明 | `README.md:56-57`、`src/strip/docking.rs:216-217,269-270,290-291`、`src/strip/dragging.rs:303-305` | 5 个 ignored 测试被统一描述为 CDP 用例，实际依赖不同。 | 运行者误判需要什么环境。 | 分组列出浏览器、任务栏、拖拽依赖。 |
| P2 | panic 注释 | `src/providers/mod.rs:391-394`、`Cargo.toml:42-45` | 注释称即使改 `abort`，`catch_unwind` 仍能兜 provider panic；实际 `abort` 下 `catch_unwind` 不会展开。 | 未来维护者可能误改发布配置。 | 修正注释，强调 `unwind` 是硬前提。 |
| P2 | 更新时间 | `README.md:17,155-160`、`src/model.rs:460-479`、`src/poll.rs:68-70` | 文档称更新时间来自抓取记录；占位行也生成当前时间，AGY 使用请求前时间。 | Tooltip 可能显示从未抓取的“更新时间”。 | 统一 `fetched_at` 语义并补测试。 |

## 5. 第四阶段：测试现状与可重构性评估

### 5.1 测试规模与形态

| 指标 | 结果 | 证据 |
|---|---:|---|
| `#[test]` 总数 | 354 | 对 40 个 Rust 文件静态统计 |
| `#[ignore]` | 5 | 同上 |
| 默认运行 | 349 | 354 − 5，与 `README.md:56` 一致 |
| 内嵌测试代码 | 约 8,821 行 | 首个 `#[cfg(test)]` 之后 |
| 独立集成测试 | 0 | `tests/` 只有 fixture |
| fixture 文件 | 27 | `tests/fixtures/*.json` |
| 测试覆盖率工具 | 未配置 | CI 无 llvm-cov/tarpaulin/grcov 步骤 |

### 5.2 哪些测试是有效的

| 测试类型 | 代表位置 | 有效性评价 |
|---|---|---|
| Provider 纯解析 + fixture | `src/providers/mimo.rs:1318-1693`、`src/providers/antigravity.rs:864-1294`、`src/providers/stepfun.rs:583-879` | **较高**：直接验证字段映射、缺失值、边界、错误信封；但 fixture 是当前实现快照，不等于上游实时契约。 |
| 轮询纯函数 | `src/poll.rs:419-997` | **较高**：覆盖 store 去重、告警阈值/重发、账号过滤、过期套餐、分组过滤；未覆盖线程调度与配置重载。 |
| 布局纯函数 | `src/strip/layout.rs:984-2153`、`src/strip/geometry.rs:495-741` | **较高**：折叠、DPI、负坐标、分组路由、显示模式都有断言；未覆盖真实托盘几何竞争。 |
| OAuth 账号表纯逻辑 | `src/oauth/mod.rs:488-1017` | **中高**：迁移、upsert、active、删除规则覆盖好；未覆盖真实 token HTTP、并发刷新、损坏存储。 |
| Mock provider `run()` | `src/providers/mod.rs:571-629` | **高**：验证 flatten、空 Vec、panic 兜底和顺序；但 panic 兜底只验证 provider 级空 row_key，未验证多账号身份保留。 |
| 真 HMENU 回读 | `src/strip/menu.rs:843-1571` | **中高**：不是纯 Mock，能发现菜单层级/勾选/文案错误；依赖 Windows 桌面会话。 |
| 真输入框 GUI 测试 | `src/strip/prompt.rs:443-553` | **中**：验证确定/取消/Esc 路径；使用全局 `BUSY` 与 `GUI_LOCK`，并行/无桌面环境可能脆弱。 |
| Ignored 原生测试 | `src/strip/docking.rs:211-321`、`src/strip/dragging.rs:300-472`、`src/browser_login.rs:212-281` | **潜在价值高，但 CI 不运行**：需要真实任务栏、安装实例或 Chromium。 |
| 空壳/过浅测试 | `src/config.rs:1220-1230`、`src/secrets.rs:199-218` | `save_reports_success...` 只做 serde roundtrip，不调用 `Settings::save()`；secrets 只测空值与路径形状。 |

### 5.3 本地运行前置依赖与副作用

**前置依赖**

1. Windows 桌面会话；菜单、输入框、logo、托盘测试会创建真实 Win32 对象。
2. Rust ≥ 1.88 与 MSVC 工具链。
3. 可写临时目录；`config` 损坏测试会创建/删除临时目录。证据：`src/config.rs:1193-1218`。
4. 能访问 Windows Credential Manager；若干测试会读取真实 keyring。
5. 不应在设有所需 provider 环境变量的生产终端中运行，否则部分“无 key”断言可能失败。证据：`src/providers/mod.rs:500-530`、`src/model.rs:133-163`。

**非纯测试副作用**

- `non_oauth_providers_reject_login_with_clear_error` 调用 `logout(DeepSeek)`，会执行真实 `secrets::delete("session/deepseek")`。证据：`src/oauth/mod.rs:986-995`、`src/oauth/mod.rs:461-470`、`src/secrets.rs:36-50`。
- `switch_contract...`、`remove_account_contract...` 会读取真实 OAuth 账号存储。证据：`src/oauth/mod.rs:737-761`。
- `resolve_key_prefers_keyring_then_env` 与 `credentials_resolve_per_account...` 会读取真实 keyring/env。证据：`src/providers/mod.rs:500-530`。
- Ignored 拖拽测试会修改进程环境变量、写临时配置、创建窗口；Ignored 浏览器测试会启动 Chromium。证据：`src/strip/dragging.rs:303-344`、`src/browser_login.rs:215-251`。

### 5.4 关键覆盖缺口

| 缺口 | 证据 | 风险 |
|---|---|---|
| CLI 无测试 | `src/main.rs:122-605` 无 `#[cfg(test)]` | 参数解析、退出码、覆盖凭据失败路径完全未锁定。 |
| 面板无直接测试 | `src/strip/panel.rs:1-583` 无测试 | 点击区域、滚动、失焦、菜单重入、DPI 重建未覆盖。 |
| 轮询线程无测试 | `src/poll.rs:137-206` 仅 `run_cycle` 内部纯函数有测试 | kick 合并、配置重载、panic 后续跑、线程退出未验证。 |
| Settings 实际 I/O 无测试 | `src/config.rs:447-470` 未被 `save_reports_success...` 调用 | 原子写失败、并发临时文件、权限错误、损坏备份均未覆盖。 |
| HTTP/OAuth 传输层无测试 | `src/oauth/antigravity.rs:153-201,388-420`、`src/oauth/codex.rs:179-223,313-350` | 状态码、错误信封、重试、token 轮换只靠代码审阅。 |
| 凭据仓库无抽象 | `src/secrets.rs:13-126` 直接依赖 keyring/DPAPI/fs | 无法模拟写失败、删除失败、回退切换。 |
| 并发写无测试 | `src/config.rs:447-470`、`src/oauth/mod.rs:354-372` | 多进程 CLI/GUI 冲突只能在线上出现。 |
| 真实上游契约无测试 | 所有 provider 测试均喂 fixture | 上游字段改名、HTTP 头变化、限流策略无法在 CI 发现。 |
| 无覆盖率门禁 | `.github/workflows/ci.yml:37-44` | 349 个测试可能掩盖大量未执行生产路径。 |

### 5.5 最适合补特征测试与接缝的位置

| 优先级 | 目标 | 现有优势 | 建议接缝 | 特征测试重点 |
|---|---|---|---|---|
| P0 | CLI 覆盖凭据 | `accounts::add/remove` 已集中 | 注入 `SecretVault` + `SettingsStore`，命令处理器返回结构化结果 | 新写失败时旧凭据/配置必须原样保留；删除失败不得报成功。 |
| P0 | OAuth 永久失败分类 | `is_permanent_refresh_error` 已是纯函数 | 保持纯函数，增加表驱动测试；token HTTP 用 transport trait | 400/401/403/500/invalid_grant 的保留/删除矩阵。 |
| P0 | 配置持久化 | `Settings` serde 已可 roundtrip | `SettingsRepository::{load,save}`，路径可注入 | 保存失败、目录不可写、损坏 JSON、并发写、临时文件遗留。 |
| P1 | OAuth 账号表 | `AccountsFile` 纯逻辑很完整 | `AccountStore` 接口 + 进程内 per-provider 锁 | 损坏 JSON 不自动清空、Codex legacy 迁移、刷新与登录并发。 |
| P1 | Provider 解析 | fixture 测试基础好 | 抽 `parse_response(status, headers, body)` 纯函数 | 每个 provider 的正常/缺失/越界/非有限值/错误信封。 |
| P1 | AGY 抓取重试 | `fetch_quota_json` 已单点 | 注入 `HttpTransport` 与 clock | 请求顺序、最大次数、总 deadline、429 Retry-After、legacy 分槽。 |
| P1 | 轮询周期 | 过滤函数已纯 | `run_cycle_with(loader, registry, clock, store)` | kick 风暴只跑一轮、配置重载、panic 后继续、告警状态裁剪。 |
| P1 | UI 布局 | `screen_content`、`build_segments_ordered` 已纯 | 保留纯函数，注入任务栏几何快照 | 过宽不遮托盘、负坐标副屏、分组钉屏、隐藏池告警。 |
| P2 | 菜单命令 | `map_id/build` 已可离线测 | typed command builder，替代魔法 ID | 全 provider/账号槽/显示器槽边界与 ID 不重叠。 |
| P2 | Win32 生命周期 | 已有 ignored 原生测试 | 建 opt-in integration suite，CI 单独 Windows 桌面 job | TaskbarCreated、WM_DESTROY、DPI、托盘句柄清理。 |
| P2 | 浏览器登录 | CDP 读取已封装 | 注入 `BrowserProcess`、`CdpClient`、`Filesystem` | profile 成功/失败/超时都清理；保存失败不误报成功。 |

**建议的特征测试策略**

1. 先给现有行为拍“金色快照”，尤其是 parser、布局、过滤与告警；不要一边重构一边改断言。
2. 对已知缺陷先写“期望正确行为”的失败测试，再修复；例如 CLI 覆盖失败回滚、OAuth 403 保留会话。
3. 将真实密钥/网络排除在默认测试外；联网契约测试单独标记并 nightly/manual 运行。
4. 为每个 P0/P1 修复配一个回归测试，CI 必须默认运行。

## 6. 第五阶段：分层重构路线图

### 6.1 总体原则

1. **先锁行为，再动结构**：所有 P0/P1 修复先补特征测试。
2. **先事务与错误传播，再拆文件**：当前最大风险是状态被半写，不是代码不够优雅。
3. **小步绞杀**：每次只替换一个 provider、一个仓库或一个 UI 子系统，保留旧路径直到新路径被真实流量验证。
4. **明确爆炸半径**：下列每一步都列出影响范围与验证门禁。

### 6.2 P0：立即拆弹

| 顺序 | 动作 | 具体位置 | 最小修复思路 | 爆炸半径 | 验证 |
|---|---|---|---|---|---|
| P0-1 | 修复 CLI 覆盖凭据事务 | `src/main.rs:202-219,355-371`、`src/accounts.rs:121-189` | 新凭据先写临时/新账号；配置原子切换成功后才删旧凭据；任何失败回滚 | CLI `setkey/setcookie`、账号仓库、keyring | 失败注入测试：新写失败、配置保存失败、旧凭据删除失败 |
| P0-2 | 收紧 OAuth 永久失败判定 | `src/oauth/antigravity.rs:93-98`、`src/oauth/codex.rs:256-262` | 只对明确不可恢复错误删会话；其他错误保留 | AGY/Codex 刷新、账号表、UI 提示 | 状态码 × OAuth error 矩阵测试 |
| P0-3 | WorkBuddy 明文凭据强保护 | `src/providers/workbuddy.rs:27-81`、`src/main.rs:497-510` | 远端 HTTP 默认拒绝或显式 opt-in；优先 HTTPS/回环 | WorkBuddy provider、CLI baseurl、添加账号 UI | 单元测试 + 手动 LAN 验证 |
| P0-4 | 清理浏览器登录 profile | `src/browser_login.rs:128-209` | RAII guard：杀进程树、等待、校验路径、删除 profile | Cookie 登录、文件系统、子进程生命周期 | 成功/失败/超时/取消四条路径测试 |

### 6.3 P1：低风险止血与解耦

| 顺序 | 动作 | 具体位置 | 实施方式 | 爆炸半径 | 验证 |
|---|---|---|---|---|---|
| P1-1 | 保存/删除错误全链路传播 | `src/config.rs:447-470`、`src/accounts.rs:159-189`、`src/oauth/mod.rs:366-372`、`src/strip/mod.rs:1494-1508` | `Result`/`bool` 不再丢弃；UI/CLI 明确反馈；失败回滚内存 | 配置、账号、OAuth、菜单、CLI | 故障注入 + 退出码/气泡断言 |
| P1-2 | 配置与 OAuth 单写者 | `src/config.rs`、`src/oauth/mod.rs`、`src/secrets.rs` | 引入 `SettingsRepository`、`AccountStore`；文件锁或 OS 命名互斥量；唯一 tmp | 所有持久化路径、多进程 CLI | 双进程并发压测、崩溃恢复测试 |
| P1-3 | OAuth 损坏数据保护 | `src/oauth/mod.rs:163-184,354-357` | NotFound/Corrupt 分流；损坏原值备份；禁止自动清空 | OAuth 账号存储 | 半损 JSON、未知 schema、旧 Codex 格式测试 |
| P1-4 | 测试 hermetic 化 | `src/oauth/mod.rs:986-995`、`src/providers/mod.rs:500-530` | 注入内存 SecretVault；临时 LOCALAPPDATA；清理 env | 全部测试基础设施 | CI 在设有假 env/假 keyring 环境仍全绿 |
| P1-5 | AGY 请求预算 | `src/providers/antigravity.rs:624-671,745-778` | 单账号总 deadline、最多 2–3 请求、退避、429 处理 | AGY 抓取、轮询尾延迟 | Mock transport 记录请求序列与耗时 |
| P1-6 | 修复托盘边界 | `src/strip/geometry.rs:445-457`、`src/strip/mod.rs:1009-1019` | 宽度钳到托盘前可用空间；不足则折叠/隐藏 | 任务栏布局、窄屏/竖排 | 纯函数边界测试 + 真机截图 |
| P1-7 | 明确 MiMo 时间戳时区 | `src/providers/mimo.rs:94-99,1193-1199` | 按上游约定选择本地/UTC；记录约定 | MiMo 月窗倒计时 | 中国/UTC/负时区黄金样例 |
| P1-8 | Kimi 月窗账号绑定 | `src/providers/mod.rs:341-346`、`src/providers/kimi_code.rs:77-101` | 逐账号 Cookie；无法绑定时禁用 | Kimi 多账号 | 两账号不同 Cookie 的回归测试 |
| P1-9 | 自启状态核对 | `src/strip/mod.rs:1622-1627,2481-2508` | 注册表写结果回传；启动时校对 | 菜单、注册表、配置 | 成功/失败/权限不足测试 |

### 6.4 P2：中长期架构演进

| 阶段 | 动作 | 切入点 | 爆炸半径 | 退出标准 |
|---|---|---|---|---|
| P2-1 | 提取共享解析/HTTP/时间工具 | 从 `providers/mimo.rs` 抽 `util` 与 `quota_parse` | 所有 provider、OAuth loopback | `config ↔ providers` 与 OAuth→mimo 工具依赖消失；parser 测试不变 |
| P2-2 | Provider 声明式 spec | 端点、鉴权、字段映射、错误信封集中 | 13 个真实 provider | 新增 provider 不再复制数百行 parser；契约测试覆盖 |
| P2-3 | OAuth 存储与刷新服务化 | `AccountStore` + per-provider single-flight | AGY/Codex、账号菜单、轮询 | 并发刷新不丢账号；损坏数据可恢复 |
| P2-4 | 拆分 `strip/mod.rs` | 先抽纯 `AppState`，再抽 `WindowHost`、`LayoutCoordinator`、`AuthCoordinator` | 整个 UI 层，风险最高 | Win32 生命周期测试通过；锁顺序文档化；巨文件降到合理规模 |
| P2-5 | UI 与业务服务解耦 | 菜单/面板不再直接调用 accounts/oauth/providers | `strip::menu`、`strip::panel`、`strip::mod` | UI 只依赖 application service trait；可无窗口测试命令 |
| P2-6 | 配置 schema 版本化 | `Settings` 增加 version/migration 层 | 所有用户配置 | 旧版本可迁移、损坏可恢复、并发写有锁 |
| P2-7 | 可观测性 | 结构化日志、每 provider 耗时/错误指标、最近成功时间 | dblog、poll、provider | 不依赖 GUI 也能诊断“额度为何不刷新” |
| P2-8 | 发布工程 | 单一版本源、安装包 CI、artifact smoke test | Cargo/Inno/CI | 版本一致、产物可启动、升级不丢配置 |

### 6.5 推荐执行顺序

```mermaid
flowchart LR
    A["P0-1 CLI 凭据事务"] --> B["P0-2 OAuth 错误分类"]
    B --> C["P0-3/4 安全与 profile 清理"]
    C --> D["P1-1 错误传播"]
    D --> E["P1-2/3 持久化事务与损坏保护"]
    E --> F["P1-4 测试 hermetic 化"]
    F --> G["P1-5/6/7/8/9 可用性修复"]
    G --> H["P2-1 共享解析层"]
    H --> I["P2-2 Provider spec"]
    I --> J["P2-3 OAuth 服务化"]
    J --> K["P2-4/5 UI 拆分"]
    K --> L["P2-6/7/8 配置、观测、发布"]
```

### 6.6 重构禁区

- 不要在特征测试前删除 `norm_mimo`、旧配置归一、AGY 5 小时边界、WorkBuddy bias 转换。
- 不要把 `panic=unwind` 改为 `abort`。
- 不要用普通悬浮窗替换任务栏 child 嵌入，除非准备重做 Explorer 重启、DPI、多屏与焦点模型。
- 不要先把巨文件机械拆开再补测试；应先抽纯函数和仓库接口。
- 不要在默认测试中引入真实网络或真实 keyring。

## 附录 A：外部端点与协议面

| 服务 | 端点 | 用途 | 证据 |
|---|---|---|---|
| MiMo | `platform.xiaomimimo.com/api/v1/tokenPlan/usage` | 三窗口 | `src/providers/mimo.rs:23` |
| MiMo | `platform.xiaomimimo.com/api/v1/tokenPlan/detail` | 档位/过期/周期 | `src/providers/mimo.rs:24` |
| MiMo | `platform.xiaomimimo.com/api/v1/balance` | 余额 | `src/providers/mimo.rs:20` |
| OpenCode Go | `opencode.ai/zen/go/v1/usage` | 三窗口/余额嗅探 | `src/providers/opencode_go.rs:14` |
| Antigravity | `daily-cloudcode-pa.googleapis.com/v1internal:retrieveUserQuotaSummary` | 首选额度 | `src/providers/antigravity.rs:19-23` |
| Antigravity | `cloudcode-pa.googleapis.com` + `retrieveUserQuota` / `fetchAvailableModels` | host/legacy 回退 | `src/providers/antigravity.rs:19-23,762-778` |
| Codex | `chatgpt.com/backend-api/wham/usage` | 额度/credits | `src/providers/codex.rs:22-24` |
| GLM Z.AI | `api.z.ai/api/monitor/usage/quota/limit` | 额度 | `src/providers/zhipu.rs:23-25` |
| GLM 智谱 | `open.bigmodel.cn/api/monitor/usage/quota/limit` | 额度 | `src/providers/zhipu.rs:28-30` |
| Kimi | `api.kimi.com/coding/v1/usages` | 5h/周 | `src/providers/kimi_code.rs:21` |
| Kimi | `www.kimi.com/.../MembershipService/GetSubscriptionStats` | 月窗 | `src/providers/kimi_code.rs:22-23` |
| Command Code | `api.command-code.com/v1/usage` | 额度 | `src/providers/command_code.rs:19` |
| DeepSeek | `api.deepseek.com/user/balance` | 余额 | `src/providers/deepseek.rs:43` |
| OpenRouter | `openrouter.ai/api/v1/auth/key` | key 额度 | `src/providers/openrouter.rs:17` |
| StepFun | `platform.stepfun.com/api/step.openapi.devcenter.Dashboard/<Method>` | 额度/档位/余额 | `src/providers/stepfun.rs:33-37` |
| StepFun | `platform.stepfun.com/passport/.../RefreshToken` | 会话续期 | `src/providers/stepfun.rs:35-37,258-273` |
| WorkBuddy | `{base}/panel/api/overview`、`{base}/panel/api/usage` | 积分池 | `src/providers/workbuddy.rs:108-120` |
| Google OAuth | `accounts.google.com/o/oauth2/v2/auth`、`oauth2.googleapis.com/token` | 授权/刷新 | `src/oauth/antigravity.rs:54-56` |
| OpenAI OAuth | `auth.openai.com/oauth/authorize`、`auth.openai.com/oauth/token` | 授权/刷新 | `src/oauth/codex.rs:20,179-186,442-453` |
| 回环 | `127.0.0.1:51121`、`127.0.0.1:1455` | OAuth callback | `src/oauth/antigravity.rs:575-587`、`src/oauth/codex.rs:489-496` |
| CDP | `127.0.0.1:<random>/json/list` | Cookie 登录 | `src/browser_login.rs:65-90` |

## 附录 B：环境变量

| Provider | 变量 | 证据 |
|---|---|---|
| MiMo | `XIAOMI_MIMO_API_KEY` / `MIMO_API_KEY` / `MI_MIMO_API_KEY` / `XIAOMI_API_KEY` | `src/model.rs:136-141` |
| MiMo SG | `XIAOMI_MIMO_SG_API_KEY` / `MIMO_SG_API_KEY` / `MI_MIMO_SG_API_KEY` / `MIMO_API_KEY_SG` | `src/model.rs:142-147` |
| MiMo Cookie | `MIMO_USAGE_COOKIE` | `src/providers/mod.rs:128-131` |
| MiMo SG Cookie | `MIMO_SG_USAGE_COOKIE` / `MIMO_USAGE_COOKIE` | `src/providers/mod.rs:131` |
| OpenCode Go | `OPENCODE_GO_API_KEY` / `OPENCODE_API_KEY` | `src/model.rs:148` |
| DeepSeek | `DEEPSEEK_API_KEY` | `src/model.rs:149` |
| OpenRouter | `OPENROUTER_API_KEY` | `src/model.rs:150` |
| WorkBuddy | `WORKBUDDY_API_KEY` / `WB2A_API_KEY` | `src/model.rs:152-153` |
| WorkBuddy URL | `WORKBUDDY_BASE_URL` | `src/config.rs:340-351` |
| GLM | `GLM_API_KEY` / `ZHIPU_API_KEY` / `ZAI_API_KEY` / `Z_AI_API_KEY` / `GLM_ZAI_API_KEY` / `ZHIPUAI_API_KEY` / `BIGMODEL_API_KEY` | `src/model.rs:154`、`src/providers/zhipu.rs:34-51` |
| Kimi | `KIMI_API_KEY` / `MOONSHOT_API_KEY` / `KIMI_CODE_API_KEY` | `src/model.rs:155`、`src/providers/kimi_code.rs:40-45` |
| Kimi Cookie | `KIMI_AUTH_COOKIE` | `src/providers/mod.rs:341-346` |
| Command Code | `COMMAND_CODE_API_KEY` / `COMMANDCODE_API_KEY` / `COMMAND_API_KEY` | `src/providers/command_code.rs:31-36` |
| StepFun | `STEPFUN_OASIS_TOKEN` / `STEPFUN_COOKIE` | `src/providers/mod.rs:132` |
| 本地数据 | `LOCALAPPDATA` | `src/config.rs:372-377`、`src/secrets.rs:96-101`、`src/dblog.rs:19-24` |

## 附录 C：关键符号证据索引

| 主题 | 符号 | 位置 |
|---|---|---|
| 启动与 CLI 分流 | `main`、`handle_cli` | `src/main.rs:35-64,122-146` |
| Provider 注册与并发 | `registry`、`run`、`query_all` | `src/providers/mod.rs:295-438` |
| 轮询周期 | `poll_loop`、`run_cycle` | `src/poll.rs:149-206` |
| 快照存储 | `SnapshotStore` | `src/poll.rs:19-100` |
| 显示过滤 | `filter_display_accounts`、`filter_expired_plans`、`filter_quota_groups` | `src/poll.rs:212-337` |
| 告警 | `evaluate_alerts`、`notify_credential_failures` | `src/poll.rs:230-270,345-417` |
| 配置持久化 | `Settings::load/save` | `src/config.rs:379-470` |
| 凭据仓库 | `secrets::put/get/delete` | `src/secrets.rs:13-55` |
| OAuth 账号表 | `AccountsFile`、`migrate`、`upsert` | `src/oauth/mod.rs:107-329` |
| AGY token | `decide_token`、`refresh_session`、`account_tokens` | `src/oauth/antigravity.rs:239-420` |
| Codex token | `decide_token`、`refresh_session`、`account_tokens` | `src/oauth/codex.rs:284-436` |
| UI 内容投影 | `App::content`、`screen_content` | `src/strip/mod.rs:218-241,411-450` |
| 布局与折叠 | `build_segments_ordered`、`fold_segments_gapped` | `src/strip/layout.rs:296-329,944-972` |
| Win32 兜底 | `guarded`、`wndproc` | `src/strip/mod.rs:2438-2475` |
| 自愈 | `heal_all`、`embed_into_taskbar` | `src/strip/mod.rs:740-895` |
| 托盘 | `update_tray`、`show_balloon` | `src/strip/tray.rs:72-156` |

## 最终结论

这个项目不是“毫无结构的草稿”：它有清晰的 provider 注册表、快照模型、纯函数布局、较全面的 fixture 测试，以及大量针对 Windows/上游真实踩坑的兼容逻辑。**当前最需要解决的也不是重写，而是状态事务与错误传播**：CLI 覆盖凭据、OAuth 刷新删号、配置/OAuth 多写者、保存失败被吞，都是会在真实使用中造成“看起来成功、实际丢数据”的高危路径。

建议按以下顺序推进：

1. **本周**：修复 P0 四项，并为每条路径补失败注入测试。
2. **下一轮**：错误传播、持久化锁、损坏数据保护、测试 hermetic 化、AGY 请求预算与托盘边界。
3. **随后**：提取共享解析层与 provider spec，消除模块循环。
4. **最后**：在特征测试保护下拆分 `strip/mod.rs`，完成 UI/业务解耦。

只要遵循“先锁行为、再小步绞杀、最后拆巨文件”，该项目可以在不重写的前提下显著降低线上风险并恢复可维护性。

