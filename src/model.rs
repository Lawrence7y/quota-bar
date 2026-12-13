//! 额度数据模型：套餐三窗口（5小时 / 周 / 月已用百分比）+ 金额余额。
//!
//! 纪律（沿用 Quota Lens SPEC）：上游缺失的数值一律 `None`，绝不默认填 0 ——
//! 0% 是合法的观测值，只能来自上游响应，不能由"没取到"伪装而来。

use serde::{Deserialize, Serialize};

/// 支持的额度来源。配置文件里 provider map 的 key 即 `as_str()`。
///
/// **serde 名必须与 `as_str()` 一致**：`rename_all = "kebab-case"` 会把
/// `OpenCodeGo` / `DeepSeek` / `OpenRouter` / `StepFun` 写成 `open-code-go`、
/// `deep-seek`、`open-router`、`step-fun` —— 与配置键 / CLI id 不同，故逐个显式
/// rename；单测钉住这条不变量（JSON 是 `quota-bar json` 的对外调试格式）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderId {
    Mimo,
    MimoSg,
    #[serde(rename = "opencode-go")]
    OpenCodeGo,
    Antigravity,
    Codex,
    Claude,
    Grok,
    KimiCode,
    GlmZai,
    GlmZhipu,
    CommandCode,
    #[serde(rename = "deepseek")]
    DeepSeek,
    #[serde(rename = "openrouter")]
    OpenRouter,
    /// 阶跃星辰 StepFun（platform.stepfun.com）。
    #[serde(rename = "stepfun")]
    StepFun,
    /// 自建 WorkBuddy 网关（workbuddy2api）：聚合上游多账号的积分池。
    /// 额度形态 = 金额-only（积分），另附今日消耗与每兆积分两项派生指标。
    #[serde(rename = "workbuddy")]
    WorkBuddy,
    /// 本机 **magpie 网关**（默认 `127.0.0.1:3425`）：它账号池里每个上游账号
    /// 各接一行（`/v1/magpie/quotas`）。无需凭据 —— 接口只听回环。
    #[serde(rename = "magpie")]
    Magpie,
}

impl ProviderId {
    /// 展示/配置顺序：核心三家在前。
    pub const ALL: [ProviderId; 16] = [
        ProviderId::Mimo,
        ProviderId::MimoSg,
        ProviderId::OpenCodeGo,
        ProviderId::Antigravity,
        ProviderId::Codex,
        ProviderId::Claude,
        ProviderId::Grok,
        ProviderId::KimiCode,
        ProviderId::GlmZai,
        ProviderId::GlmZhipu,
        ProviderId::CommandCode,
        ProviderId::DeepSeek,
        ProviderId::OpenRouter,
        ProviderId::StepFun,
        ProviderId::WorkBuddy,
        ProviderId::Magpie,
    ];

