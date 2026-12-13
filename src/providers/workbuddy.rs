//! 自建 **WorkBuddy 网关**（workbuddy2api）额度：把上游账号池的积分总览接进条。
//!
//! 网关是 OpenAI 兼容的转发层，额度不走 `/v1/*`，而在面板 API（Bearer = 面板
//! `api_key`，与 `config.json` 里的 `api_key` 同一把）：
//!
//! - `GET {base}/panel/api/overview`
//!   → `accounts[]{uid,nickname,credits,credits_total,disabled,cooling,checkin_done}`、
//!   `healthy/total/cooling/disabled`（账号池健康）
//! - `GET {base}/panel/api/usage?from={今日零点}`
//!   → `totals{credits,total_tokens,credits_per_1m_tokens}`（今日消耗）
//!   + `credit_by_account[]`（逐账号今日消耗，与 overview 按 uid 对齐）
//!
//! **一条聚合行**：`balance` = 全池积分合计（`credits` 单位，绝不相乘汇率）；
//! `metrics` = 今日消耗 / 每兆 token 积分；`sub_rows` = 逐账号明细（只进面板）。
//! 没有时间窗口概念（网关额度不按 5h/周/月重置），三窗口恒 `None`；
//! 任何字段缺失都留空/`None`，绝不默认填 0。

use std::collections::HashMap;

use serde_json::Value;

use crate::model::{
    Metric, Money, MoneyUnit, ProviderId, ProviderSnapshot, SubRow,
};
use crate::providers::QuotaProvider;

/// 网关默认地址（本机局域网实例）。配置文件 `workbuddy_base_url` 或环境变量
/// `WORKBUDDY_BASE_URL` 可覆盖 —— 换机器/换端口不用改代码。
pub const DEFAULT_BASE_URL: &str = "http://192.168.1.68:7863";

pub struct WorkBuddyProvider {
    api_key: Option<String>,
    base_url: String,
}

impl WorkBuddyProvider {
    pub fn new(api_key: Option<String>, base_url: String) -> Self {
        Self { api_key, base_url }
    }
}

/// 取主机名部分（`http://192.168.1.68:7863/x` → `192.168.1.68`）。
fn host_of(url: &str) -> &str {
    let rest = url
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(url);
    rest.split(['/', '?', '#']).next().unwrap_or("")
}

/// 取主机名（去端口、去 IPv6 方括号）：`http://[::1]:7863/x` → `::1`。
fn host_only(authority: &str) -> &str {
    match authority.strip_prefix('[') {
        // IPv6 字面量：[::1]:7863
        Some(rest) => rest.split(']').next().unwrap_or(rest),
        None => authority.split(':').next().unwrap_or(authority),
    }
}

/// 是否把凭据送往**非本机**的明文 HTTP 端点。
///
/// 网关默认 `http://192.168.1.68:7863` 是局域网明文：面板 `api_key`（等于网关
/// 管理员凭据）以 Bearer 明文过网。不改默认值（用户自己的部署），但必须让人知道。
pub fn is_plaintext_remote(url: &str) -> bool {
    if !url.starts_with("http://") {
        return false;
    }
    !matches!(host_only(host_of(url)), "127.0.0.1" | "localhost" | "::1")
}

/// 每个进程只写一条日志：轮询每轮都会走到这里，不能刷屏。
fn warn_plaintext_once(base: &str) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static WARNED: AtomicBool = AtomicBool::new(false);
    if !is_plaintext_remote(base) || WARNED.swap(true, Ordering::Relaxed) {
        return;
    }
    crate::dblog::log(&format!(
        "workbuddy: 面板 api_key 正通过明文 HTTP 发往 {}（建议网关启用 TLS 或走 SSH 隧道）",
        host_of(base)
    ));
}

impl QuotaProvider for WorkBuddyProvider {
    fn id(&self) -> ProviderId {
        ProviderId::WorkBuddy
    }

