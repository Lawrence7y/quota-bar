//! 本机 **magpie 网关**额度：把它账号池里**每个上游账号各接一行**。
//!
//! magpie 自己就在调度这些账号（Codex / Qoder / MiniMax Code …），并把每个
//! 账号的额度窗口汇总在一个**只听回环、无需凭据**的接口上：
//!
//! - `GET {base}/v1/magpie/quotas`
//!   → `{"object":"list","data":[{provider,name,kind,plan,user,alias,
//!      windows:[{name,used,remaining,resetsAt,display,amount,limit,unit,aside}],
//!      balance,readAt,resets,error}]}`
//!
//! **行模型**：一个 `data[]` 元素 = 一行（`row_key = "magpie:{上游}/{账号}"`，
//! 与 OAuth / key 类多账号行同构，因此显示白名单、逐账号勾选、拖拽排序全部
//! 复用既有机制）。`brand` 记上游供应商标识 —— 条/面板据此选 logo 与短名。
//!
//! **积分型窗口**（`unit: credits` / 名称含 credit）**永不占槽** —— 积分池没有
//! 5h/周/月的重置语义：
//! - 账号**只有**积分窗口（Qoder CN / MiniMax Code 这类纯积分套餐）→ 按
//!   WorkBuddy 网关那种**余额式**显示：`balance` = 剩余积分（`limit - amount`，
//!   上游 `amount` 是**已用**量；无 `amount` 时 `limit × remaining%`；再没有就
//!   回落上游余额串），条上 `余额 3092 cr`，不画血条、不参与低额度百分比告警；
//! - 账号**还有**时间窗口（Codex）→ 时间窗口照常归槽，积分窗口只进面板。
//!
//! **时间窗口归槽**（quota-bar 只有 5小时 / 周 / 月三槽）：
//! 1. 窗口名带时间语义 → 直接归槽（`5 hours` → 5小时、`7 days`/`week` → 周、
//!    `month`/`30 days` → 月）；
//! 2. 名称无时间语义 → 按 `resetsAt` 距今时长归槽（≤12h → 5小时，≤10 天 → 周，
//!    其余 → 月）；没有重置时刻 → 月；
//! 3. `aside: true` 的窗口是明细（`Credits` / `Add-on credits`），**不占槽**；
//! 4. 同槽多个窗口取**已用更高**者（与 Antigravity 跨池投影同判据）。
//!
//! 每个窗口另存一条 `panel_only` 指标（窗口名 + `display` 原文，如
//! `Total credits 1908 / 5000 credits`）—— 面板里既看血条也看原始明细，条上
//! 不占宽度。缺失数值一律 `None`/`None` 指标，绝不默认填 0。

use serde_json::Value;

use crate::model::{
    Metric, Money, MoneyUnit, ProviderId, ProviderSnapshot, UsageWindow, WindowSlot,
};
use crate::providers::QuotaProvider;

/// magpie 网关默认地址（本机回环）。配置项 `magpie_base_url` 或环境变量
/// `MAGPIE_BASE_URL` 可覆盖（换端口 / 指向另一台机器的实例）。
pub const DEFAULT_BASE_URL: &str = "http://127.0.0.1:3425";

const ID: ProviderId = ProviderId::Magpie;

pub struct MagpieProvider {
    base_url: String,
}

impl MagpieProvider {
    pub fn new(base_url: String) -> Self {
        Self { base_url }
    }
}

impl QuotaProvider for MagpieProvider {
    fn id(&self) -> ProviderId {
        ID
    }

    /// 单行入口（CLI / 兜底）：取第一行；一行都没有 → `empty` 错误行。
    fn fetch(&self, http: &ureq::Agent) -> ProviderSnapshot {
        let mut rows = self.fetch_multi(http);
        if rows.is_empty() {
            rows.push(ProviderSnapshot::error(
                ID,
                "empty",
                "magpie 没有返回账号额度",
            ));
        }
        rows.remove(0)
    }