    /// 配置文件 / CLI 使用的稳定字符串 key。
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderId::Mimo => "mimo",
            ProviderId::MimoSg => "mimo-sg",
            ProviderId::OpenCodeGo => "opencode-go",
            ProviderId::Antigravity => "antigravity",
            ProviderId::Codex => "codex",
            ProviderId::Claude => "claude",
            ProviderId::Grok => "grok",
            ProviderId::KimiCode => "kimi-code",
            ProviderId::GlmZai => "glm-zai",
            ProviderId::GlmZhipu => "glm-zhipu",
            ProviderId::CommandCode => "command-code",
            ProviderId::DeepSeek => "deepseek",
            ProviderId::OpenRouter => "openrouter",
            ProviderId::StepFun => "stepfun",
            ProviderId::WorkBuddy => "workbuddy",
            ProviderId::Magpie => "magpie",
        }
    }

    pub fn parse(s: &str) -> Option<ProviderId> {
        let canonical = match s {
            "chatgpt" => "codex",
            "step" => "stepfun",
            _ => s,
        };
        ProviderId::ALL.into_iter().find(|p| p.as_str() == canonical)
    }

    /// 面板/菜单里的完整展示名。
    pub fn display_name(self) -> &'static str {
        match self {
            ProviderId::Mimo => "小米 MiMo",
            ProviderId::MimoSg => "小米 MiMo 新加坡",
            ProviderId::OpenCodeGo => "OpenCode Go",
            ProviderId::Antigravity => "Google Antigravity",
            ProviderId::Codex => "ChatGPT / Codex (OpenAI)",
            ProviderId::Claude => "Claude",
            ProviderId::Grok => "Grok",
            ProviderId::KimiCode => "Kimi Code",
            ProviderId::GlmZai => "GLM Z.AI",
            ProviderId::GlmZhipu => "GLM 智谱",
            ProviderId::CommandCode => "Command Code",
            ProviderId::DeepSeek => "DeepSeek",
            ProviderId::OpenRouter => "OpenRouter",
            ProviderId::StepFun => "阶跃星辰 StepFun",
            ProviderId::WorkBuddy => "WorkBuddy 网关",
            ProviderId::Magpie => "magpie 网关",
        }
    }

    /// 任务栏条上的短标签（宽度预算有限，见 strip 布局）。
    pub fn short_name(self) -> &'static str {
        match self {
            ProviderId::Mimo | ProviderId::MimoSg => "MiMo",
            ProviderId::OpenCodeGo => "GO",
            ProviderId::Antigravity => "AGY",
            ProviderId::Codex => "Codex",
            ProviderId::Claude => "Claude",
            ProviderId::Grok => "Grok",
            ProviderId::KimiCode => "Kimi",
            ProviderId::GlmZai => "Z.AI",
            ProviderId::GlmZhipu => "智谱",
            ProviderId::CommandCode => "Cmd",
            ProviderId::DeepSeek => "DS",
            ProviderId::OpenRouter => "OR",
            ProviderId::StepFun => "Step",
            ProviderId::WorkBuddy => "WB",
            ProviderId::Magpie => "MAG",
        }
    }

    /// 该 provider 的 API key 环境变量候选（优先级从高到低，dsh 插件同款）。
    pub fn env_key_names(self) -> &'static [&'static str] {
        match self {
            ProviderId::Mimo => &[
                "XIAOMI_MIMO_API_KEY",
                "MIMO_API_KEY",
                "MI_MIMO_API_KEY",
                "XIAOMI_API_KEY",
            ],
            ProviderId::MimoSg => &[
                "XIAOMI_MIMO_SG_API_KEY",
                "MIMO_SG_API_KEY",
                "MI_MIMO_SG_API_KEY",
                "MIMO_API_KEY_SG",
            ],
            ProviderId::OpenCodeGo => &["OPENCODE_GO_API_KEY", "OPENCODE_API_KEY"],
            ProviderId::DeepSeek => &["DEEPSEEK_API_KEY"],
            ProviderId::OpenRouter => &["OPENROUTER_API_KEY"],
            ProviderId::StepFun => &[],
            // 网关面板 api_key（写进 keyring 后即免环境变量）。
            ProviderId::WorkBuddy => &["WORKBUDDY_API_KEY", "WB2A_API_KEY"],
            // 本机网关：额度接口无需凭据（地址走 MAGPIE_BASE_URL / 配置项）。
            ProviderId::Magpie => &[],
            ProviderId::GlmZai | ProviderId::GlmZhipu => &["GLM_API_KEY", "ZHIPU_API_KEY"],
            ProviderId::KimiCode => &["KIMI_API_KEY", "MOONSHOT_API_KEY"],
            // OAuth 类（Antigravity/Codex/Claude/Grok）没有静态 API key。
            ProviderId::Antigravity
            | ProviderId::Codex
            | ProviderId::Claude
            | ProviderId::Grok
            | ProviderId::CommandCode => &[],
        }
    }
}

/// 凭据形态（「添加供应商」菜单据此分流：API key / 平台 Cookie / OAuth 登录）。
/// 与 `env_key_names` 的空表语义独立——command-code 虽在空表（env 走
/// `env_fallback`），本质是 Bearer key 类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialKind {
    ApiKey,
    Cookie,
    OAuth,
    /// **无需凭据**的本机网关（magpie）：额度接口只听回环，"已添加" = 启用。
    Local,
}