    fn fetch(&self, http: &ureq::Agent) -> ProviderSnapshot {
        const ID: ProviderId = ProviderId::WorkBuddy;
        let Some(key) = self
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
        else {
            return ProviderSnapshot::error(
                ID,
                "no-key",
                "未配置 WorkBuddy 面板密钥（quota-bar setkey workbuddy <key> 或环境变量 WORKBUDDY_API_KEY）",
            );
        };
        let base = self.base_url.trim().trim_end_matches('/');
        if base.is_empty() {
            return ProviderSnapshot::error(ID, "no-base", "未配置 WorkBuddy 网关地址");
        }
        warn_plaintext_once(base);
        let overview = match get_json(http, base, key, "/panel/api/overview") {
            Ok(v) => v,
            Err((code, message)) => return ProviderSnapshot::error(ID, &code, message),
        };
        // 今日消耗是**增强项**：拿不到就只少两行派生指标，绝不让整行失败
        // （overview 才是"还剩多少积分"的唯一来源）。
        let usage = get_json(
            http,
            base,
            key,
            &format!("/panel/api/usage?from={}", local_midnight_unix()),
        )
        .ok();
        snapshot_from(&overview, usage.as_ref())
    }
}

/// GET + JSON 解析（信封/HTTP/非 JSON 统一成 `(code, message)`）。
fn get_json(
    http: &ureq::Agent,
    base: &str,
    key: &str,
    path: &str,
) -> Result<Value, (String, String)> {
    let url = format!("{base}{path}");
    let result = http
        .get(&url)
        .set("Authorization", &format!("Bearer {key}"))
        .set("Accept", "application/json")
        .call();
    let (status, body) = match result {
        Ok(resp) => (resp.status(), resp.into_string().unwrap_or_default()),
        Err(ureq::Error::Status(code, resp)) => (code, resp.into_string().unwrap_or_default()),
        Err(ureq::Error::Transport(t)) => {
            return Err(("http".into(), format!("网关请求失败：{t}")));
        }
    };
    let value: Value = serde_json::from_str(&body).map_err(|_| {
        if status == 401 || status == 403 {
            ("auth".to_string(), "网关拒绝了面板密钥（401）".to_string())
        } else {
            ("http".to_string(), format!("网关 HTTP {status}"))
        }
    })?;
    // 面板错误信封：`{"error":"invalid_api_key","ok":false}`（非 `{error:{...}}`）。
    if let Some(msg) = value.get("error").and_then(Value::as_str) {
        let code = match status {
            401 | 403 => "auth",
            404 => "http",
            _ => "api",
        };
        return Err((code.into(), format!("网关：{msg}")));
    }
    if status != 200 {
        return Err(("http".into(), format!("网关 HTTP {status}")));
    }
    if !value.is_object() {
        return Err(("empty".into(), "网关返回空响应".into()));
    }
    Ok(value)
}

/// 本地当天零点的 unix 秒（`ActiveTimeBias` = 西向分钟，读不到按 UTC）。
/// 网关的 `usage` 用 `from` 秒做区间起点，用它拿"今日"。
///
/// **`ActiveTimeBias` 是 i32 位型**：UTC+8 存的是 `-480`，注册表按 u32 读出
/// 是 `4294966816`（补码）。必须先 `as i32` 回绕再用——直接 `as i64` 会得到
/// 一个荒谬的正值，`from` 落到今天 04:16 而不是 00:00，今日消耗因此少算
/// （实测 2026-11-13：少了一半多）。与 `strip/layout.rs`、`providers/mimo.rs`
/// 的读法保持一致。
fn local_midnight_unix() -> u64 {
    let bias = {
        use winreg::enums::HKEY_LOCAL_MACHINE;
        use winreg::RegKey;
        RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SYSTEM\CurrentControlSet\Control\TimeZoneInformation")
            .ok()
            .and_then(|k| k.get_value::<u32, _>("ActiveTimeBias").ok())
            .map(|b| b as i32 as i64)
            .unwrap_or(0)
    };
    let now = crate::model::now_sec() as i64;
    (midnight_of(now, bias)).max(0) as u64
}

/// 纯函数：给定"现在"与西向分钟 bias，返回**本地当天零点**的 unix 秒。
/// 拆出来是为了能在任意时区下离线测（测试机是 UTC+8，不会碰巧掩盖符号 bug）。
fn midnight_of(now: i64, bias_west_min: i64) -> i64 {
    let local = now - bias_west_min * 60;
    let midnight_local = local - local.rem_euclid(86_400);
    midnight_local + bias_west_min * 60
}