    /// 一轮抓取产出**多行**（每账号一行，顺序 = 上游 `data[]` 序）。
    fn fetch_multi(&self, http: &ureq::Agent) -> Vec<ProviderSnapshot> {
        let base = self.base_url.trim().trim_end_matches('/');
        if base.is_empty() {
            return vec![ProviderSnapshot::error(
                ID,
                "no-base",
                "未配置 magpie 网关地址",
            )];
        }
        let url = format!("{base}/v1/magpie/quotas");
        let body = match http.get(&url).set("Accept", "application/json").call() {
            Ok(resp) => resp.into_string().unwrap_or_default(),
            Err(ureq::Error::Status(code, resp)) => {
                let detail: String = resp
                    .into_string()
                    .unwrap_or_default()
                    .chars()
                    .take(120)
                    .collect();
                return vec![ProviderSnapshot::error(
                    ID,
                    "http",
                    format!("magpie 网关 HTTP {code}：{detail}"),
                )];
            }
            Err(ureq::Error::Transport(t)) => {
                return vec![ProviderSnapshot::error(
                    ID,
                    "http",
                    format!("magpie 网关未运行或不可达（{t}）"),
                )];
            }
        };
        snapshots_from(&body, crate::model::now_sec() as i64)
    }
}

/// 响应体 → 多行快照（纯函数，测试直接喂 fixture）。
///
/// 非 JSON / 缺 `data` 数组 / 空数组都归一成**一条**错误行（绝不 panic，也不
/// 假装"没有额度"）；重复 `row_key` 后者胜（与 `SnapshotStore::replace_all` 同规则）。
pub fn snapshots_from(body: &str, now: i64) -> Vec<ProviderSnapshot> {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return vec![ProviderSnapshot::error(ID, "api", "magpie 返回的不是 JSON")];
    };
    let Some(rows) = value.get("data").and_then(Value::as_array) else {
        return vec![ProviderSnapshot::error(
            ID,
            "api",
            "magpie 响应缺少 data 数组",
        )];
    };
    if rows.is_empty() {
        return vec![ProviderSnapshot::error(
            ID,
            "empty",
            "magpie 没有返回账号额度",
        )];
    }
    let mut out: Vec<ProviderSnapshot> = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let snap = row_to_snapshot(row, index, now);
        if let Some(pos) = out.iter().position(|s| s.row_key() == snap.row_key()) {
            out.remove(pos);
        }
        out.push(snap);
    }
    out
}