impl ProviderId {
    /// 该 provider 的凭据形态：MiMo 系 / StepFun = 平台 Cookie（前者 Bearer 端点
    /// 已下线、后者 API key 查不了额度）；Antigravity / Codex = OAuth 登录；
    /// 其余全部 = API key。
    pub fn credential_kind(self) -> CredentialKind {
        match self {
            ProviderId::Mimo | ProviderId::MimoSg | ProviderId::StepFun => CredentialKind::Cookie,
            ProviderId::Antigravity | ProviderId::Codex => CredentialKind::OAuth,
            ProviderId::Magpie => CredentialKind::Local,
            _ => CredentialKind::ApiKey,
        }
    }

    /// 该 provider 是否走 OAuth 账号表（多账号会话；见 `oauth::uses_account_store`）。
    pub fn uses_oauth_accounts(self) -> bool {
        matches!(self.credential_kind(), CredentialKind::OAuth)
    }

    /// Cookie 类 provider 的**取 Cookie 指引**（输入框提示行；各站路径不同）。
    pub fn cookie_source_hint(self) -> &'static str {
        match self {
            ProviderId::Mimo | ProviderId::MimoSg => {
                "platform.xiaomimimo.com → F12 → Network → 复制任意 /api/ 请求的 Cookie 请求头；留空取消。"
            }
            ProviderId::StepFun => {
                "platform.stepfun.com → F12 → Application → Cookies → 复制 Oasis-Token 的值；留空取消。"
            }
            _ => "复制平台 Cookie 请求头；留空取消。",
        }
    }
}

/// 三个展示窗口（与 dsh 插件 badge 顺序一致：5小时 / 周 / 月）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowSlot {
    Rolling,
    Weekly,
    Monthly,
}

impl WindowSlot {
    pub const ALL: [WindowSlot; 3] = [WindowSlot::Rolling, WindowSlot::Weekly, WindowSlot::Monthly];

    pub fn label(self) -> &'static str {
        match self {
            WindowSlot::Rolling => "5小时",
            WindowSlot::Weekly => "周",
            WindowSlot::Monthly => "月",
        }
    }
}

/// 一个窗口的观测值。全部 Option：缺失即未知。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct UsageWindow {
    /// 已用百分比 0–100（"0% 3% 63%" 里的数字）。
    pub percent: Option<f64>,
    /// 重置时刻（unix 秒）。
    pub resets_at: Option<i64>,
    /// 距重置秒数（上游直接给倒计时或由 resets_at 推算）。
    pub reset_in_sec: Option<f64>,
    /// 上游状态串（如 `rate-limited`）。
    pub status: Option<String>,
}

impl UsageWindow {
    /// 测试与后续批次构造用（面板/告警的便捷入口）。
    #[allow(dead_code)]
    pub fn new_percent(pct: f64) -> Self {
        Self {
            percent: Some(pct),
            ..Default::default()
        }
    }

    /// 已用百分比，钳到 0–100（上游偶发越界值不外溢到显示层）。
    pub fn pct(&self) -> Option<f64> {
        self.percent.map(|p| p.clamp(0.0, 100.0))
    }

    /// 上游限流状态（如 OpenCode `rate-limited`，面板可显示"限流"）。
    #[allow(dead_code)]
    pub fn rate_limited(&self) -> bool {
        self.status.as_deref() == Some("rate-limited")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MoneyUnit {
    Cny,
    Usd,
    Credits,
}

impl MoneyUnit {
    pub fn format(self, amount: f64) -> String {
        match self {
            MoneyUnit::Cny => format!("¥{amount:.2}"),
            MoneyUnit::Usd => format!("${amount:.2}"),
            MoneyUnit::Credits => {
                // credits 常为整数；带小数时不显示无意义的 .00
                if amount.fract().abs() < 1e-9 {
                    format!("{} cr", amount as i64)
                } else {
                    format!("{amount:.2} cr")
                }
            }
        }
    }
}

/// 金额类额度（余额）。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Money {
    pub amount: f64,
    pub unit: MoneyUnit,
}

impl Money {
    pub fn format(&self) -> String {
        self.unit.format(self.amount)
    }
}

/// Antigravity 按模型组拆分的一个额度池（Gemini / 第三方 / Gemini4 …）。
///
/// 上游 `retrieveUserQuotaSummary` 的 `groups[].displayName` 决定池归属：
/// `id` 是稳定键（配置 `display_quota_groups` 按它开关显示），`label` 是
/// 面板/菜单展示名；`rolling`/`weekly`/`monthly` 是**该池内**同槽取已用
/// 最高的投影（Gemini4 等只有周窗的池，其余槽为 `None`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct QuotaGroup {
    pub id: String,
    pub label: String,
    pub rolling: Option<UsageWindow>,
    pub weekly: Option<UsageWindow>,
    pub monthly: Option<UsageWindow>,
}