/// overview（+ 可选 usage）→ 快照。纯函数，测试直接喂 fixture。
pub fn snapshot_from(overview: &Value, usage: Option<&Value>) -> ProviderSnapshot {
    const ID: ProviderId = ProviderId::WorkBuddy;
    let mut snap = ProviderSnapshot::new(ID);

    let accounts: &[Value] = overview
        .get("accounts")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    // 余额 = 全池积分合计。**有账号但都没 credits** → None（不造 0）。
    let mut total = 0.0f64;
    let mut have_total = false;
    for acc in accounts {
        if let Some(v) = acc.get("credits").and_then(number) {
            total += v;
            have_total = true;
        }
    }
    if have_total {
        snap.balance = Some(Money {
            amount: total,
            unit: MoneyUnit::Credits,
        });
    }

    // 账号池健康：`healthy/total`；冷却/禁用/暂停有值时进告警色。
    let healthy = overview.get("healthy").and_then(number);
    let total_acc = overview
        .get("total")
        .and_then(number)
        .or_else(|| Some(accounts.len() as f64).filter(|n| *n > 0.0));
    let disabled = overview.get("disabled").and_then(number).unwrap_or(0.0);
    let cooling = overview.get("cooling").and_then(number).unwrap_or(0.0);
    if let (Some(h), Some(t)) = (healthy, total_acc) {
        let bad = disabled > 0.0 || cooling > 0.0 || h < t;
        // 健康度是**余额类**信息（账号池 = 积分池），不进 `level`（那字段是
        // 套餐档位语义，`DisplayMode::Balance` 会把它清掉），走 panel_only 指标。
        snap.metrics.push(Metric {
            label: "账号池".into(),
            value: format!("{} / {} 健康", h as i64, t as i64),
            tone: bad.then(|| "warn".to_string()),
            panel_only: true,
        });
        if bad {
            snap.message = Some(format!(
                "账号池异常：{} 禁用 · {} 冷却",
                disabled as i64, cooling as i64
            ));
        }
    }

    // 今日消耗：总量 + 每兆 token 积分（两者都取上游原值，不自己除）。
    if let Some(totals) = usage.and_then(|u| u.get("totals")) {
        let credits = totals.get("credits").and_then(number);
        let per_m = totals.get("credits_per_1m_tokens").and_then(number);
        let tokens = totals.get("total_tokens").and_then(number);
        if let Some(c) = credits {
            snap.metrics.push(Metric {
                label: "今日".into(),
                value: format!("{c:.2} cr"),
                tone: None,
                panel_only: false,
            });
        }
        if let Some(p) = per_m {
            snap.metrics.push(Metric {
                label: "1M tok".into(),
                value: format!("{p:.2} cr"),
                tone: None,
                panel_only: false,
            });
        }
        // 今日请求/Token 是面板里的一行补充信息（条上不显示）。
        if let Some(t) = tokens {
            // 条上只留「总积分 / 今日消耗 / 1M tok」三样，token 量进面板。
            snap.metrics.push(Metric {
                label: "今日 tok".into(),
                value: format_tokens(t),
                tone: None,
                panel_only: true,
            });
        }
    }

    // 逐账号明细：overview（余额/状态）× usage（今日消耗，按 uid 对齐）。
    let today_by_uid: HashMap<&str, f64> = usage
        .and_then(|u| u.get("credit_by_account"))
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|r| {
                    let key = r.get("key").and_then(Value::as_str)?;
                    let c = r.get("credits").and_then(number)?;
                    Some((key, c))
                })
                .collect()
        })
        .unwrap_or_default();
    for acc in accounts {
        let uid = acc.get("uid").and_then(Value::as_str).unwrap_or("");
        let name = acc
            .get("nickname")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(uid)
            .to_string();
        let balance = acc
            .get("credits")
            .and_then(number)
            .map(|v| Money { amount: v, unit: MoneyUnit::Credits }.format())
            .unwrap_or_default();
        let today = today_by_uid
            .get(uid)
            .map(|c| format!("{c:.2} cr"))
            .unwrap_or_default();
        let (state, warn) = if acc.get("disabled").and_then(Value::as_bool) == Some(true) {
            ("已禁用".to_string(), true)
        } else if acc.get("cooling").and_then(Value::as_bool) == Some(true) {
            ("冷却中".to_string(), true)
        } else if acc.get("checkin_done").and_then(Value::as_bool) == Some(false) {
            ("今日未签到".to_string(), true)
        } else {
            (String::new(), false)
        };
        snap.sub_rows.push(SubRow {
            name,
            balance,
            today,
            state,
            warn,
        });
    }

    // 上游一个账号都没有 → 明确说出来（空表别假装"0 积分"）。
    if accounts.is_empty() && snap.balance.is_none() {
        snap.error = Some("empty".into());
        snap.message = Some("网关没有账号数据".into());
    }
    snap
}