/// 一个 `data[]` 元素 → 一行快照。
fn row_to_snapshot(row: &Value, index: usize, now: i64) -> ProviderSnapshot {
    let brand = str_field(row, "provider").unwrap_or("unknown");
    let identity = str_field(row, "user")
        .or_else(|| str_field(row, "alias"))
        .map(str::to_string)
        .unwrap_or_else(|| format!("account-{index}"));

    let mut snap = ProviderSnapshot::new(ID);
    snap.brand = Some(brand.to_string());
    // 行键 = `magpie:{上游}/{账号}`：冒号 / 井号会破坏行键与模块键的解析，替换掉。
    snap.row_key = format!("magpie:{}/{}", sanitize(brand), sanitize(&identity));
    // 面板账号列：掩码别名（`166****5277`）优先于上游 user id。
    snap.account_label = str_field(row, "alias")
        .or_else(|| str_field(row, "user"))
        .map(str::to_string);
    snap.level = str_field(row, "plan").map(str::to_string);
    // 更新时间取上游**实际读取**时刻（`readAt`），不是本地抓取时刻。
    snap.fetched_at = str_field(row, "readAt")
        .and_then(crate::providers::mimo::parse_iso8601)
        .map(|s| s.max(0) as u64)
        .unwrap_or(now.max(0) as u64);

    // 上游明说这一行取不到额度（如"该 key 没有自己的额度"）→ 错误行，照常上条。
    if let Some(err) = str_field(row, "error") {
        snap.error = Some("api".into());
        snap.message = Some(err.to_string());
        return snap;
    }

    let windows: &[Value] = row
        .get("windows")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut slots: [Option<UsageWindow>; 3] = [None, None, None];
    // 积分型窗口（`unit: credits` / 名称含 credit）**永不占槽**：它们没有 5h/周/月
    // 的重置语义。第一个非 aside 的积分窗口是该账号的"主积分池"。
    let mut credit_main: Option<&Value> = None;
    let mut has_time_window = false;
    for w in windows {
        let name = str_field(w, "name").unwrap_or("窗口");
        let used = w.get("used").and_then(number);
        let resets_at = str_field(w, "resetsAt").and_then(crate::providers::mimo::parse_iso8601);
        let aside = w.get("aside").and_then(Value::as_bool).unwrap_or(false);
        let detail = window_detail(w, used);
        if used.is_none() && detail == "--" {
            // 上游这个窗口什么数值都没给：不占槽、也不留一条 "--" 明细
            // （否则整行会被 `has_data` 误判成"有数据"）。
            continue;
        }
        // 每个窗口都留一条面板明细（窗口名 + 上游 display 原文）。
        snap.metrics.push(Metric {
            label: name.to_string(),
            value: detail,
            tone: None,
            panel_only: true,
        });
        if aside {
            continue; // 明细窗口不占槽
        }
        if is_credit_window(w, name) {
            if credit_main.is_none() {
                credit_main = Some(w);
            }
            continue;
        }
        let Some(pct) = used else { continue };
        has_time_window = true;
        let idx = slot_index(classify(name, resets_at, now));
        let candidate = UsageWindow {
            percent: Some(pct),
            resets_at,
            reset_in_sec: None,
            status: None,
        };
        let take = match &slots[idx] {
            None => true,
            Some(cur) => pct > cur.percent.unwrap_or(-1.0),
        };
        if take {
            slots[idx] = Some(candidate);
        }
    }
    let [rolling, weekly, monthly] = slots;
    snap.rolling = rolling;
    snap.weekly = weekly;
    snap.monthly = monthly;

    // **纯积分套餐**（没有任何时间窗口，只有积分池 —— Qoder CN / MiniMax Code）：
    // 按 WorkBuddy 网关那种**余额式**显示 —— 条上 `余额 {剩余} cr`，不画血条、
    // 不参与低额度百分比告警；各积分池的明细留在面板。
    if !has_time_window && let Some(main) = credit_main {
        snap.balance = credit_balance(main, row);
    } else if let Some(balance) = str_field(row, "balance") {
        // 有时间窗口的账号：上游余额串只进面板明细（窗口已表达同一份额度，
        // 再占条上的余额位是重复信息）。
        snap.metrics.push(Metric {
            label: "余额".into(),
            value: balance.to_string(),
            tone: None,
            panel_only: true,
        });
    }
    // 手动重置券（Codex 的 `resets.count`）。
    if let Some(count) = row
        .get("resets")
        .and_then(|r| r.get("count"))
        .and_then(number)
        .filter(|c| *c > 0.0)
    {
        snap.metrics.push(Metric {
            label: "重置券".into(),
            value: format!("{} 张", count as i64),
            tone: None,
            panel_only: true,
        });
    }
    snap
}

/// 窗口明细文案：上游 `display` 原文优先；其次 `amount / limit unit`；再次已用%。
fn window_detail(w: &Value, used: Option<f64>) -> String {
    if let Some(display) = str_field(w, "display") {
        return display.to_string();
    }
    let amount = w.get("amount").and_then(number);
    let limit = w.get("limit").and_then(number);
    let unit = str_field(w, "unit").unwrap_or("");
    match (amount, limit) {
        (Some(a), Some(l)) => format!("{} / {} {unit}", trim_num(a), trim_num(l)),
        (Some(a), None) => format!("{} {unit}", trim_num(a)),
        _ => used
            .map(|p| format!("{p:.0}%"))
            .unwrap_or_else(|| "--".into()),
    }
}

/// 数字去掉无意义的小数尾巴（`1908.0` → `1908`，`1.5` → `1.5`）。
fn trim_num(v: f64) -> String {
    if v.fract().abs() < 1e-9 {
        format!("{}", v as i64)
    } else {
        format!("{v:.2}")
    }
}

/// 该窗口是否是**积分型**（`unit: credits` / 名称含 credit）——积分池没有
/// 5h/周/月的重置语义，**永不占三槽**。
fn is_credit_window(w: &Value, name: &str) -> bool {
    if str_field(w, "unit").is_some_and(|u| u.eq_ignore_ascii_case("credits")) {
        return true;
    }
    name.to_ascii_lowercase().contains("credit")
}