impl QuotaGroup {
    pub fn window(&self, slot: WindowSlot) -> Option<&UsageWindow> {
        match slot {
            WindowSlot::Rolling => self.rolling.as_ref(),
            WindowSlot::Weekly => self.weekly.as_ref(),
            WindowSlot::Monthly => self.monthly.as_ref(),
        }
    }

    /// 该池消耗最严重的窗口（分组 chip 的边框色 / 告警判据同款语义）。
    pub fn worst_used(&self) -> Option<(WindowSlot, f64)> {
        WindowSlot::ALL
            .into_iter()
            .filter_map(|slot| self.window(slot).and_then(|w| w.pct()).map(|p| (slot, p)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// 状态栏标签列的短标签（宽度预算有限）：
    /// Gemini → `G`、第三方 → `3P`、Gemini4 → `G4`；未知池取展示名的字母数字
    /// 前 3 个大写（取不到 → `M`）。
    pub fn short_tag(&self) -> String {
        match self.id.as_str() {
            "gemini" => "G".into(),
            "third_party" => "3P".into(),
            "gemini4" => "G4".into(),
            _ => {
                let tag: String = self
                    .label
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .map(|c| c.to_ascii_uppercase())
                    .take(3)
                    .collect();
                if tag.is_empty() { "M".into() } else { tag }
            }
        }
    }
}

/// 一条**派生指标**（非百分比额度）：`今日消耗 28.03 cr`、`4.9 cr/M token`。
///
/// 只用于展示（条上跟余额后面、面板里成行），**不参与**「最紧张窗口」与
/// 低额度告警 —— 它们没有"剩余百分比"的语义。`tone` 决定数值颜色
/// （`None` = 常规前景色）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default)]
pub struct Metric {
    pub label: String,
    pub value: String,
    /// 数值强调色语义：`None` = 常规；`Some("warn")` = 告警色。
    pub tone: Option<String>,
    /// 只进详情面板、不上状态栏（任务栏宽度有限，次要观测值留给面板）。
    pub panel_only: bool,
}

/// 上游池的逐账号明细（详情面板专用；条上不画）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default)]
pub struct SubRow {
    /// 账号名（上游昵称，如 `150****8440`）。
    pub name: String,
    /// 余额（积分）文本；缺失 = 空串。
    pub balance: String,
    /// 今日消耗文本；缺失 = 空串。
    pub today: String,
    /// 状态说明（`正常` / `冷却中` / `已禁用` / `签到未做` …）；空 = 不显示。
    pub state: String,
    /// 该行是否为异常态（面板用告警色画状态）。
    pub warn: bool,
}

/// 组池列表投影回顶层三窗口（过滤隐藏组后重算顶层用）：同槽取已用最高。
pub fn project_groups_top(
    groups: &[QuotaGroup],
) -> (Option<UsageWindow>, Option<UsageWindow>, Option<UsageWindow>) {
    let mut out: [Option<UsageWindow>; 3] = [None, None, None];
    for g in groups {
        for (idx, slot) in [WindowSlot::Rolling, WindowSlot::Weekly, WindowSlot::Monthly]
            .into_iter()
            .enumerate()
        {
            let Some(w) = g.window(slot) else { continue };
            let take = match &out[idx] {
                None => true,
                // 与 providers::antigravity::project 同判据：raw percent 比 max
                Some(cur) => w.percent.unwrap_or(-1.0) > cur.percent.unwrap_or(-1.0),
            };
            if take {
                out[idx] = Some(w.clone());
            }
        }
    }
    (out[0].take(), out[1].take(), out[2].take())
}

/// 单个 provider 的一次观测结果（面板一行 = 一个 snapshot）。
///
/// `row_key`：条/存储层的行标识。默认空 = 归一为 `provider.as_str()`；
/// 多账号 provider（Antigravity）为每个账号生成独立行：
/// `"{provider}:{account_id}"`（account_id 为24位hex，不含`:`，前缀解析无歧义）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProviderSnapshot {
    pub provider: ProviderId,
    /// 行键（见类型文档）；空串经 [`ProviderSnapshot::row_key`] 归一。
    #[serde(default)]
    pub row_key: String,
    /// 账号提示（Antigravity 邮箱等），条上不显示、面板里显示。
    pub account_label: Option<String>,
    /// 会员档位（GLM level、Kimi membership 等）。
    pub level: Option<String>,
    /// **上游供应商标识**（magpie 行专用）：条/面板按它选 logo 与短名
    /// （`codex` / `qoder-cn` / `minimax-code` …），账号是"网关里的哪个号"。
    /// `None` = 用本 provider 自己的标识（其余 provider 恒 None）。
    #[serde(default)]
    pub brand: Option<String>,
    /// 按模型组拆分的额度池（Antigravity：Gemini / 第三方 / Gemini4）。
    /// 空表 = 上游没有分组信息（其它 provider / AGY 抓取失败），显示层走
    /// 顶层三窗口的合并语义。顶层 `rolling/weekly/monthly` 恒为跨池最差投影
    /// （过滤隐藏组后在轮询侧重算，见 `poll::filter_quota_groups`）。
    #[serde(default)]
    pub groups: Vec<QuotaGroup>,
    /// 套餐**已过期**（上游明确告知时置位：MiMo `tokenPlan/detail.expired`、
    /// StepFun `subscription.expired_at` 已过）。显示层据此隐藏整行
    /// （见 `poll::filter_expired_plans` + `Settings::hide_expired_plans`）；
    /// `quota-bar json` 仍照常输出（调试可见）。
    pub plan_expired: bool,
    pub rolling: Option<UsageWindow>,
    pub weekly: Option<UsageWindow>,
    pub monthly: Option<UsageWindow>,
    /// OpenCode Go 专用：超额度后改扣 Zen 余额。
    pub use_balance: bool,
    /// 金额类余额（能取到才显示）。
    pub balance: Option<Money>,
    /// 自建网关的**派生指标行**（WorkBuddy：今日消耗积分 / 每兆 token 积分）。
    /// 全是展示用文本 + 严重度着色，不参与「最紧张窗口」与低额度告警
    /// （它们不是百分比额度）。空表 = 无派生指标。
    #[serde(default)]
    pub metrics: Vec<Metric>,
    /// 上游池的**逐账号明细**（WorkBuddy：每个上游账号的积分 / 消耗 / 状态）。
    /// 只出现在详情面板（条上保持一行聚合）；空表 = 无明细。
    #[serde(default)]
    pub sub_rows: Vec<SubRow>,
    /// 错误码（`no-key` / `http` / `api` / `exec` …）。
    pub error: Option<String>,
    /// 错误详情（展示给用户）。
    pub message: Option<String>,
    /// 观测时刻（unix 秒）。
    pub fetched_at: u64,
}

impl ProviderSnapshot {
    pub fn new(provider: ProviderId) -> Self {
        Self {
            provider,
            row_key: String::new(),
            account_label: None,
            level: None,
            brand: None,
            groups: Vec::new(),
            plan_expired: false,
            rolling: None,
            weekly: None,
            monthly: None,
            use_balance: false,
            balance: None,
            metrics: Vec::new(),
            sub_rows: Vec::new(),
            error: None,
            message: None,
            fetched_at: now_sec(),
        }
    }

    /// 构造一个仅含错误的快照（凭证缺失、请求失败等）。
    pub fn error(provider: ProviderId, code: &str, message: impl Into<String>) -> Self {
        let mut s = Self::new(provider);
        s.error = Some(code.to_string());
        s.message = Some(message.into());
        s
    }

    /// 行键（空串归一为 provider key）。
    pub fn row_key(&self) -> &str {
        if self.row_key.is_empty() {
            self.provider.as_str()
        } else {
            &self.row_key
        }
    }

    /// 从行键反解所属 provider（`antigravity:abcd…` → Antigravity；
    /// 解析失败回落到字段值，保证旧数据/手改数据不 panic）。
    pub fn row_provider(&self) -> ProviderId {
        self.row_key
            .split(':')
            .next()
            .and_then(ProviderId::parse)
            .unwrap_or(self.provider)
    }

    /// 多账号行的账号 id（`{provider}:{account_id}` 的后半段；单行 → None）。
    pub fn row_account_id(&self) -> Option<&str> {
        let key = self.row_key();
        key.split_once(':').map(|(_, id)| id)
    }

    pub fn window(&self, slot: WindowSlot) -> Option<&UsageWindow> {
        match slot {
            WindowSlot::Rolling => self.rolling.as_ref(),
            WindowSlot::Weekly => self.weekly.as_ref(),
            WindowSlot::Monthly => self.monthly.as_ref(),
        }
    }

    /// 消耗最严重（已用百分比最高）的窗口 —— 任务栏条上显示的那个数字。
    pub fn worst_used(&self) -> Option<(WindowSlot, f64)> {
        WindowSlot::ALL
            .into_iter()
            .filter_map(|slot| self.window(slot).and_then(|w| w.pct()).map(|p| (slot, p)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// 是否拿到了套餐窗口或余额（区分"有内容"和"只有错误/空"）。
    pub fn has_data(&self) -> bool {
        self.rolling.is_some()
            || self.weekly.is_some()
            || self.monthly.is_some()
            || self.balance.is_some()
            // 派生指标也是有效内容（网关只给消耗、余额一时取不到时不该判空）。
            || !self.metrics.is_empty()
    }

    pub fn is_ok(&self) -> bool {
        self.error.is_none()
    }
}

pub fn now_sec() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_keys_roundtrip_and_order_is_stable() {
        for id in ProviderId::ALL {
            assert_eq!(ProviderId::parse(id.as_str()), Some(id));
            assert!(!id.display_name().is_empty());
            assert!(!id.short_name().is_empty());
        }
        // config 顺序 = ALL 顺序：核心三家在前
        let mut sorted = ProviderId::ALL;
        sorted.sort();
        assert_eq!(sorted[0], ProviderId::Mimo);
        assert_eq!(sorted[1], ProviderId::MimoSg);
        assert_eq!(sorted[2], ProviderId::OpenCodeGo);
        assert_eq!(sorted[3], ProviderId::Antigravity);
    }

    #[test]
    fn chatgpt_alias_uses_codex_oauth_and_stable_storage() {
        let id = ProviderId::parse("chatgpt").unwrap();
        assert_eq!(id, ProviderId::Codex);
        assert_eq!(id.credential_kind(), CredentialKind::OAuth);
        assert_eq!(id.as_str(), "codex");
        assert_eq!(ProviderId::parse("step"), Some(ProviderId::StepFun));
    }

    /// serde 名 == `as_str()`（配置键 / CLI id / JSON 输出三处同一个串）。
    #[test]
    fn serde_name_matches_as_str_for_every_provider() {
        for id in ProviderId::ALL {
            let json = serde_json::to_string(&id).unwrap();
            assert_eq!(
                json,
                format!("\"{}\"", id.as_str()),
                "{id:?} 的 serde 名与 as_str() 不一致（JSON 输出会对不上配置键）"
            );
            let back: ProviderId = serde_json::from_str(&json).unwrap();
            assert_eq!(back, id);
        }
    }

    #[test]
    fn missing_values_stay_none_and_worst_ignores_them() {
        let mut s = ProviderSnapshot::new(ProviderId::Mimo);
        // 没取到 ≠ 0%：worst 不应把 None 当 0 混进来
        assert_eq!(s.worst_used(), None);
        assert!(!s.has_data());

        s.monthly = Some(UsageWindow::new_percent(63.0));
        s.weekly = Some(UsageWindow::new_percent(3.0));
        // rolling 缺失 → 不参与"最严重"计算（而不是当成 0%）
        assert_eq!(s.worst_used(), Some((WindowSlot::Monthly, 63.0)));
        assert!(s.has_data());
    }

    #[test]
    fn worst_clamps_out_of_range_upstream_values() {
        let mut s = ProviderSnapshot::new(ProviderId::OpenCodeGo);
        s.rolling = Some(UsageWindow {
            percent: Some(350.0),
            ..Default::default()
        });
        assert_eq!(s.worst_used(), Some((WindowSlot::Rolling, 100.0)));
        let mut s2 = ProviderSnapshot::new(ProviderId::OpenCodeGo);
        s2.weekly = Some(UsageWindow {
            percent: Some(-4.0),
            ..Default::default()
        });
        assert_eq!(s2.worst_used().unwrap().1, 0.0);
    }

    #[test]
    fn money_formats_by_unit() {
        assert_eq!(Money { amount: 12.34, unit: MoneyUnit::Cny }.format(), "¥12.34");
        assert_eq!(Money { amount: 5.0, unit: MoneyUnit::Usd }.format(), "$5.00");
        assert_eq!(Money { amount: 42.0, unit: MoneyUnit::Credits }.format(), "42 cr");
        assert_eq!(Money { amount: 42.5, unit: MoneyUnit::Credits }.format(), "42.50 cr");
    }

    #[test]
    fn snapshot_serde_keeps_none_as_none() {
        let s = ProviderSnapshot::error(ProviderId::Mimo, "no-key", "未配置 API Key");
        let json = serde_json::to_string(&s).unwrap();
        let back: ProviderSnapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(back.rolling, None);
        assert_eq!(back.error.as_deref(), Some("no-key"));
        // 缺字段的旧 JSON 也能解析（UsageWindow 全 #[serde(default)]）
        let w: UsageWindow = serde_json::from_str(r#"{"percent":12.5}"#).unwrap();
        assert_eq!(w.percent, Some(12.5));
        assert_eq!(w.resets_at, None);
    }

    #[test]
    fn row_key_roundtrip_and_provider_parse() {
        // 默认空 → 归一 provider key；多账号键 → 前缀解析 + 账号 id 提取
        let s = ProviderSnapshot::new(ProviderId::Antigravity);
        assert_eq!(s.row_key(), "antigravity");
        assert_eq!(s.row_account_id(), None);

        let mut multi = ProviderSnapshot::new(ProviderId::Antigravity);
        multi.row_key = "antigravity:983960aba4e3fcf0bd4b2221".into();
        assert_eq!(multi.row_key(), "antigravity:983960aba4e3fcf0bd4b2221");
        assert_eq!(multi.row_provider(), ProviderId::Antigravity);
        assert_eq!(multi.row_account_id(), Some("983960aba4e3fcf0bd4b2221"));

        // 手改垃圾键不 panic：前缀解析失败 → 回落字段 provider
        let mut junk = ProviderSnapshot::new(ProviderId::Mimo);
        junk.row_key = "not-a-provider:xx".into();
        assert_eq!(junk.row_provider(), ProviderId::Mimo);

        // serde：缺字段旧数据 → 空串（归一逻辑接管）：用完整快照序列化后剔除该字段模拟
        let mut base = ProviderSnapshot::new(ProviderId::Antigravity);
        base.error = Some("auth".into());
        let mut v = serde_json::to_value(&base).unwrap();
        v.as_object_mut().unwrap().remove("row_key");
        let back: ProviderSnapshot = serde_json::from_value(v).unwrap();
        assert_eq!(back.row_key, "");
        assert_eq!(back.row_key(), "antigravity");
    }

    /// 凭据形态分流：MiMo 系 = Cookie，AGY/Codex = OAuth，其余 = API key
    /// （含被 env 空表归为 OAuth 类但实为 Bearer 的 command-code）。
    #[test]
    fn credential_kind_routes_by_provider() {
        use CredentialKind::*;
        assert_eq!(ProviderId::Mimo.credential_kind(), Cookie);
        assert_eq!(ProviderId::MimoSg.credential_kind(), Cookie);
        assert_eq!(ProviderId::Antigravity.credential_kind(), OAuth);
        assert_eq!(ProviderId::Codex.credential_kind(), OAuth);
        assert_eq!(ProviderId::OpenCodeGo.credential_kind(), ApiKey);
        assert_eq!(ProviderId::CommandCode.credential_kind(), ApiKey);
        assert_eq!(ProviderId::DeepSeek.credential_kind(), ApiKey);
        // 未接入 fetch 的两家按 API key 存储（与 CLI setkey 语义一致）
        assert_eq!(ProviderId::Claude.credential_kind(), ApiKey);
        assert_eq!(ProviderId::Grok.credential_kind(), ApiKey);
        // 全表覆盖：全表都能判型
        for id in ProviderId::ALL {
            let _ = id.credential_kind();
        }
        // OAuth 账号表判定与凭据形态一致
        assert!(ProviderId::Antigravity.uses_oauth_accounts());
        assert!(ProviderId::Codex.uses_oauth_accounts());
        assert!(!ProviderId::Mimo.uses_oauth_accounts());
        assert!(!ProviderId::DeepSeek.uses_oauth_accounts());
    }

    #[test]
    fn rate_limited_status_detected() {
        let w = UsageWindow {
            status: Some("rate-limited".into()),
            percent: Some(100.0),
            ..Default::default()
        };
        assert!(w.rate_limited());
    }

    // ---- Antigravity 额度分组（QuotaGroup / project_groups_top） ----

    fn group(id: &str, label: &str, rolling: Option<f64>, weekly: Option<f64>) -> QuotaGroup {
        QuotaGroup {
            id: id.into(),
            label: label.into(),
            rolling: rolling.map(UsageWindow::new_percent),
            weekly: weekly.map(UsageWindow::new_percent),
            monthly: None,
        }
    }

    /// 组池 serde：缺 `groups` 字段的旧 JSON 解析为空表（新字段纯增量）。
    #[test]
    fn quota_groups_default_when_field_missing() {
        let s = ProviderSnapshot::error(ProviderId::Mimo, "no-key", "未配置 API Key");
        let mut v = serde_json::to_value(&s).unwrap();
        v.as_object_mut().unwrap().remove("groups");
        let back: ProviderSnapshot = serde_json::from_value(v).unwrap();
        assert!(back.groups.is_empty());
        // 带组的快照 roundtrip 保真
        let mut with = ProviderSnapshot::new(ProviderId::Antigravity);
        with.groups = vec![group("gemini", "Gemini 模型", Some(10.0), Some(2.0))];
        let back: ProviderSnapshot =
            serde_json::from_str(&serde_json::to_string(&with).unwrap()).unwrap();
        assert_eq!(back.groups.len(), 1);
        assert_eq!(back.groups[0].id, "gemini");
        assert_eq!(back.groups[0].weekly.as_ref().unwrap().percent, Some(2.0));
    }

    /// 短标签映射：已知池固定文案；未知池取字母数字前 3 大写；取不到落 M。
    #[test]
    fn quota_group_short_tags() {
        assert_eq!(group("gemini", "Gemini 模型", None, None).short_tag(), "G");
        assert_eq!(group("third_party", "第三方模型", None, None).short_tag(), "3P");
        assert_eq!(group("gemini4", "Gemini4 模型", None, None).short_tag(), "G4");
        assert_eq!(group("custom", "custom pool", None, None).short_tag(), "CUS");
        // 中文标签无字母数字 → M；worst/window 访问器覆盖三槽
        assert_eq!(group("x", "自定义池", None, None).short_tag(), "M");
        let g = group("gemini", "Gemini", Some(10.0), Some(90.0));
        assert_eq!(
            g.worst_used(),
            Some((WindowSlot::Weekly, 90.0))
        );
        assert!(g.window(WindowSlot::Monthly).is_none());
    }

    /// 跨组投影：同槽取已用最高；空组表 / 全缺槽 → None（绝不造 0）。
    #[test]
    fn project_groups_top_picks_worst_per_slot() {
        let groups = vec![
            group("gemini", "Gemini", Some(10.0), Some(2.0)),
            group("third_party", "第三方", Some(95.0), None),
            group("gemini4", "G4", None, Some(41.0)),
        ];
        let (r, w, m) = project_groups_top(&groups);
        assert_eq!(r.unwrap().percent, Some(95.0), "5h 槽跨组取最高（第三方）");
        assert_eq!(w.unwrap().percent, Some(41.0), "周槽跨组取最高（Gemini4）");
        assert!(m.is_none(), "没有任何组有月窗 → None");
        // 只剩 Gemini 时顶层回落到它自己的窗口
        let (r, w, _) = project_groups_top(&groups[..1]);
        assert_eq!(r.unwrap().percent, Some(10.0));
        assert_eq!(w.unwrap().percent, Some(2.0));
        // 空表全 None
        let (r, w, m) = project_groups_top(&[]);
        assert!(r.is_none() && w.is_none() && m.is_none());
    }
}