/// JSON 数字（拒绝 NaN/inf，防 `1e400` 之类把合计污染成不可格式化值）。
fn number(v: &Value) -> Option<f64> {
    v.as_f64().filter(|f| f.is_finite())
}

/// token 数按 k/m/b 缩写（与面板一致的读法，条/面板宽度有限）。
fn format_tokens(tokens: f64) -> String {
    if !tokens.is_finite() || tokens < 0.0 {
        return String::new();
    }
    for (suffix, scale) in [("b", 1e9), ("m", 1e6), ("k", 1e3)] {
        if tokens >= scale {
            let v = (tokens / scale * 10.0).round() / 10.0;
            return format!("{v}{suffix}");
        }
    }
    format!("{}", tokens.round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join(name);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("读取 fixture {name} 失败：{e}"));
        serde_json::from_str(&text).expect("fixture 必须是合法 JSON")
    }

    #[test]
    fn sums_credits_and_projects_metrics() {
        let snap = snapshot_from(
            &fixture("workbuddy_overview.json"),
            Some(&fixture("workbuddy_usage.json")),
        );
        assert!(snap.is_ok(), "不该有错误：{:?}", snap.message);
        let balance = snap.balance.expect("余额");
        assert_eq!(balance.unit, MoneyUnit::Credits);
        assert!((balance.amount - 13_752.0).abs() < 1e-6, "{}", balance.amount);
        assert_eq!(balance.format(), "13752 cr");
        // 派生指标：账号池健康 + 今日消耗 + 每兆 token 积分（上游原值）。
        // 条上只画 `panel_only == false` 的三行（余额 + 今日 + 1M tok）。
        let labels: Vec<&str> = snap.metrics.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(labels, vec!["账号池", "今日", "1M tok", "今日 tok"]);
        let strip_labels: Vec<&str> = snap
            .metrics
            .iter()
            .filter(|m| !m.panel_only)
            .map(|m| m.label.as_str())
            .collect();
        assert_eq!(strip_labels, vec!["今日", "1M tok"], "状态栏只留两项");
        assert!(snap.metrics[1].value.ends_with("cr"));
        // 三窗口恒空（网关不按 5h/周/月重置）
        assert!(snap.rolling.is_none() && snap.weekly.is_none() && snap.monthly.is_none());
        assert!(snap.has_data());
    }

    #[test]
    fn sub_rows_join_usage_by_uid_and_flag_bad_states() {
        let snap = snapshot_from(
            &fixture("workbuddy_overview.json"),
            Some(&fixture("workbuddy_usage.json")),
        );
        assert_eq!(snap.sub_rows.len(), 3);
        assert_eq!(snap.sub_rows[0].name, "193****3905");
        assert_eq!(snap.sub_rows[0].balance, "5074 cr");
        // usage 里该 uid 今日消耗 0.02（按 uid 对齐，不是按账号名）
        assert_eq!(snap.sub_rows[0].today, "0.02 cr");
        assert_eq!(snap.sub_rows[1].name, "灯火阑珊");
        // 第三个账号 disabled → 状态 + 告警
        assert_eq!(snap.sub_rows[2].name, "175****7176");
        assert_eq!(snap.sub_rows[2].state, "已禁用");
        assert!(snap.sub_rows[2].warn);
        // 健康度是余额类信息 → panel_only 指标（不是套餐档位 `level`）
        let health = &snap.metrics[0];
        assert_eq!(health.label, "账号池");
        assert_eq!(health.value, "2 / 3 健康");
        assert_eq!(health.tone.as_deref(), Some("warn"), "不健康要告警色");
        assert!(health.panel_only);
        assert_eq!(snap.level, None, "level 是套餐档位语义，网关不占用");
        assert!(snap.message.is_some(), "池子不健康要留痕");
    }

    #[test]
    fn missing_credits_stays_none_not_zero() {
        let overview = serde_json::json!({"accounts":[{"uid":"a","nickname":"A"}]});
        let snap = snapshot_from(&overview, None);
        assert_eq!(snap.balance, None, "一个 credits 都没有 → 不造 0");
        assert_eq!(snap.sub_rows.len(), 1);
        assert_eq!(snap.sub_rows[0].balance, "");
        // usage 缺失 → 没有派生指标；什么都没取到 → 不算"有数据"（条上走占位，
        // 不假装 0 积分）。
        assert!(snap.metrics.is_empty());
        assert!(!snap.has_data());
        assert!(snap.is_ok(), "没数据不等于失败");
    }

    #[test]
    fn empty_pool_reports_error_instead_of_zero_balance() {
        let snap = snapshot_from(&serde_json::json!({"accounts":[]}), None);
        assert_eq!(snap.error.as_deref(), Some("empty"));
        assert_eq!(snap.balance, None);
        assert!(!snap.has_data());
    }

    #[test]
    fn no_key_fails_before_network() {
        let http = crate::providers::make_agent();
        let snap = WorkBuddyProvider::new(None, DEFAULT_BASE_URL.into()).fetch(&http);
        assert_eq!(snap.error.as_deref(), Some("no-key"));
        assert!(snap.message.as_deref().unwrap().contains("WORKBUDDY_API_KEY"));
    }

    /// "今日" 的起点必须是**本地零点**（`from` 参数）。
    /// 回归：`ActiveTimeBias` 是 i32（UTC+8 = -480，u32 读出 = 4294966816），
    /// 直接 `as i64` 会把起点算成当天 04:16，今日消耗因此少算一半多。
    #[test]
    fn midnight_is_local_zero_not_bias_corrupted() {
        // 本地 HH:MM（与 strip/layout.rs::local_hm_core 同款换算，避免跨模块依赖）
        fn hhmm(unix: i64, bias_west_min: i64) -> String {
            let local = unix - bias_west_min * 60;
            let day = local.rem_euclid(86_400);
            format!("{:02}:{:02}", day / 3600, (day % 3600) / 60)
        }
        // 2026-11-13 08:53:31 UTC+8（= 00:53:31Z）
        let now = 1_794_531_211i64;
        let midnight = midnight_of(now, -480);
        assert_eq!(hhmm(midnight, -480), "00:00", "本地零点");
        assert!(midnight <= now && now - midnight < 86_400);
        // 补码读取（旧的错误路径）会落到 04:16：钉住这条不再回归
        let broken = midnight_of(now, 4_294_966_816);
        assert_eq!(
            hhmm(broken, -480),
            "04:16",
            "旧 cast 的偏差（这条断言在提醒：u32 直转 i64 是什么后果）"
        );
        // 东八区以外也正确：UTC（bias 0）/ 印度（-330，+5:30）/ 美东（300，-5h）
        assert_eq!(hhmm(midnight_of(now, 0), 0), "00:00");
        assert_eq!(hhmm(midnight_of(now, -330), -330), "00:00");
        assert_eq!(hhmm(midnight_of(now, 300), 300), "00:00");
        // 跨日边界：本地 00:00 整 → 起点就是自己
        let exact = midnight_of(now, -480);
        assert_eq!(midnight_of(exact, -480), exact);
        // 本地 23:59 → 起点仍是当天零点，不回退到前一天
        assert_eq!(midnight_of(exact + 86_399, -480), exact);
        assert_eq!(midnight_of(exact + 86_400, -480), exact + 86_400);
    }

    #[test]
    fn token_formatting_is_compact() {
        assert_eq!(format_tokens(999.0), "999");
        assert_eq!(format_tokens(1_500.0), "1.5k");
        assert_eq!(format_tokens(6_359_178.0), "6.4m");
        assert_eq!(format_tokens(2_000_000_000.0), "2b");
        assert_eq!(format_tokens(f64::NAN), "");
    }

    /// 明文凭据告警只针对"非本机的 http"：本机回环与 https 都不该报。
    #[test]
    fn plaintext_remote_only_flags_non_loopback_http() {
        assert!(is_plaintext_remote("http://192.168.1.68:7863"));
        assert!(is_plaintext_remote("http://gateway.lan:8080"));
        // 回环（明文但不出网）与任何 https 都不算风险
        assert!(!is_plaintext_remote("http://127.0.0.1:7863"));
        assert!(!is_plaintext_remote("http://localhost:7863"));
        assert!(!is_plaintext_remote("http://[::1]:7863"));
        assert!(!is_plaintext_remote("https://192.168.1.68:7863"));
        // host 解析不吃到端口/路径
        assert_eq!(host_of("http://192.168.1.68:7863/panel/api/x"), "192.168.1.68:7863");
    }
}