/// 主积分池 → **剩余**积分余额（条上按 WorkBuddy 网关那种余额式显示）。
///
/// 上游 `amount` 是**已用**量（`display: "1908 / 5000 credits"` 且 `used = 38.16%`），
/// 所以剩余 = `limit - amount`；没有 `amount` 时用 `limit × remaining%`；
/// 都没有就回落上游余额串（`800 credits`）。任何一步缺失都返回 `None` ——
/// 绝不拿 0 充数。
fn credit_balance(main: &Value, row: &Value) -> Option<Money> {
    let unit = money_unit_of(str_field(main, "unit").unwrap_or("credits"));
    let limit = main.get("limit").and_then(number);
    let amount = main.get("amount").and_then(number);
    if let (Some(limit), Some(amount)) = (limit, amount) {
        return Some(Money {
            amount: (limit - amount).max(0.0),
            unit,
        });
    }
    if let Some(limit) = limit
        && let Some(remaining) = main.get("remaining").and_then(number)
    {
        return Some(Money {
            amount: (limit * remaining / 100.0).max(0.0),
            unit,
        });
    }
    parse_money(str_field(row, "balance")?)
}

fn money_unit_of(unit: &str) -> MoneyUnit {
    match unit.trim().to_ascii_lowercase().as_str() {
        "usd" | "$" | "dollar" => MoneyUnit::Usd,
        "cny" | "¥" | "rmb" | "yuan" => MoneyUnit::Cny,
        _ => MoneyUnit::Credits,
    }
}

/// 金额串 → `Money`（`800 credits` / `$12.34` / `¥9.9` / `1,234 credits`）。
/// 取不到数字 → `None`。
fn parse_money(text: &str) -> Option<Money> {
    let cleaned = text.replace(',', "");
    let mut num = String::new();
    for c in cleaned.chars() {
        if c.is_ascii_digit() || (c == '.' && !num.is_empty() && !num.contains('.')) {
            num.push(c);
        } else if !num.is_empty() {
            break;
        }
    }
    let amount: f64 = num.parse().ok().filter(|v: &f64| v.is_finite())?;
    let lower = text.to_ascii_lowercase();
    let unit = if lower.contains("credit") {
        MoneyUnit::Credits
    } else if text.contains('$') || lower.contains("usd") {
        MoneyUnit::Usd
    } else if text.contains('¥') || lower.contains("cny") {
        MoneyUnit::Cny
    } else {
        MoneyUnit::Credits
    };
    Some(Money { amount, unit })
}

/// 窗口 → 三槽（规则见模块文档）。
pub fn classify(name: &str, resets_at: Option<i64>, now: i64) -> WindowSlot {
    let n = name.to_ascii_lowercase();
    if n.contains("hour") || n.contains("小时") || n.contains("5h") {
        return WindowSlot::Rolling;
    }
    if n.contains("week") || n.contains("周") || n.contains("7 day") || n.contains("7d") {
        return WindowSlot::Weekly;
    }
    if n.contains("month") || n.contains("月") || n.contains("30 day") {
        return WindowSlot::Monthly;
    }
    if n.contains("day") || n.contains("天") {
        // 其它天数：≤7 天算周窗，更长算月窗。
        return match leading_number(&n) {
            Some(d) if d > 7 => WindowSlot::Monthly,
            _ => WindowSlot::Weekly,
        };
    }
    // 无时间语义的额度池：按重置时刻距今归槽；没有重置时刻 → 月（额度池）。
    match resets_at {
        Some(at) => {
            let left = at - now;
            if left <= 12 * 3600 {
                WindowSlot::Rolling
            } else if left <= 10 * 86_400 {
                WindowSlot::Weekly
            } else {
                WindowSlot::Monthly
            }
        }
        None => WindowSlot::Monthly,
    }
}

fn slot_index(slot: WindowSlot) -> usize {
    match slot {
        WindowSlot::Rolling => 0,
        WindowSlot::Weekly => 1,
        WindowSlot::Monthly => 2,
    }
}

/// 字符串开头的数字（`3 days` → 3）。
fn leading_number(s: &str) -> Option<i64> {
    let digits: String = s
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

/// 行键安全化：冒号 / 井号 / 空白换掉（行键与模块键按 `:` / `#` 解析）。
fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c == ':' || c == '#' || c.is_whitespace() {
                '_'
            } else {
                c
            }
        })
        .collect()
}

fn str_field<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// JSON 数字（拒绝 NaN/inf）。
fn number(v: &Value) -> Option<f64> {
    v.as_f64().filter(|f| f.is_finite())
}

/// 条上的短标签：已知上游给固定短名（宽度预算有限），未知上游取 `name`
/// （截 8 字符）再退到标识原文。
pub fn brand_short(brand: &str, name: Option<&str>) -> String {
    let hit = match brand.to_ascii_lowercase().as_str() {
        "codex" | "chatgpt" | "openai" => Some("Codex"),
        "claude" | "claude-code" | "anthropic" => Some("Claude"),
        "antigravity" => Some("AGY"),
        "qoder" | "qoder-cn" => Some("Qoder"),
        "minimax" | "minimax-code" => Some("MiniMax"),
        "kimi" | "kimi-code" => Some("Kimi"),
        "glm" | "glm-zai" | "glm-zhipu" | "zhipu" | "zai" => Some("GLM"),
        "deepseek" => Some("DS"),
        "openrouter" => Some("OR"),
        "mimo" | "mimo-sg" => Some("MiMo"),
        "stepfun" | "step" => Some("Step"),
        "grok" => Some("Grok"),
        "copilot" | "github-copilot" => Some("Copilot"),
        "cursor" => Some("Cursor"),
        "zcode" => Some("ZCode"),
        "opencode" | "opencode-go" => Some("GO"),
        "commandcode" | "command-code" => Some("Cmd"),
        "workbuddy" => Some("WB"),
        _ => None,
    };
    if let Some(short) = hit {
        return short.to_string();
    }
    let raw = name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(brand);
    raw.chars().take(8).collect()
}

/// Whether an upstream brand represents a ChatGPT/Codex account.
pub fn is_codex_brand(brand: &str) -> bool {
    matches!(
        brand.to_ascii_lowercase().as_str(),
        "codex" | "chatgpt" | "openai"
    )
}

/// 面板里的完整展示名：上游 `name`（`ChatGPT` / `Qoder CN`）优先，退到标识原文。
pub fn brand_display(brand: &str, name: Option<&str>) -> String {
    name.map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(brand)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("magpie_quotas.json");
        std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("读取 fixture magpie_quotas.json 失败：{e}"))
    }

    /// fixture 里的"现在"：2026-12-04T21:00:00+08:00（= 13:00Z）。
    const NOW: i64 = 1_796_389_200;

    fn rows() -> Vec<ProviderSnapshot> {
        snapshots_from(&fixture(), NOW)
    }

    #[test]
    fn time_named_windows_land_in_their_slots() {
        let rows = rows();
        let codex = rows
            .iter()
            .find(|s| s.brand.as_deref() == Some("codex"))
            .expect("codex 行");
        assert_eq!(codex.row_key(), "magpie:codex/bolt@example.com");
        assert_eq!(codex.account_label.as_deref(), Some("bolt@example.com"));
        assert_eq!(codex.level.as_deref(), Some("plus"));
        assert_eq!(codex.rolling.as_ref().unwrap().percent, Some(90.0));
        assert_eq!(codex.weekly.as_ref().unwrap().percent, Some(33.0));
        assert!(codex.monthly.is_none(), "没有月窗 → None（绝不造 0）");
        // 重置时刻解析自上游 ISO-8601（带 +08:00 偏移）。
        assert_eq!(
            codex.rolling.as_ref().unwrap().resets_at,
            crate::providers::mimo::parse_iso8601("2026-12-04T23:35:01+08:00")
        );
        // 面板明细：每个窗口一条（窗口名 + 上游 display 原文）。
        let labels: Vec<&str> = codex.metrics.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(labels, vec!["5 hours", "7 days", "重置券"]);
        assert!(codex.metrics.iter().all(|m| m.panel_only), "明细只进面板");
        assert_eq!(codex.metrics[2].value, "2 张");
        // 更新时间取上游 readAt，不是本地抓取时刻。
        assert_eq!(
            codex.fetched_at as i64,
            crate::providers::mimo::parse_iso8601("2026-12-04T21:14:14.1842265+08:00").unwrap()
        );
        assert!(codex.is_ok() && codex.has_data());
    }

    /// 纯积分套餐（Qoder CN）：**余额式**显示 —— 三槽恒空、`balance` = 剩余积分
    /// （`limit - amount`，上游 `amount` 是已用量），各积分池明细留在面板。
    #[test]
    fn credit_plans_show_remaining_balance_and_keep_pool_details_in_panel() {
        let rows = rows();
        let qoder = rows
            .iter()
            .find(|s| s.row_key() == "magpie:qoder-cn/019eac99-ea4d-76c1-907a-8fedbb83e41f")
            .expect("qoder 行");
        // 积分池不占槽（没有 5h/周/月语义）→ 条上走余额段，不画血条。
        assert!(qoder.rolling.is_none() && qoder.weekly.is_none() && qoder.monthly.is_none());
        let balance = qoder.balance.expect("余额");
        assert_eq!(balance.unit, MoneyUnit::Credits);
        assert!(
            (balance.amount - 3092.0).abs() < 1e-9,
            "5000 - 1908（amount 是已用）"
        );
        assert_eq!(balance.format(), "3092 cr");
        // 每个积分池一条面板明细（aside 明细同理）。
        let labels: Vec<&str> = qoder.metrics.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(
            labels,
            vec![
                "Total credits",
                "Credits",
                "Add-on credits",
                "act-20261201-362"
            ]
        );
        assert_eq!(qoder.metrics[0].value, "1908 / 5000 credits");
        assert_eq!(
            qoder.metrics[3].value, "6 / 1000 credits",
            "act-… 用 amount/limit 兜底"
        );
        assert!(qoder.metrics.iter().all(|m| m.panel_only), "明细只进面板");
        // 掩码别名优先作面板账号名。
        assert_eq!(qoder.account_label.as_deref(), Some("166****5277"));
        assert!(qoder.has_data());
    }

    /// 纯积分套餐（MiniMax Code）：没有 `amount`，用 `limit × remaining%`；三槽恒空。
    #[test]
    fn credit_plan_without_amount_uses_limit_times_remaining() {
        let rows = rows();
        let minimax = rows
            .iter()
            .find(|s| s.brand.as_deref() == Some("minimax-code"))
            .expect("minimax 行");
        assert!(minimax.rolling.is_none() && minimax.weekly.is_none() && minimax.monthly.is_none());
        let balance = minimax.balance.expect("余额");
        assert_eq!(balance.unit, MoneyUnit::Credits);
        assert!((balance.amount - 800.0).abs() < 1e-9, "800 × 100%");
        // 余额已上条 → 上游余额串不再重复进面板。
        let labels: Vec<&str> = minimax.metrics.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(labels, vec!["Credits"]);
    }

    /// 积分余额的三条路径与"取不到就 None"：limit-amount / limit×remaining% /
    /// 上游余额串；都没有 → `None`（绝不造 0）。
    #[test]
    fn credit_balance_paths_and_missing_values() {
        let row = serde_json::json!({});
        let w = |v: serde_json::Value| v;
        assert_eq!(
            credit_balance(
                &w(serde_json::json!({"unit":"credits","amount":1908,"limit":5000})),
                &row
            )
            .unwrap()
            .amount,
            3092.0
        );
        assert_eq!(
            credit_balance(
                &w(serde_json::json!({"unit":"credits","limit":800,"remaining":25})),
                &row
            )
            .unwrap()
            .amount,
            200.0
        );
        // limit 但既无 amount 也无 remaining、且上游没有余额串 → None
        assert!(
            credit_balance(&w(serde_json::json!({"unit":"credits","limit":800})), &row).is_none()
        );
        // 回落上游余额串
        let with_balance = serde_json::json!({"balance": "1,234 credits"});
        assert_eq!(
            credit_balance(&w(serde_json::json!({"unit":"credits"})), &with_balance)
                .unwrap()
                .amount,
            1234.0
        );
        // 已用超过额度（上游脏数据）→ 钳到 0，不出负数
        assert_eq!(
            credit_balance(
                &w(serde_json::json!({"unit":"credits","amount":6000,"limit":5000})),
                &row
            )
            .unwrap()
            .amount,
            0.0
        );
    }

    /// 有时间窗口的账号里，积分窗口**不占槽**（时间窗口照常归槽），余额串只进面板。
    #[test]
    fn credit_windows_never_take_a_slot_next_to_time_windows() {
        let body = r#"{"data":[{"provider":"x","user":"u","balance":"12 credits","windows":[
            {"name":"5 hours","used":40},
            {"name":"Total credits","used":90,"amount":900,"limit":1000,"unit":"credits"}]}]}"#;
        let row = &snapshots_from(body, NOW)[0];
        assert_eq!(row.rolling.as_ref().unwrap().percent, Some(40.0));
        assert!(
            row.weekly.is_none() && row.monthly.is_none(),
            "积分窗口不进月槽"
        );
        assert!(row.balance.is_none(), "有时间窗口 → 不改余额式显示");
        let labels: Vec<&str> = row.metrics.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(labels, vec!["5 hours", "Total credits", "余额"]);
    }

    #[test]
    fn money_strings_parse_by_unit() {
        assert_eq!(parse_money("800 credits").unwrap().unit, MoneyUnit::Credits);
        assert_eq!(parse_money("800 credits").unwrap().amount, 800.0);
        assert_eq!(parse_money("1,234.5 credits").unwrap().amount, 1234.5);
        assert_eq!(parse_money("$12.34").unwrap().unit, MoneyUnit::Usd);
        assert_eq!(parse_money("¥9.9").unwrap().unit, MoneyUnit::Cny);
        assert_eq!(parse_money("credits 42").unwrap().amount, 42.0);
        assert!(parse_money("unlimited").is_none(), "没有数字 → None");
        assert!(parse_money("").is_none());
        assert_eq!(money_unit_of("credits"), MoneyUnit::Credits);
        assert_eq!(money_unit_of("USD"), MoneyUnit::Usd);
        assert_eq!(money_unit_of("¥"), MoneyUnit::Cny);
        assert_eq!(money_unit_of("???"), MoneyUnit::Credits, "未知单位按积分");
    }

    #[test]
    fn upstream_error_row_is_kept_as_an_error_row() {
        let rows = rows();
        let muze = rows
            .iter()
            .find(|s| s.brand.as_deref() == Some("muze"))
            .expect("muze 行");
        assert_eq!(muze.error.as_deref(), Some("api"));
        assert!(
            muze.message
                .as_deref()
                .unwrap()
                .contains("no quota of its own")
        );
        assert!(muze.rolling.is_none() && muze.weekly.is_none() && muze.monthly.is_none());
        assert!(!muze.has_data());
        // 账号身份缺失时用序号兜底，行键仍然稳定可寻址。
        let unknown = rows
            .iter()
            .find(|s| s.brand.as_deref() == Some("mystery"))
            .expect("mystery 行");
        assert_eq!(unknown.row_key(), "magpie:mystery/account-4");
    }

    #[test]
    fn same_slot_keeps_the_more_used_window() {
        let body = r#"{"data":[{"provider":"x","name":"X","user":"u","windows":[
            {"name":"5 hours","used":10},
            {"name":"5 hours (burst)","used":80},
            {"name":"5 hours","used":20}]}]}"#;
        let row = &snapshots_from(body, NOW)[0];
        assert_eq!(row.rolling.as_ref().unwrap().percent, Some(80.0));
        assert_eq!(row.metrics.len(), 3, "三个窗口都留明细");
    }

    #[test]
    fn missing_used_percent_never_becomes_zero() {
        let body = r#"{"data":[{"provider":"x","user":"u","windows":[{"name":"5 hours"}]}]}"#;
        let row = &snapshots_from(body, NOW)[0];
        assert!(row.rolling.is_none(), "没给 used → 不占槽、绝不填 0");
        assert!(row.metrics.is_empty(), "什么数值都没有的窗口不留空明细");
        assert!(!row.has_data());
        assert!(row.is_ok(), "没数据不等于失败");
    }

    #[test]
    fn bad_or_empty_bodies_collapse_to_one_error_row() {
        for (body, code) in [
            ("not json", "api"),
            (r#"{"object":"list"}"#, "api"),
            (r#"{"data":[]}"#, "empty"),
        ] {
            let rows = snapshots_from(body, NOW);
            assert_eq!(rows.len(), 1, "{body}");
            assert_eq!(rows[0].error.as_deref(), Some(code), "{body}");
        }
    }

    #[test]
    fn duplicate_row_keys_keep_the_last_one() {
        let body = r#"{"data":[
            {"provider":"codex","user":"a@x","windows":[{"name":"5 hours","used":10}]},
            {"provider":"codex","user":"a@x","windows":[{"name":"5 hours","used":70}]}]}"#;
        let rows = snapshots_from(body, NOW);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].rolling.as_ref().unwrap().percent, Some(70.0));
    }

    #[test]
    fn row_keys_are_addressable_and_sanitized() {
        let body = r#"{"data":[{"provider":"co:dex","user":"a b#c","windows":[]}]}"#;
        let row = &snapshots_from(body, NOW)[0];
        assert_eq!(row.row_key(), "magpie:co_dex/a_b_c");
        assert_eq!(row.row_provider(), ProviderId::Magpie);
        assert_eq!(row.row_account_id(), Some("co_dex/a_b_c"));
    }

    #[test]
    fn classify_prefers_name_then_reset_distance() {
        let now = NOW;
        let h = |n: i64| Some(now + n * 3600);
        assert_eq!(classify("5 hours", None, now), WindowSlot::Rolling);
        assert_eq!(classify("5 小时", None, now), WindowSlot::Rolling);
        assert_eq!(classify("7 days", None, now), WindowSlot::Weekly);
        assert_eq!(classify("Weekly", None, now), WindowSlot::Weekly);
        assert_eq!(classify("monthly", None, now), WindowSlot::Monthly);
        assert_eq!(classify("30 days", None, now), WindowSlot::Monthly);
        assert_eq!(classify("3 days", None, now), WindowSlot::Weekly);
        assert_eq!(classify("14 days", None, now), WindowSlot::Monthly);
        // 额度池：只看重置时刻距今。
        assert_eq!(classify("Total credits", h(6), now), WindowSlot::Rolling);
        assert_eq!(classify("Total credits", h(72), now), WindowSlot::Weekly);
        assert_eq!(
            classify("Total credits", h(24 * 14), now),
            WindowSlot::Monthly
        );
        assert_eq!(classify("Credits", None, now), WindowSlot::Monthly);
        // 重置时刻已过（上游时钟偏差）→ 归 5 小时槽而不是月。
        assert_eq!(classify("Credits", h(-3), now), WindowSlot::Rolling);
    }

    #[test]
    fn brand_labels_are_short_for_known_upstreams() {
        assert_eq!(brand_short("codex", Some("ChatGPT")), "Codex");
        assert_eq!(brand_short("qoder-cn", Some("Qoder CN")), "Qoder");
        assert_eq!(brand_short("minimax-code", Some("MiniMax Code")), "MiniMax");
        assert_eq!(brand_short("muze", Some("muze")), "muze");
        assert_eq!(
            brand_short("something-long", None),
            "somethin",
            "未知上游截 8 字符"
        );
        assert_eq!(brand_display("codex", Some("ChatGPT")), "ChatGPT");
        assert_eq!(brand_display("muze", None), "muze");
    }

    #[test]
    fn empty_base_url_fails_before_network() {
        let http = crate::providers::make_agent();
        let snap = MagpieProvider::new(String::new()).fetch(&http);
        assert_eq!(snap.error.as_deref(), Some("no-base"));
    }

    #[test]
    fn unreachable_gateway_is_a_single_http_error_row() {
        // 端口 1 上不会有服务：连接立即被拒（不等待 20s 超时）。
        let http = crate::providers::make_agent();
        let rows = MagpieProvider::new("http://127.0.0.1:1".into()).fetch_multi(&http);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].error.as_deref(), Some("http"));
        assert!(rows[0].message.as_deref().unwrap().contains("magpie"));
    }
}
