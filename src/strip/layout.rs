//! 条 / 面板的**内容语义**布局（额度语义，替换 blue 的蓝牙设备语义）：
//! `ProviderSnapshot` → 可绘制的段（条）/文本块（面板），以及 `+n` 尾部折叠
//! 的纯函数（宽度测量在调用方注入，因此折叠边界可以脱离真实 DC 单测）。

use std::collections::HashSet;
use std::sync::OnceLock;

use crate::config::StripStyle;
use crate::model::{ProviderId, ProviderSnapshot, WindowSlot};
use crate::strip::geometry::{DOT, MAX_STRIP_ERROR_CHARS, Metrics};
use crate::strip::paint::ellipsize;
use crate::theme::{self, Rgb, Theme, level_color};

// ---------------------------------------------------------------------------
// 条的两种视觉样式（菜单可切，默认 chips）：
// - **chips**（QuotaDock 血条形态，**底改透明**——不画深色容器盒）：每家一段，
//   左侧字母/真 logo tile（跨行垂直居中），右侧多行"标签 | 血条 | 数值"；
//   余额/错误/占位各自独立成段；段间纯间隙（`CHIP_GAP`），不画 ` · ` 文本
//   分隔——`chips_segments`；
// - **text**（平铺数字）：短名 + 三窗口裸数字 + 金额一行式——`text_segment`
//   （现状逻辑冻结不动，回归测试照旧全过）。
// 两者都把全部信息直接放在任务栏上，不用点开面板才看全。

/// chips 盒内左侧的字母图标块：填充 `theme.panel_row_alt`（#2A2A32），
/// 边框 = 状态色（窗口盒 = 最严重窗口分级；余额盒 = `theme::COIN` 蓝；
/// 错误/占位 = 灰），块内白粗字形（厂商首字符 / `¥` / `!`），
/// 绘制时在容器盒内**垂直居中**。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileBadge {
    pub glyph: String,
    pub border: Rgb,
}

/// chips 段行区里的一行：
/// - **血条行**（窗口段，`5h`/`周`/`月`）：`label` 左、`bar_frac` 血条居中
///   弹性、`text` 数值右对齐；抓取时间只在详情面板显示；
/// - **纯文本行**（余额/错误/占位段）：`bar_frac = None`，整行排
///   `label` + `text`（label 可为空串）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChipRow {
    pub bar_color: Rgb,
    pub label: String,
    pub label_color: Rgb,
    /// 血条填充比例：**万分比**（0..=10000 = 0%..100%，构建期 clamp）——
    /// 整数表示保住 `Eq` 派生（`f64` 无法 `Eq`）；`None` = 该行不填色
    /// （血条行画空轨道 / 纯文本行不画血条）。
    pub bar_frac: Option<u32>,
    pub text: String,
    pub text_color: Rgb,
}

/// chips 段（QuotaDock 血条形态，**底改透明**——不再画深色容器盒，标签/
/// 血条/tile 直接贴任务栏，段间只留 `CHIP_GAP` 间隙）：
/// 字母（或真 logo）tile + 2~3 行行区（窗口段）或单行（余额/错误/占位段）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChipBadge {
    pub tile: TileBadge,
    pub rows: Vec<ChipRow>,
    /// 贴真供应商 logo 还是画字母：窗口段/余额段 = true（有资产时）；
    /// Error and placeholder states also use provider artwork.
    pub use_logo: bool,
    /// logo 右侧的**极小徽标**（`ye26` 账号标签 / `3P` 池标签）。
    /// 分组模块把身份信息从标签列挪到这里：标签列只剩 `5h` / `周`，
    /// 模块宽度砍掉一半以上（4 个模块才塞得进窄任务栏）。
    /// `None` = 不画（单账号单池等无需辨识的场景）。
    pub badge: Option<String>,
}

impl ChipBadge {
    /// 单行纯文本盒（余额/错误/占位）：行区按内容收窄并整体居中排。
    pub fn single_row(&self) -> bool {
        self.rows.len() == 1 && self.rows[0].bar_frac.is_none()
    }

    /// 多行纯文本盒（余额 + 派生指标，如网关的 余额/今日/1M tok）：
    /// 每行 = `label + text`，**不画血条轨道**（这些行没有百分比语义）。
    /// 行区整体垂直居中；标签列按最宽标签对齐，数值列左对齐跟随。
    pub fn text_rows(&self) -> bool {
        !self.single_row() && self.rows.iter().all(|r| r.bar_frac.is_none())
    }
}

/// 条上一个段的绘制描述。两种形态二选一：
/// - `chip = Some(..)`：chips 盒式段（内容全在 `chip.rows`，`spans` 留空）；
/// - `chip = None`：text 一行式段（色点 + `spans` 片段）。
///
/// 文案/颜色构建期定死；绘制期只测宽 + 画。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SegmentText {
    pub provider: ProviderId,
    /// 上游品牌（magpie 行）：绘制端据此选 logo；`None` = 用 `provider` 自己的。
    pub brand: Option<String>,
    /// 状态色点（text 样式绘制用；chips 样式画容器盒但保留该值，
    /// `+n` 胶囊的严重度着色仍按它判断）。
    pub dot: Rgb,
    pub spans: Vec<(String, Rgb)>,
    pub chip: Option<ChipBadge>,
    /// 拖拽目标键：`None` = 供应商级（拖动 = 移动整个供应商，与旧版一致）；
    /// `Some(模块键)` = Antigravity「账号×池」模块（`"{row_key}#{group_id}"`，
    /// 拖动 = 单独移动这一个额度模块）。
    pub drag_key: Option<String>,
    /// 该段**前面**的间隙比常规 `CHIP_GAP` 更窄（同一供应商的续接池）——
    /// 靠间距差把"同一家的几个池"与"不同供应商"在视觉上分开。
    pub tight_gap: bool,
}

/// 拖拽命中目标（compute_layout 从段生成的可抓取区）：`key` 存配置
/// （供应商键 = `"antigravity"`；模块键 = `"antigravity:{账号}#{池}"`），
/// `row_key` + `group_id` 同时给出时 = 模块级目标（预览/落点按模块处理）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DragTarget {
    pub key: String,
    pub provider: ProviderId,
    pub row_key: Option<String>,
    pub group_id: Option<String>,
}

/// 条内容高 → 盒内画几行（纯函数，单测覆盖）：
/// `可用高 ≥ 3×行高 + 上下内边距` 画 3 行，否则保底 2 行
/// （5h/周优先，月窗进面板）。极小高度 / 行高非法也返回 2（下限）。
pub fn rows_for_height(avail: i32, row_h: i32, pad: i32) -> usize {
    if row_h <= 0 {
        return 2;
    }
    if avail >= 3 * row_h + 2 * pad { 3 } else { 2 }
}

/// 已用百分比 → 血条填充比例（**万分比** 0..=10000，clamp；纯函数，单测覆盖）。
/// `7% → 700`、`65% → 6500`；越界钳到 0/10000，NaN 落 0。
pub fn bar_frac(used: f64) -> u32 {
    (used * 100.0).round().clamp(0.0, 10_000.0) as u32
}

/// 条上的短标签：**上游品牌优先**（magpie 行显示 `Codex` / `Qoder` / `MiniMax`
/// 而不是千篇一律的 `MAG`），否则用 provider 自己的短名。
pub(crate) fn row_short(r: &ProviderSnapshot) -> String {
    match r.brand.as_deref() {
        Some(brand) => crate::providers::magpie::brand_short(brand, None),
        None => r.provider.short_name().to_string(),
    }
}

/// 账号短标签（**多账号 provider** 的行加在标签列/文案前，状态栏上可辨识
/// 是哪个号）：邮箱取 `@` 前段、自定义名原样，截 **4 字符**（chips 单行
/// 紧凑格式宽度有限，4 字足够区分不同账号）；都缺 → 账号 id 前 4 位。
/// 单账号 provider / 无账号身份 → None（显示与旧版逐字一致）。
pub(crate) fn account_tag(r: &ProviderSnapshot, multi: bool) -> Option<String> {
    if !multi {
        return None;
    }
    let base = r
        .account_label
        .as_deref()
        .map(|l| l.split('@').next().unwrap_or(l).trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(4).collect::<String>())
        .or_else(|| {
            r.row_account_id()
                .map(|id| id.chars().take(4).collect::<String>())
        });
    base.filter(|s| !s.is_empty())
}

/// 标签列拼装：`[账号]·[组]·{槽位}:`——空前缀退化为 `{槽位}:`（单账号
/// 单组时与旧版格式逐字一致）。
fn slot_label(prefix: &[Option<String>], slot: WindowSlot) -> String {
    let mut s = String::new();
    for p in prefix.iter().flatten() {
        if !s.is_empty() {
            s.push('·');
        }
        s.push_str(p);
    }
    if !s.is_empty() {
        s.push('·');
    }
    s.push_str(slot_tag(slot));
    s.push(':');
    s
}

/// 紧凑标签（分组模块用）：**只写槽位**，且**全 ASCII**（`5h` / `wk`）。
///
/// 账号与池的身份改由 tile 旁的**小徽标**承载（`ChipBadge::badge`），
/// 这样标签列只剩 2~3 个字符——标签列原本是模块宽度的大头
/// （`ye26·G·5h:` 约 99px，`5h` 约 20px）。窄任务栏上 4 个模块要全放下
/// 必须走这条，显示精度不受影响（数字与血条都不变）。
///
/// 用 `wk` 而非 `周`：任务栏是色键透明背景，非抗锯齿字体下中文窄字
/// （尤其「周」这种密集笔画）容易糊成方块；ASCII 在任何字体回退下都稳，
/// 宽度也更可预测（中日韩字宽是 ASCII 的两倍）。
fn compact_slot_label(slot: WindowSlot) -> String {
    match slot {
        WindowSlot::Rolling => "5h",
        WindowSlot::Weekly => "wk",
        WindowSlot::Monthly => "mo",
    }
    .to_string()
}

/// 分组模块的血条行（紧凑形态）：标签只写槽位，其余规则与
/// [`chip_window_rows`] 一致（缺窗口整行跳过、低额度数值告警色）。
fn compact_window_rows<'a>(
    windows: impl Iterator<Item = (WindowSlot, &'a crate::model::UsageWindow)>,
    max_rows: usize,
    t: &Theme,
    low_threshold: u8,
) -> Vec<ChipRow> {
    let mut rows = Vec::with_capacity(3);
    for (slot, w) in windows {
        if rows.len() >= max_rows {
            break;
        }
        let Some(p) = w.pct() else {
            continue;
        };
        let level = theme::strip_level_color(Some(p), low_threshold);
        let exhausted = p >= 100.0 - low_threshold as f64;
        rows.push(ChipRow {
            bar_color: level,
            label: compact_slot_label(slot),
            label_color: t.fg,
            bar_frac: Some(bar_frac(p)),
            text: format!("{p:.0}%"),
            text_color: if exhausted { level } else { t.fg },
        });
    }
    rows
}

/// 窗口血条行构建（顶层窗口与分组池共用）：缺窗口整行跳过、行数上限照旧。
///
/// 低额度（已用 ≥ `100 - low_threshold`）的**数值文字**直接用告警色，
/// 而不只是血条填充色——任务栏上"哪一格快用完"要一眼看到，光靠 5px
/// 血条的同色填充在小尺寸下分辨不出来。
///
/// `prefix_first_row_only`：分组模块的多行共享同一前缀（`ye26·G`），只有
/// 首行写全 `ye26·G·5h:`、后续行退化成 `周:`。窄任务栏上这一列能省掉近一半
/// 宽度——2 账号 × 3 池不这样压缩根本没地方放。
fn chip_window_rows<'a>(
    windows: impl Iterator<Item = (WindowSlot, &'a crate::model::UsageWindow)>,
    prefix: &[Option<String>],
    max_rows: usize,
    t: &Theme,
    low_threshold: u8,
    prefix_first_row_only: bool,
) -> Vec<ChipRow> {
    let mut rows = Vec::with_capacity(3);
    for (slot, w) in windows {
        if rows.len() >= max_rows {
            break;
        }
        let Some(p) = w.pct() else {
            continue; // 该窗口没数据 → 整行跳过（不造 0、不画空轨道）
        };
        let level = theme::strip_level_color(Some(p), low_threshold);
        let exhausted = p >= 100.0 - low_threshold as f64;
        let prefix = if prefix_first_row_only && !rows.is_empty() {
            &[][..]
        } else {
            prefix
        };
        rows.push(ChipRow {
            bar_color: level,
            label: slot_label(prefix, slot),
            label_color: t.fg,
            // 血条填充 = 已用%/100（构建期 clamp）；填充与数值同色。
            bar_frac: Some(bar_frac(p)),
            text: format!("{p:.0}%"),
            // 快用完的那一行数值用告警色（其余保持常规前景色，避免整条花掉）。
            text_color: if exhausted { level } else { t.fg },
        });
    }
    rows
}

/// 按 `store.rows()` 的顺序（= `ProviderId::ALL` 顺序）构建条内容段。
/// - `style` 分支（chips 下"窗口 + 余额"拆成**两个独立盒段**，绘制层用
///   `CHIP_GAP` 纯间隙连接——对齐目标图"余额独立成盒"）；
/// - `avail_height` = 条内容高（chips 据此 + `Metrics` 算盒内行数，见
///   `rows_for_height`；text 样式不使用）；
/// - **多账号**（同 provider 多行）：各段**仍贴厂商 logo**（实机反馈：不要
///   邮箱首字母 tile），但标签列/文案前加账号短标签（哪个号一眼可辨，
///   见 [`account_tag`]）；账号辨识详情仍在面板 / 悬浮提示（那里有邮箱）；
/// - **额度分组**（Antigravity）：`groups` 非空的行**每额度（账号×池）一个
///   模块**——每池一段、段内 5h/周 两根血条行（Gemini4 只有周），标签
///   `ye26·G·5h:`；段带模块级 drag_key，可单独拖动（换序 / 钉到别的屏）。
///
/// [`build_segments_ordered`] 的**默认序**入口（测试与文档基线：无模块序时
/// 的行为；生产路径 compute_layout 走带序版）。
#[cfg_attr(not(test), allow(dead_code))]
pub fn build_segments(
    rows: &[ProviderSnapshot],
    t: &Theme,
    low_threshold: u8,
    style: StripStyle,
    avail_height: i32,
    m: &Metrics,
) -> Vec<SegmentText> {
    build_segments_ordered(rows, t, low_threshold, style, avail_height, m, &[])
}

/// [`build_segments`] 的带序版：`group_order` = 模块显示顺序（拖拽交换产生，
/// 存 `Settings::group_order`）。把每段**连续的模块段**（`drag_key.is_some()`）
/// 按其在 `group_order` 中的下标稳定重排——不在表里的保持原相对顺序排在
/// 已排序模块之后；供应商级段（余额/错误/占位）不参与。
pub fn build_segments_ordered(
    rows: &[ProviderSnapshot],
    t: &Theme,
    low_threshold: u8,
    style: StripStyle,
    avail_height: i32,
    m: &Metrics,
    group_order: &[String],
) -> Vec<SegmentText> {
    let max_rows = rows_for_height(
        avail_height,
        m.st(crate::strip::geometry::CHIP_ROW_H),
        m.st(crate::strip::geometry::CHIP_PAD_Y),
    );
    // 多账号判定：同 provider ≥2 行 → 该 provider 的行加账号短标签。
    let mut counts: std::collections::HashMap<ProviderId, usize> = std::collections::HashMap::new();
    for r in rows {
        *counts.entry(r.provider).or_default() += 1;
    }
    // **上游品牌模块**（magpie 行，带 `brand`）：同一上游供应商的多个账号合并成
    // **一个模块** —— 一个 logo / 字母 tile + 模块内每账号一行；模块带
    // `drag_key`（`magpie#{品牌}`），可像 Antigravity 的池那样单独拖拽换序 /
    // 钉到别的显示器。非品牌行走原有逐行逻辑。
    enum Item {
        Seg(SegmentText),
        Brand(String),
    }
    let mut items: Vec<Item> = Vec::new();
    let mut brand_rows: std::collections::HashMap<String, Vec<&ProviderSnapshot>> =
        std::collections::HashMap::new();
    for r in rows {
        match r.brand.as_deref() {
            Some(brand) => {
                let group = if crate::providers::magpie::is_codex_brand(brand) {
                    "codex".to_string()
                } else {
                    brand.to_string()
                };
                let list = brand_rows.entry(group.clone()).or_insert_with(|| {
                    items.push(Item::Brand(group));
                    Vec::new()
                });
                list.push(r);
            }
            None => {
                let acct = account_tag(r, counts.get(&r.provider).is_some_and(|n| *n >= 2));
                let row_segs = match style {
                    StripStyle::Chips => chips_segments(r, t, low_threshold, max_rows, acct),
                    StripStyle::Text => text_segments(r, t, low_threshold, acct),
                };
                items.extend(row_segs.into_iter().map(Item::Seg));
            }
        }
    }
    let mut segs: Vec<SegmentText> = items
        .into_iter()
        .flat_map(|item| match item {
            Item::Seg(seg) => vec![seg],
            Item::Brand(brand) => {
                let list = brand_rows.get(&brand).map(Vec::as_slice).unwrap_or(&[]);
                brand_module_segments(list, t, low_threshold, max_rows, style)
            }
        })
        .collect();
    reorder_group_runs(&mut segs, group_order);
    suppress_duplicate_logos(&mut segs);
    segs
}

/// 去重**每个账号**内重复的供应商 logo（分组模块：Antigravity 的账号×池）。
///
/// 同一账号的多个池贴同一个 logo 既费宽（tile 36px + 间距 9px）× N，又让人
/// 误以为是 N 家不同供应商 —— 同账号续接池由徽标（`3P` / `G4`）区分。
/// 但**跨账号不去重**：每个账号是一个独立模块（可单独拖拽/换屏），各自贴
/// 自己的 logo 才认得出是哪个号；账号行之间本来就靠留白分隔，不会混淆。
///
/// 只作用于模块段（`drag_key.is_some()`）：其它供应商的错误/余额/占位段
/// 保持原样（它们本来就各贴各家的 logo）。
fn suppress_duplicate_logos(segs: &mut [SegmentText]) {
    let mut seen: HashSet<(ProviderId, String)> = HashSet::new();
    for seg in segs.iter_mut() {
        let Some(chip) = seg.chip.as_mut() else {
            continue;
        };
        let (Some(key), true) = (seg.drag_key.as_deref(), chip.use_logo) else {
            continue;
        };
        // 模块键 = `"{row_key}#{group_id}"`；取 `#` 前段 = 账号级身份。
        // magpie 品牌模块（`magpie#{品牌}`）按**整键**去重：每个上游品牌各贴
        // 自己的 logo，不能因为同属一个网关就被抹掉。
        let account = if seg.provider == ProviderId::Magpie {
            key.to_string()
        } else {
            key.split('#').next().unwrap_or(key).to_string()
        };
        if !seen.insert((seg.provider, account)) {
            chip.use_logo = false;
            chip.tile.glyph.clear();
        }
    }
}

/// 模块段重排（纯函数）：扫描 `segs` 中每段**连续**的 `drag_key.is_some()`
/// 区间（同 provider 的模块段连在一起时可跨账号交错重排），按 `group_order`
/// 下标稳定排序。例：4 模块 `[A·G, A·3P, B·G, B·3P]` + 序
/// `[B·G, A·G, A·3P, B·3P]` → 输出即该序；未列出的模块排在已列出者之后
/// （保持原有相对顺序）。
fn reorder_group_runs(segs: &mut [SegmentText], group_order: &[String]) {
    let rank = |seg: &SegmentText| {
        seg.drag_key
            .as_ref()
            .and_then(|k| group_order.iter().position(|o| o == k))
            .unwrap_or(usize::MAX)
    };
    let mut start = None;
    for i in 0..=segs.len() {
        let in_run = i < segs.len() && segs[i].drag_key.is_some();
        match (start, in_run) {
            (None, true) => start = Some(i),
            (Some(s), false) => {
                segs[s..i].sort_by_key(rank);
                start = None;
            }
            _ => {}
        }
    }
}

/// text 样式：平铺数字段。有分组数据（Antigravity）时**逐池一段**
/// （`AGY·y267·G 0% 2%` / `AGY·y267·3P 0% -`），余额跟首段；无分组时
/// 单段（现状逻辑）。
/// - **有窗口数据**：名(fg) + 固定三窗口 ` {值}%`（`{:.0}`，每窗口独立分级），
///   缺失窗口 ` -` 暗色（绝不显示 0）；有 balance 追加 ` {金额}`(fg)；
/// - **金额-only**：名 + ` {金额}`（不画 `-/-/-`）；
/// - **占位**：名(fg) + ` --`(fg_dim)；
/// - **error**：`!名` + ` {截断原因}`（都 fg_dim，原因截 16 字符——完整
///   message 面板里仍有）；色点灰。
fn text_segments(
    r: &ProviderSnapshot,
    t: &Theme,
    low_threshold: u8,
    acct: Option<String>,
) -> Vec<SegmentText> {
    let short = row_short(r);
    let name = match &acct {
        Some(tag) => format!("{short}·{tag}"),
        None => short.clone(),
    };

    // error 优先：把截断的失败原因直接带上条（面板里才是全文）。
    if r.error.is_some() {
        return vec![SegmentText {
            provider: r.provider,
            brand: r.brand.clone(),
            dot: t.dot_off,
            spans: vec![
                (format!("!{name}"), t.fg_dim),
                (format!(" {}", error_msg(r)), t.fg_dim),
            ],
            chip: None,
            drag_key: None,
            tight_gap: false,
        }];
    }

    let balance_span = |spans: &mut Vec<(String, Rgb)>| {
        if let Some(bal) = r.balance {
            spans.push((format!(" {}", bal.format()), t.fg));
        }
    };

    // 分组池：每池一段（多池时名后带池短标签），余额跟首段。
    if !r.groups.is_empty() {
        let multi_group = r.groups.len() > 1;
        let mut out = Vec::with_capacity(r.groups.len());
        for (i, g) in r.groups.iter().enumerate() {
            let label = if multi_group {
                format!("{name}·{}", g.short_tag())
            } else {
                name.clone()
            };
            let has_windows = WindowSlot::ALL.iter().any(|s| g.window(*s).is_some());
            let mut spans: Vec<(String, Rgb)> = Vec::with_capacity(5);
            spans.push((label, t.fg));
            if has_windows {
                for slot in WindowSlot::ALL {
                    match g.window(slot).and_then(|w| w.pct()) {
                        Some(p) => {
                            let color = level_color(t, Some(p), low_threshold);
                            spans.push((format!(" {p:.0}%"), color));
                        }
                        None => spans.push((" -".to_string(), t.fg_dim)),
                    }
                }
                // 余额跟首段（有窗口的段末追加）。
                if i == 0 {
                    balance_span(&mut spans);
                }
            } else if let Some(bal) = r.balance {
                // 金额-only 池：名 + 金额（余额已内联，不再追加）
                spans.push((format!(" {}", bal.format()), t.fg));
            } else {
                spans.push((" --".to_string(), t.fg_dim));
            }
            out.push(SegmentText {
                provider: r.provider,
                brand: r.brand.clone(),
                dot: level_color(t, g.worst_used().map(|(_, p)| p), low_threshold),
                spans,
                chip: None,
                // text 样式的分组段同样是模块级拖拽目标（与 chips 一致）。
                drag_key: Some(crate::config::group_module_key(&r.row_key, &g.id)),
                tight_gap: i > 0,
            });
        }
        return out;
    }

    let mut spans: Vec<(String, Rgb)> = Vec::with_capacity(5);
    spans.push((name, t.fg));
    let has_windows = WindowSlot::ALL.iter().any(|s| r.window(*s).is_some());
    if has_windows {
        // 固定三窗口平铺：5h / 周 / 月（顺序 = WindowSlot::ALL）。
        for slot in WindowSlot::ALL {
            match r.window(slot).and_then(|w| w.pct()) {
                Some(p) => {
                    // 每个窗口单独分级——颜色也是信息。
                    let color = level_color(t, Some(p), low_threshold);
                    spans.push((format!(" {p:.0}%"), color));
                }
                // 窗口缺失 / 有窗口无百分比：` -` 暗色，绝不画成 0。
                None => spans.push((" -".to_string(), t.fg_dim)),
            }
        }
        balance_span(&mut spans);
    } else if let Some(bal) = r.balance {
        // 金额-only provider：直接 短名 + 金额（不上 -/-/-），派生指标跟在后面
        //（`WB 47038 cr · 今日 28.03 cr`）。
        spans.push((format!(" {}", bal.format()), t.fg));
        for m in r.metrics.iter().filter(|m| !m.panel_only) {
            spans.push((
                format!(" · {} {}", m.label, m.value),
                if m.tone.as_deref() == Some("warn") {
                    t.dot_low
                } else {
                    t.fg_dim
                },
            ));
        }
    } else if r.metrics.iter().any(|m| !m.panel_only) {
        // 金额没取到但有派生指标：指标自己成段（不画占位 `--`）。
        for (i, m) in r.metrics.iter().filter(|m| !m.panel_only).enumerate() {
            spans.push((
                format!(" {}{} {}", if i == 0 { "" } else { "· " }, m.label, m.value),
                if m.tone.as_deref() == Some("warn") {
                    t.dot_low
                } else {
                    t.fg_dim
                },
            ));
        }
    } else {
        // 占位（无数据无错误）：与旧版 ` --` 等价。
        spans.push((" --".to_string(), t.fg_dim));
    }

    vec![SegmentText {
        provider: r.provider,
        brand: r.brand.clone(),
        dot: level_color(t, r.worst_used().map(|(_, p)| p), low_threshold),
        spans,
        chip: None,
        drag_key: None,
        tight_gap: false,
    }]
}

/// chips 样式（QuotaDock 血条形态，底改透明）：
/// - **窗口段**：字母/真 logo tile（跨行垂直居中）+ 行区 `5h`/`周`/`月`
///   （缺窗口整行跳过；行数受 `max_rows` 上限）——每行 标签 | 血条 | 数值；
/// - **分组段**（Antigravity）：`groups` 非空时**每额度（账号×池）= 一个
///   模块**：每池一段、段内两根窗口血条行（5h/周），标签列带
///   `[账号]·[池]` 短标签（`ye26·G·5h:`；单账号/单池退化省略）；段带
///   **模块级 drag_key**——拖动只移动这一个额度模块；
/// - **余额段**：¥ tile（COIN 蓝边）+ 单行 `余额 {金额}`，**独立成段**；
/// - **金额-only**：只有余额段（不画空窗口段）；
/// - **error 段**：`!` 灰 tile + 单行截断原因（多账号时文案前带账号标签）；
///   **占位段**：字母 tile + `--`。
///
/// （多账号各段**同样贴厂商 logo**——`use_logo` 恒 true；账号辨识 = 标签列
/// 短标签 + 面板/tooltip 的邮箱。）
fn chips_segments(
    r: &ProviderSnapshot,
    t: &Theme,
    low_threshold: u8,
    max_rows: usize,
    acct: Option<String>,
) -> Vec<SegmentText> {
    let short = row_short(r);
    // 字母块字形 = 短名首字符（智谱 → '智' 原样）。
    let initial: String = short.chars().take(1).collect();

    // Error text carries the state; artwork keeps the provider recognizable.
    if r.error.is_some() {
        let text = match &acct {
            Some(tag) => ellipsize(&format!("{tag}·{}", error_msg(r)), MAX_STRIP_ERROR_CHARS),
            None => error_msg(r),
        };
        return vec![SegmentText {
            provider: r.provider,
            brand: r.brand.clone(),
            dot: t.dot_off,
            spans: Vec::new(),
            chip: Some(ChipBadge {
                tile: TileBadge {
                    glyph: "!".into(),
                    border: t.dot_off,
                },
                rows: vec![ChipRow {
                    bar_color: t.dot_off,
                    label: String::new(),
                    label_color: t.fg_dim,
                    bar_frac: None,
                    text,
                    text_color: t.fg_dim,
                }],
                use_logo: true,
                badge: None,
            }),
            drag_key: None,
            tight_gap: false,
        }];
    }

    let mut out: Vec<SegmentText> = Vec::with_capacity(2);
    // 窗口行：**窗口缺失（None 或无百分比）→ 整行跳过**——没数据就不画那根
    // 条（Antigravity 只有 5h/周 → 只 2 根；面板的 `--` 行为不受影响）。
    // 行数上限照旧：`max_rows` 只对"存在的行"计数（5h/周优先，月进面板）。
    if !r.groups.is_empty() {
        // 分组池：**每额度（账号×池）= 一个模块**，每池一段、段内血条行
        // （5h/周，Gemini4 只有周）。段带**模块级** drag_key：拖动只移动
        // 这一个额度模块（换序 / 钉到别的显示器）。
        //
        // 紧凑布局（窄任务栏的硬约束）：标签列只写 `5h` / `周`，账号与池的
        // 身份用 tile 旁的小徽标承载——`ye26·G·5h:` 这种标签一列就要 ~99px，
        // 4 个模块根本塞不进 716px 的条。
        // **本行（一个账号）只有首池贴 logo**：同账号的续接池不重复画同一家
        // 图标（一个 tile 36px + 间距 9px × N 太费宽）。**跨账号各自保留**——
        // 每个账号是独立模块，能单独拖拽/换屏，贴自己的 logo 才认得出是哪个号
        // （`suppress_duplicate_logos` 也只按账号去重）。
        let multi_group = r.groups.len() > 1;
        let multi_acct = acct.is_some();
        let mut emitted = 0usize;
        for g in &r.groups {
            let windows = WindowSlot::ALL
                .iter()
                .filter_map(|slot| g.window(*slot).map(|w| (*slot, w)));
            let rows = compact_window_rows(windows, max_rows, t, low_threshold);
            if rows.is_empty() {
                continue;
            }
            let worst = level_color(t, g.worst_used().map(|(_, p)| p), low_threshold);
            // 本账号的首池贴 logo（同账号续接池不贴，靠徽标区分）。
            let show_logo = emitted == 0;
            // 徽标：账号/池的身份标识。
            // - 多池：账号标签挂在**本账号首池**（续接池只留池标签，省宽度）；
            // - **单池 + 多账号**：挂账号标签（相邻账号的模块只靠它区分）；
            // - 单账号单池：不加（省宽度，旧行为）。
            let badge = match (multi_acct, multi_group) {
                (true, true) => {
                    if show_logo {
                        acct.clone().map(|a| format!("{a}{}", g.short_tag()))
                    } else {
                        Some(g.short_tag())
                    }
                }
                (true, false) => acct.clone(),
                (false, true) => Some(g.short_tag()),
                (false, false) => None,
            };
            out.push(SegmentText {
                provider: r.provider,
                brand: r.brand.clone(),
                dot: worst,
                spans: Vec::new(),
                chip: Some(ChipBadge {
                    tile: TileBadge {
                        glyph: if show_logo {
                            initial.clone()
                        } else {
                            String::new()
                        },
                        border: worst,
                    },
                    rows,
                    use_logo: show_logo,
                    badge,
                }),
                drag_key: Some(crate::config::group_module_key(&r.row_key, &g.id)),
                tight_gap: emitted > 0,
            });
            emitted += 1;
        }
    } else {
        let rows = chip_window_rows(
            WindowSlot::ALL
                .iter()
                .filter_map(|slot| r.window(*slot).map(|w| (*slot, w))),
            std::slice::from_ref(&acct),
            max_rows,
            t,
            low_threshold,
            false,
        );
        if !rows.is_empty() {
            let worst = level_color(t, r.worst_used().map(|(_, p)| p), low_threshold);
            out.push(SegmentText {
                provider: r.provider,
                brand: r.brand.clone(),
                dot: worst,
                spans: Vec::new(),
                // 底改透明后状态色只落在 tile 边框（黑底白字 + level 描边）。
                chip: Some(ChipBadge {
                    tile: TileBadge {
                        // glyph 只是**无 logo 资产时的回退**（paint 优先贴真 logo；
                        // 多账号各段同样贴厂商 logo，账号辨识在标签列/面板/tooltip）；
                        // clone：`out.is_empty()` 兜底分支还要用原值（rustc 的
                        // 移动检查不认这种值相关可达性）。
                        glyph: initial.clone(),
                        border: worst,
                    },
                    rows,
                    // 窗口段恒贴 logo（多账号亦然，见 build_segments 文档）。
                    use_logo: true,
                    badge: None,
                }),
                drag_key: None,
                tight_gap: false,
            });
        }
    }
    if let Some(bal) = r.balance {
        // 余额独立段：`[¥ tile] 余额 ¥109.63`（label dim + 金额 fg）。
        let label = match &acct {
            Some(tag) => format!("{tag}·余额"),
            None => "余额".to_string(),
        };
        // 余额行 + 派生指标行（今日消耗 / 1M tok）共用一个纯文本盒：
        // 拆成多段会各占一个 tile，宽度吃不消；它们本来就是同一口径的金额。
        // 行数同样受 `max_rows` 约束（任务栏矮时保底两行：余额 + 今日消耗）。
        let mut rows = vec![ChipRow {
            bar_color: t.dot_off,
            label,
            label_color: t.fg_dim,
            bar_frac: None,
            text: bal.format(),
            text_color: t.fg,
        }];
        for m in r
            .metrics
            .iter()
            .filter(|m| !m.panel_only)
            .take(max_rows.saturating_sub(1))
        {
            rows.push(ChipRow {
                bar_color: t.dot_off,
                label: match &acct {
                    Some(tag) => format!("{tag}·{}", m.label),
                    None => m.label.clone(),
                },
                label_color: t.fg_dim,
                bar_frac: None,
                text: m.value.clone(),
                text_color: if m.tone.as_deref() == Some("warn") {
                    t.dot_low
                } else {
                    t.fg
                },
            });
        }
        out.push(SegmentText {
            provider: r.provider,
            brand: r.brand.clone(),
            dot: theme::COIN,
            spans: Vec::new(),
            chip: Some(ChipBadge {
                tile: TileBadge {
                    // glyph = ¥ 币标，仅作**无 logo 资产时的回退**
                    //（paint 有资产时贴厂商 logo，多账号亦然）。
                    glyph: "¥".into(),
                    border: theme::COIN,
                },
                rows,
                // 余额段 provider = 该厂商 → 恒贴它的 logo（多账号也贴）。
                use_logo: true,
                badge: None,
            }),
            drag_key: None,
            // 余额是该供应商自己的后续段 → 用窄间隙贴紧前面的额度模块。
            tight_gap: true,
        });
    } else if r.metrics.iter().any(|m| !m.panel_only) {
        // 金额-only 但没有任何余额可读（网关一时没返回积分）→ 指标自己成段，
        // 总比整行消失强（今日消耗仍是有用的观测值）。
        // **只有能上条的指标**（非 `panel_only`）才成段：全是面板专属明细时
        // 会生成一个没有内容的空 tile（logo + 0 行），看着像"多了一家供应商"。
        let rows: Vec<ChipRow> = r
            .metrics
            .iter()
            .filter(|m| !m.panel_only)
            .take(max_rows)
            .map(|m| ChipRow {
                bar_color: t.dot_off,
                label: m.label.clone(),
                label_color: t.fg_dim,
                bar_frac: None,
                text: m.value.clone(),
                text_color: if m.tone.as_deref() == Some("warn") {
                    t.dot_low
                } else {
                    t.fg
                },
            })
            .collect();
        out.push(SegmentText {
            provider: r.provider,
            brand: r.brand.clone(),
            dot: theme::COIN,
            spans: Vec::new(),
            chip: Some(ChipBadge {
                tile: TileBadge {
                    glyph: "¥".into(),
                    border: theme::COIN,
                },
                rows,
                use_logo: true,
                badge: None,
            }),
            drag_key: None,
            tight_gap: true,
        });
    }
    if out.is_empty() {
        // 无任何可用窗口行且无余额（全无窗口，或窗口对象在但都无百分比）
        // → 占位段：字母 tile + `--` 单行（保持原占位行为，不贴 logo）。
        out.push(placeholder_segment(r, t, initial, acct));
    }
    out
}

/// **magpie 账号模块**：Codex/GPT 每个账号独立成格，格内按行显示 5 小时和周
/// 额度进度条；纯积分品牌继续按品牌合并账号行。
fn brand_module_segments(
    rows: &[&ProviderSnapshot],
    t: &Theme,
    low_threshold: u8,
    max_rows: usize,
    style: StripStyle,
) -> Vec<SegmentText> {
    let Some(brand) = rows.first().and_then(|r| r.brand.clone()) else {
        return Vec::new();
    };
    let multi = rows.len() >= 2;
    let independent_accounts = crate::providers::magpie::is_codex_brand(&brand) && multi;
    let brand_key = crate::config::group_module_key("magpie", &brand);
    let short = crate::providers::magpie::brand_short(&brand, None);
    let initial: String = short.chars().take(1).collect();

    if style == StripStyle::Text {
        // text 样式也为每个账号保留独立的拖拽/显示屏目标。
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let tag = account_tag(r, multi);
            for mut seg in text_segments(r, t, low_threshold, tag) {
                seg.brand = r.brand.clone();
                seg.drag_key = Some(if independent_accounts {
                    crate::config::group_module_key("magpie", &r.row_key)
                } else {
                    brand_key.clone()
                });
                out.push(seg);
            }
        }
        return out;
    }

    if !independent_accounts {
        let mut out_rows = Vec::with_capacity(max_rows);
        let mut dropped = 0usize;
        let mut worst: Option<f64> = None;
        for r in rows {
            let tag = account_tag(r, multi);
            let account_rows = if r.error.is_some() {
                vec![ChipRow {
                    bar_color: t.dot_off,
                    label: tag
                        .as_ref()
                        .map(|v| format!("{v}·!"))
                        .unwrap_or_else(|| "!".into()),
                    label_color: t.fg_dim,
                    bar_frac: None,
                    text: error_msg(r),
                    text_color: t.fg_dim,
                }]
            } else if let Some(balance) = r.balance {
                vec![ChipRow {
                    bar_color: t.dot_off,
                    label: tag
                        .as_ref()
                        .map(|v| format!("{v}·余额"))
                        .unwrap_or_else(|| "余额".into()),
                    label_color: t.fg_dim,
                    bar_frac: None,
                    text: balance.format(),
                    text_color: t.fg,
                }]
            } else {
                chip_window_rows(
                    WindowSlot::ALL
                        .iter()
                        .filter_map(|slot| r.window(*slot).map(|w| (*slot, w))),
                    std::slice::from_ref(&tag),
                    usize::MAX,
                    t,
                    low_threshold,
                    false,
                )
            };
            if let Some((_, pct)) = r.worst_used() {
                worst = Some(worst.map_or(pct, |value| value.max(pct)));
            }
            if out_rows.len() >= max_rows {
                dropped += 1;
                continue;
            }
            for row in account_rows {
                if out_rows.len() >= max_rows {
                    break;
                }
                out_rows.push(row);
            }
        }
        if dropped > 0
            && let Some(last) = out_rows.last_mut()
        {
            *last = ChipRow {
                bar_color: t.dot_off,
                label: String::new(),
                label_color: t.fg_dim,
                bar_frac: None,
                text: format!("+{dropped} 账号"),
                text_color: t.fg_dim,
            };
        }
        if out_rows.is_empty() {
            out_rows.push(ChipRow {
                bar_color: t.dot_off,
                label: String::new(),
                label_color: t.fg_dim,
                bar_frac: None,
                text: format!("{short} --"),
                text_color: t.fg_dim,
            });
        }
        let color = level_color(t, worst, low_threshold);
        return vec![SegmentText {
            provider: ProviderId::Magpie,
            brand: Some(brand),
            dot: color,
            spans: Vec::new(),
            chip: Some(ChipBadge {
                tile: TileBadge {
                    glyph: initial,
                    border: color,
                },
                rows: out_rows,
                use_logo: true,
                badge: None,
            }),
            drag_key: Some(brand_key),
            tight_gap: false,
        }];
    }

    let mut out = Vec::with_capacity(rows.len());
    for (index, r) in rows.iter().enumerate() {
        let tag = account_tag(r, multi);
        let account_rows = if r.error.is_some() {
            vec![ChipRow {
                bar_color: t.dot_off,
                label: "!".into(),
                label_color: t.fg_dim,
                bar_frac: None,
                text: error_msg(r),
                text_color: t.fg_dim,
            }]
        } else if let Some(bal) = r.balance {
            vec![ChipRow {
                bar_color: t.dot_off,
                label: "余额".into(),
                label_color: t.fg_dim,
                bar_frac: None,
                text: bal.format(),
                text_color: t.fg,
            }]
        } else {
            compact_window_rows(
                [WindowSlot::Rolling, WindowSlot::Weekly]
                    .into_iter()
                    .filter_map(|slot| r.window(slot).map(|window| (slot, window))),
                2,
                t,
                low_threshold,
            )
        };
        let account_rows = if account_rows.is_empty() {
            vec![ChipRow {
                bar_color: t.dot_off,
                label: "额度".into(),
                label_color: t.fg_dim,
                bar_frac: None,
                text: "--".into(),
                text_color: t.fg_dim,
            }]
        } else { account_rows };
        let color = level_color(t, r.worst_used().map(|(_, p)| p), low_threshold);
        out.push(SegmentText {
            provider: ProviderId::Magpie,
            brand: Some(brand.clone()),
            dot: color,
            spans: Vec::new(),
            chip: Some(ChipBadge {
                tile: TileBadge {
                    glyph: initial.clone(),
                    border: color,
                },
                rows: account_rows,
                use_logo: true,
                badge: tag,
            }),
            drag_key: Some(crate::config::group_module_key("magpie", &r.row_key)),
            tight_gap: index > 0,
        });
    }
    out
}

/// 占位段（无数据无错误，且没有任何可用窗口行/余额）：字母 tile + `--` 单行。
fn placeholder_segment(
    r: &ProviderSnapshot,
    t: &Theme,
    initial: String,
    acct: Option<String>,
) -> SegmentText {
    SegmentText {
        provider: r.provider,
        brand: r.brand.clone(),
        dot: t.dot_off,
        spans: Vec::new(),
        chip: Some(ChipBadge {
            tile: TileBadge {
                glyph: initial,
                border: t.dot_off,
            },
            rows: vec![ChipRow {
                bar_color: t.dot_off,
                label: String::new(),
                label_color: t.fg_dim,
                bar_frac: None,
                text: match acct {
                    Some(tag) => format!("{tag} --"),
                    None => "--".into(),
                },
                text_color: t.fg_dim,
            }],
            use_logo: true,
            badge: None,
        }),
        drag_key: None,
        tight_gap: false,
    }
}

/// error 截断原因（两种样式共用）：截 16 字符（完整 message 面板里仍有，
/// 28 字符的 `MAX_ERROR_CHARS`）。text 样式自行补前导空格，chips 直接用。
fn error_msg(r: &ProviderSnapshot) -> String {
    let msg = r
        .message
        .as_deref()
        .filter(|s| !s.is_empty())
        .or(r.error.as_deref())
        .unwrap_or("未知错误");
    ellipsize(msg, MAX_STRIP_ERROR_CHARS)
}

// ---------------------------------------------------------------------------
/// 本地时分（无 chrono 依赖）：`unix − bias×60` 的 UTC 时分，24h 不足补零。
/// `bias_west_min` 用 Windows `ActiveTimeBias` 语义（**西向分钟**，含夏令时
/// 修正，与 `providers/mimo.rs::format_tz` 同款）：中国 -480 → +8h、
/// 印度 -330 → +5:30；正 bias（西半球）相减出负值后 `rem_euclid(24h)`
/// 回绕取模——**只取时分**，换日/负值都不影响输出。
pub(crate) fn local_hm_core(unix: u64, bias_west_min: i32) -> String {
    let local = unix as i64 - i64::from(bias_west_min) * 60;
    let day = local.rem_euclid(86_400);
    format!("{:02}:{:02}", day / 3600, (day % 3600) / 60)
}

/// 当前时区 bias：注册表 `HKLM\...\TimeZoneInformation\ActiveTimeBias`
/// （读法照 `providers/mimo.rs::timezone_header`，winreg 已有依赖）。
/// **进程内读一次缓存**（改时区需重启生效，注明）；读不到（无权限/精简
/// 系统）→ `0` = 按 UTC 显示。
fn active_time_bias() -> i32 {
    static BIAS: OnceLock<i32> = OnceLock::new();
    *BIAS.get_or_init(|| {
        use winreg::RegKey;
        use winreg::enums::HKEY_LOCAL_MACHINE;
        RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SYSTEM\CurrentControlSet\Control\TimeZoneInformation")
            .ok()
            .and_then(|k| k.get_value::<u32, _>("ActiveTimeBias").ok())
            .map(|b| b as i32)
            .unwrap_or(0)
    })
}

/// `unix` 秒 → 本地 `HH:MM`（外壳：注册表拿 bias 注入 `local_hm_core`）。
pub(crate) fn local_hm(unix: u64) -> String {
    local_hm_core(unix, active_time_bias())
}

/// 条的排版结果：放得下的段 + 折叠数 + 窗口期望宽度。
#[derive(Clone, Debug, Default)]
pub struct StripLayout {
    pub drag_targets: Vec<(DragTarget, windows::Win32::Foundation::RECT)>,
    pub segs: Vec<SegmentText>,
    pub overflow: usize,
    pub width: i32,
}

/// 一个段的**拖拽命中矩形**（条内坐标）。
///
/// chips 段的热区 = **整个模块**（从盒左缘到盒右缘、上下留 2 DIP 边），
/// 用户按住文字/血条也能拖；text 段只裹内容（色点 + 文字）。
/// 只扩大命中区不改单击语义：`exceeded_threshold` 仍判定"是否真的拖了"，
/// 没超过阈值就照旧弹面板。
pub(crate) fn drag_hit_rect(
    boxed: bool,
    x: i32,
    width: i32,
    avail_h: i32,
    m: &Metrics,
) -> windows::Win32::Foundation::RECT {
    if boxed {
        let top = m.st(2);
        let bottom = (avail_h - m.st(2)).max(top + 1);
        windows::Win32::Foundation::RECT {
            left: x,
            right: x + width,
            top,
            bottom,
        }
    } else {
        let size = m.st(DOT).max(m.sc(16));
        let top = (avail_h - size) / 2;
        windows::Win32::Foundation::RECT {
            left: x,
            right: x + size,
            top,
            bottom: top + size,
        }
    }
}

/// 段 → 拖拽目标：模块段（`drag_key = Some`）拆出 row_key/池 id；其余 =
/// 供应商级目标（拖动移动整个供应商，与旧版一致）。
pub(crate) fn drag_target_of(seg: &SegmentText) -> DragTarget {
    match &seg.drag_key {
        Some(key) => {
            let (row, gid) = crate::config::split_module_key(key)
                .map(|(r, g)| (r.to_string(), g.to_string()))
                .unwrap_or_default();
            DragTarget {
                key: key.clone(),
                provider: seg.provider,
                row_key: Some(row),
                group_id: Some(gid),
            }
        }
        None => DragTarget {
            key: seg.provider.as_str().into(),
            provider: seg.provider,
            row_key: None,
            group_id: None,
        },
    }
}

/// `+n` 尾部折叠（移植 blue 的宽度预算折叠模式，纯函数化便于边界测试）。
///
/// - `widths`：各段像素宽（不含分隔，含色点/内部间距）；
/// - `sep`：段间分隔 ` · ` 的实测宽度；
/// - `budget`：可用宽（已扣除条内左右留白）；
/// - `pill_w`：`+n` 胶囊预留宽（不含前导分隔，分隔按 `sep` 计）。
///
/// 返回 `(可见段数, 折叠段数, 内容总宽)`；总宽已含折叠时的分隔 + 胶囊。
/// **永不越界**：`(可见, 折叠)` 的总宽（+ 条留白）由调用方交给
/// `strip_placement_in_taskbar` 再钳一次。
///
/// 生产路径走 [`fold_segments_gapped`]（逐段间隙）；这个等间隙版保留给
/// 单测与只关心总宽的调用方。
#[cfg_attr(not(test), allow(dead_code))]
pub fn fold_segments(widths: &[i32], sep: i32, budget: i32, pill_w: i32) -> (usize, usize, i32) {
    let gaps = vec![sep; widths.len()];
    fold_segments_gapped(widths, &gaps, budget, pill_w)
}

/// [`fold_segments`] 的**逐段间隙**版：`gaps[i]` = 第 i 段前面要加的间隙
/// （`gaps[0]` 恒为 0，被忽略）。同一个条上既有供应商间距（宽）又有
/// 同家多池的窄间距时用它，否则测宽与绘制会不一致。
pub fn fold_segments_gapped(
    widths: &[i32],
    gaps: &[i32],
    budget: i32,
    pill_w: i32,
) -> (usize, usize, i32) {
    let gap_at = |i: usize| {
        if i == 0 {
            0
        } else {
            gaps.get(i).copied().unwrap_or(0)
        }
    };
    let mut w = 0i32;
    let mut n = 0usize;
    for (i, &seg) in widths.iter().enumerate() {
        let add = gap_at(i) + seg;
        // 取了第 i 段之后若还会折掉后面的段，就为 "分隔 + 胶囊" 预留——
        // 这样折叠后的总宽永远不超预算（差 1px 也不行）。
        let reserve = if widths.len() - i > 1 {
            gap_at(i + 1) + pill_w
        } else {
            0
        };
        if w + add + reserve > budget {
            break;
        }
        w += add;
        n += 1;
    }
    let overflow = widths.len() - n;
    if overflow > 0 {
        if n > 0 {
            w += gap_at(n);
        }
        w += pill_w;
    }
    (n, overflow, w)
}

// ---------------------------------------------------------------------------
pub fn slot_tag(slot: WindowSlot) -> &'static str {
    match slot {
        WindowSlot::Rolling => "5h",
        WindowSlot::Weekly => "周",
        WindowSlot::Monthly => "月",
    }
}

// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Money, MoneyUnit, UsageWindow};

    fn theme() -> Theme {
        crate::theme::detect()
    }

    #[test]
    fn selected_category_controls_chips_text_and_panel() {
        use crate::config::DisplayMode;
        let mut raw = ProviderSnapshot::new(ProviderId::Mimo);
        raw.monthly = Some(UsageWindow::new_percent(35.0));
        raw.balance = Some(Money {
            amount: 12.34,
            unit: MoneyUnit::Cny,
        });
        let t = theme();
        let metrics = Metrics::new(96);
        let balance = DisplayMode::Balance.project(raw.clone());
        let plan = DisplayMode::Plan.project(raw);
        for (row, expected, forbidden) in [(balance, "12.34", "35%"), (plan, "35%", "12.34")] {
            for style in [StripStyle::Chips, StripStyle::Text] {
                let segments =
                    build_segments(std::slice::from_ref(&row), &t, 10, style, 48, &metrics);
                let text = format!("{segments:?}");
                assert!(text.contains(expected), "{text}");
                assert!(!text.contains(forbidden), "{text}");
            }
            let text = format!("{:?}", super::super::graphite::rows(&[row], 10));
            assert!(text.contains(expected), "{text}");
            assert!(!text.contains(forbidden), "{text}");
        }
    }

    #[test]
    fn fold_exact_fit_keeps_all_segments() {
        // 三段各 100，分隔 10，胶囊 44：总 = 100 + 110 + 100 = 320。
        // 预算正好 320 → 全部放得下，零折叠、零胶囊。
        let (n, ov, w) = fold_segments(&[100, 100, 100], 10, 320, 44);
        assert_eq!((n, ov), (3, 0));
        assert_eq!(w, 320);
    }

    #[test]
    fn fold_one_pixel_short_folds_last_segment() {
        // 差 1px：第 3 段塞不下 → 折叠成 "+1" 胶囊。
        let (n, ov, w) = fold_segments(&[100, 100, 100], 10, 319, 44);
        assert_eq!((n, ov), (2, 1));
        // 210(两段) + 10(分隔) + 44(胶囊) = 264，绝不越界
        assert_eq!(w, 264);
        assert!(w <= 319);
    }

    #[test]
    fn fold_empty_and_single() {
        assert_eq!(fold_segments(&[], 10, 300, 44), (0, 0, 0));
        // 单段且放得下：没有"之后还会折"的段，不预留胶囊
        assert_eq!(fold_segments(&[200], 10, 200, 44), (1, 0, 200));
        // 单段放不下：可见 0，只剩胶囊（无前导分隔）
        assert_eq!(fold_segments(&[200], 10, 199, 44), (0, 1, 44));
    }

    /// 逐段间隙：同家续接模块用窄间隙时，同样预算能多放下内容
    /// （这正是"2 账号 × 3 池"在窄条上仍有救的原因）。
    #[test]
    fn fold_with_per_segment_gaps_fits_more_than_uniform() {
        // 三段各 100；常规间隙 18 → 需要 100+118+118 = 336，预算 300 放不下后两段
        let (n_wide, ov_wide, _) = fold_segments(&[100, 100, 100], 18, 300, 44);
        assert_eq!((n_wide, ov_wide), (2, 1));
        // 后两段用 7 的组内间隙 → 100+107+107 = 314 仍超 300。
        // 收紧到 340 预算：宽间隙 336 也放得下 → 验证窄间隙确实更省
        let (n_narrow, ov_narrow, w_narrow) =
            fold_segments_gapped(&[100, 100, 100], &[0, 7, 7], 330, 44);
        assert_eq!((n_narrow, ov_narrow), (3, 0), "窄间隙三段全放下");
        assert_eq!(w_narrow, 314);
        // 同一预算下宽间隙只放得下两段
        assert_eq!(fold_segments(&[100, 100, 100], 18, 330, 44).0, 2);
        // gaps 缺项按 0 处理（防御）
        assert_eq!(fold_segments_gapped(&[100], &[], 100, 44), (1, 0, 100));
    }

    #[test]
    fn fold_first_segment_too_wide_collapses_to_pill() {
        // 第一段就比预算宽：0 段可见，条缩成 "+n" 胶囊仍不越界
        let (n, ov, w) = fold_segments(&[500, 10, 10], 10, 100, 44);
        assert_eq!((n, ov), (0, 3));
        assert_eq!(w, 44);
        assert!(w <= 100);
    }

    #[test]
    fn fold_never_exceeds_budget_across_randomish_inputs() {
        for budget in 50..400 {
            let widths: Vec<i32> = (0..7).map(|i| 30 + i * 17).collect();
            let (_, _, w) = fold_segments(&widths, 12, budget, 44);
            let clamped = w.max(0);
            // 可见段总能放下；折叠时总宽 = 内容 + 分隔 + 胶囊 ≤ 预算
            // （预算极小时内容为纯胶囊 44，可能略超 44 的预算——此时条会被
            //  placement 钳到 MIN_STRIP_WIDTH，这里只校验非负）
            if clamped > 44 {
                assert!(clamped <= budget, "budget={budget} w={clamped}");
            }
        }
    }

    /// chips 下 fold 的 `sep` 换成盒间纯间隙 `CHIP_GAP`（不画 ` · `）：
    /// 边界语义不变——正好放得下零折叠、差 1px 折叠且总宽不越预算。
    #[test]
    fn fold_with_chip_gap_separators_never_exceeds_budget() {
        let sep = crate::strip::geometry::CHIP_GAP; // 96dpi: physical gap equals the design value
        // Three complete segments, including the actual inter-provider gaps.
        let (n, ov, w) = fold_segments(&[120, 120, 120], sep, 120 * 3 + sep * 2, 44);
        assert_eq!((n, ov), (3, 0));
        assert_eq!(w, 120 * 3 + sep * 2);
        // One pixel short folds the last segment, preserving the budget.
        let (n2, ov2, w2) = fold_segments(&[120, 120, 120], sep, 120 * 3 + sep * 2 - 1, 44);
        assert_eq!((n2, ov2), (2, 1));
        assert_eq!(w2, 120 * 2 + sep * 2 + 44);
        assert!(w2 < 120 * 3 + sep * 2);
    }

    #[test]
    fn segments_tile_windows_balance_and_placeholder() {
        let t = theme();
        let mut ok = ProviderSnapshot::new(ProviderId::Mimo);
        ok.monthly = Some(UsageWindow::new_percent(63.4));
        ok.balance = Some(Money {
            amount: 12.34,
            unit: MoneyUnit::Cny,
        });
        let miss = ProviderSnapshot::new(ProviderId::OpenCodeGo); // 占位：无数据无错误
        let err = ProviderSnapshot::error(ProviderId::Antigravity, "no-key", "未配置 API Key");
        let segs = build_segments(
            &[ok, miss, err],
            &t,
            10,
            StripStyle::Text,
            48,
            &Metrics::new(96),
        );
        assert_eq!(segs.len(), 3);

        // 有窗口数据：短名(fg) + 固定三窗口（缺失 = ` -` 暗色，绝不画 0）
        // + 余额(fg)；色点按最严重窗口（63 ≥50 → 黄）。
        assert_eq!(segs[0].dot, t.dot_mid);
        assert_eq!(
            segs[0].spans,
            vec![
                ("MiMo".to_string(), t.fg),
                (" -".to_string(), t.fg_dim),    // 5h 缺失
                (" -".to_string(), t.fg_dim),    // 周 缺失
                (" 63%".to_string(), t.dot_mid), // 月 63（每窗口独立分级）
                (" ¥12.34".to_string(), t.fg),
            ]
        );

        // 无数据无错误（占位）：短名(fg) + ` --`(暗)，色点灰
        assert_eq!(segs[1].dot, t.dot_off);
        assert_eq!(
            segs[1].spans,
            vec![("GO".to_string(), t.fg), (" --".to_string(), t.fg_dim),]
        );

        // error：`!短名` + 空格 + 截断原因（都暗），色点灰
        assert_eq!(segs[2].dot, t.dot_off);
        assert_eq!(
            segs[2].spans,
            vec![
                ("!AGY".to_string(), t.fg_dim),
                (" 未配置 API Key".to_string(), t.fg_dim),
            ]
        );
    }

    /// 三窗口全平铺；缺失的那个显示 ` -` 暗色（真实 0% 仍画 ` 0%` 绿）。
    #[test]
    fn all_three_windows_render_and_missing_one_is_dim_dash() {
        let t = theme();
        let mut s = ProviderSnapshot::new(ProviderId::Mimo);
        s.rolling = Some(UsageWindow::new_percent(0.0)); // 真实 0%
        s.monthly = Some(UsageWindow::new_percent(63.0));
        // 周缺失
        let segs = build_segments(&[s], &t, 10, StripStyle::Text, 48, &Metrics::new(96));
        let spans = &segs[0].spans;
        assert_eq!(spans.len(), 4); // 短名 + 三窗口
        assert_eq!(spans[0].0, "MiMo");
        assert_eq!(spans[0].1, t.fg);
        assert_eq!(spans[1].0, " 0%");
        assert_eq!(spans[1].1, t.dot_ok);
        assert_eq!(spans[2].0, " -"); // 缺失 ≠ 0
        assert_eq!(spans[2].1, t.fg_dim);
        assert_eq!(spans[3].0, " 63%");
        assert_eq!(spans[3].1, t.dot_mid);
    }

    /// 金额-only provider（DeepSeek 这类）：不上 `-/-/-`，直接 短名 + 金额。
    #[test]
    fn amount_only_provider_skips_window_dashes() {
        let t = theme();
        let mut ds = ProviderSnapshot::new(ProviderId::DeepSeek);
        ds.balance = Some(Money {
            amount: 3.5,
            unit: MoneyUnit::Usd,
        });
        let segs = build_segments(&[ds], &t, 10, StripStyle::Text, 48, &Metrics::new(96));
        assert_eq!(segs[0].spans.len(), 2);
        assert_eq!(segs[0].spans[0].0, "DS");
        assert_eq!(segs[0].spans[0].1, t.fg);
        assert_eq!(segs[0].spans[1].0, " $3.50");
        assert_eq!(segs[0].spans[1].1, t.fg);
        // 没有窗口 → 色点灰（worst 不存在）
        assert_eq!(segs[0].dot, t.dot_off);
    }

    /// 错误段带上截断的失败原因（条上 16 字符，完整 message 面板里仍有）。
    #[test]
    fn error_segment_carries_truncated_reason() {
        let t = theme();
        let long = "请求超时：连接额度服务失败（timeout after 20s）";
        let err = ProviderSnapshot::error(ProviderId::DeepSeek, "http", long);
        let segs = build_segments(&[err], &t, 10, StripStyle::Text, 48, &Metrics::new(96));
        assert_eq!(segs[0].spans.len(), 2);
        assert_eq!(segs[0].spans[0].0, "!DS");
        assert_eq!(segs[0].spans[0].1, t.fg_dim);
        let reason = &segs[0].spans[1].0;
        assert!(reason.starts_with(' '));
        // 前导空格 + 截到 16 字符（末位是省略号）
        assert!(reason.chars().count() <= 1 + MAX_STRIP_ERROR_CHARS);
        assert!(reason.ends_with('…'));
        assert_eq!(segs[0].spans[1].1, t.fg_dim);
        assert_eq!(segs[0].dot, t.dot_off);
    }

    /// 颜色也是信息：每个窗口数字按**自己**的 used 分级着色；
    /// 色点仍按最严重窗口。
    #[test]
    fn each_window_number_is_colored_by_its_own_level() {
        let t = theme();
        let mut s = ProviderSnapshot::new(ProviderId::Claude);
        s.rolling = Some(UsageWindow::new_percent(10.0)); // 低已用 → 绿
        s.weekly = Some(UsageWindow::new_percent(60.0)); // 中 → 黄
        s.monthly = Some(UsageWindow::new_percent(95.0)); // 高 → 红
        let segs = build_segments(&[s], &t, 10, StripStyle::Text, 48, &Metrics::new(96));
        let spans = &segs[0].spans;
        assert_eq!(spans.len(), 4);
        assert_eq!(spans[1].0, " 10%");
        assert_eq!(spans[1].1, t.dot_ok);
        assert_eq!(spans[2].0, " 60%");
        assert_eq!(spans[2].1, t.dot_mid);
        assert_eq!(spans[3].0, " 95%");
        assert_eq!(spans[3].1, t.dot_low);
        // 色点 = 最严重窗口（95% 剩 5 ≤ 阈值 → 红）
        assert_eq!(segs[0].dot, t.dot_low);
    }

    // ========= chips（QuotaDock 盒式血条形态）=========

    /// 盒内行结构 + **缺窗口整行跳过**：有数据的窗口各一根条（label dim +
    /// 每行独立 level 色 + 血条万分比）；rolling 缺失 → 根本不出 5h 行（不造 0）；
    /// tile 边框 = 最严重窗口；内容全在 `chip.rows`（`spans` 留空）。
    #[test]
    fn chips_box_rows_labels_and_per_window_colors() {
        let t = theme();
        let m = Metrics::new(96);
        let mut s = ProviderSnapshot::new(ProviderId::Mimo);
        s.weekly = Some(UsageWindow::new_percent(7.0));
        s.monthly = Some(UsageWindow::new_percent(65.0));
        // rolling 缺失 → 该行整行跳过
        let segs = build_segments(&[s], &t, 10, StripStyle::Chips, 48, &m);
        assert_eq!(segs.len(), 1);
        assert!(segs[0].spans.is_empty());
        let chip = segs[0].chip.as_ref().unwrap();
        // 高度够 3 行，但只有两个窗口有数据 → 只有 2 根条
        assert_eq!(chip.rows.len(), 2);
        assert!(!chip.single_row());
        assert!(chip.rows.iter().all(|r| r.label != "5h:"), "缺失窗口不出行");
        // 行1 周 7% → 绿，血条 7%
        assert_eq!(chip.rows[0].label, "周:");
        assert_eq!(chip.rows[0].label_color, t.fg);
        assert_eq!(chip.rows[0].bar_frac, Some(700));
        assert_eq!(chip.rows[0].text, "7%");
        assert_eq!(chip.rows[0].text_color, t.fg);
        assert_eq!(
            chip.rows[0].bar_color,
            theme::strip_level_color(Some(7.0), 10)
        );
        // 行2 月 65% → 黄，血条 65%
        assert_eq!(chip.rows[1].label, "月:");
        assert_eq!(chip.rows[1].bar_frac, Some(6500));
        assert_eq!(chip.rows[1].text, "65%");
        assert_eq!(chip.rows[1].text_color, t.fg);
        assert_eq!(
            chip.rows[1].bar_color,
            theme::strip_level_color(Some(65.0), 10)
        );
        // tile 边框 = level_color(最严重窗口 65%) → 黄
        assert_eq!(chip.tile.border, t.dot_mid);
    }

    /// 两窗口 provider（Antigravity 只有 5h/周）→ 不出月行（高度给足也不出）。
    #[test]
    fn chips_two_window_provider_has_no_month_row() {
        let t = theme();
        let m = Metrics::new(96);
        let mut agy = ProviderSnapshot::new(ProviderId::Antigravity);
        agy.rolling = Some(UsageWindow::new_percent(5.0));
        agy.weekly = Some(UsageWindow::new_percent(41.0));
        let segs = build_segments(&[agy], &t, 10, StripStyle::Chips, 48, &m);
        let chip = segs[0].chip.as_ref().unwrap();
        assert_eq!(chip.rows.len(), 2);
        assert_eq!(chip.rows[0].label, "5h:");
        assert_eq!(chip.rows[1].label, "周:");
        assert!(chip.rows.iter().all(|r| r.label != "月:"));
    }

    /// 全三窗口有数据 + 高度充足 → 仍三行（行数上限逻辑照旧）。
    #[test]
    fn chips_all_three_windows_keep_three_rows() {
        let t = theme();
        let m = Metrics::new(96);
        let mut s = ProviderSnapshot::new(ProviderId::Mimo);
        s.rolling = Some(UsageWindow::new_percent(1.0));
        s.weekly = Some(UsageWindow::new_percent(3.0));
        s.monthly = Some(UsageWindow::new_percent(63.0));
        let segs = build_segments(&[s], &t, 10, StripStyle::Chips, 48, &m);
        let chip = segs[0].chip.as_ref().unwrap();
        assert_eq!(chip.rows.len(), 3);
        assert_eq!(
            chip.rows
                .iter()
                .map(|r| r.label.as_str())
                .collect::<Vec<_>>(),
            vec!["5h:", "周:", "月:"]
        );
        assert!(chip.rows.iter().all(|r| r.bar_frac.is_some()));
    }

    /// 单窗口 provider → 只一根条（仍是血条行，不是纯文本单行）。
    #[test]
    fn chips_single_window_renders_one_bar_row() {
        let t = theme();
        let m = Metrics::new(96);
        let mut s = ProviderSnapshot::new(ProviderId::DeepSeek);
        s.monthly = Some(UsageWindow::new_percent(95.0));
        let segs = build_segments(&[s], &t, 10, StripStyle::Chips, 48, &m);
        assert_eq!(segs.len(), 1);
        let chip = segs[0].chip.as_ref().unwrap();
        assert_eq!(chip.rows.len(), 1);
        assert_eq!(chip.rows[0].label, "月:");
        assert_eq!(chip.rows[0].bar_frac, Some(9500));
        // 有血条 → single_row()（要求 bar_frac=None）为 false，走血条行布局
        assert!(!chip.single_row());
        // 95% 已用 ≥ 告警线（100-10）→ 数值文字用告警色（不只是血条填充）
        assert_eq!(
            chip.rows[0].text_color,
            theme::strip_level_color(Some(95.0), 10)
        );
        assert_eq!(
            chip.rows[0].bar_color,
            theme::strip_level_color(Some(95.0), 10)
        ); // 95 ≥ 90 → 红
    }

    // ================= 多账号仍贴厂商 logo（实机反馈回退） =================

    /// 构造多账号行（上游契约：provider=AGY + `row_key` 带 24hex +
    /// `account_label` = 该账号 email）。
    fn agy_row(row_key: &str, email: Option<&str>, monthly: f64) -> ProviderSnapshot {
        let mut s = ProviderSnapshot::new(ProviderId::Antigravity);
        s.row_key = row_key.into();
        s.account_label = email.map(|e| e.to_string());
        s.monthly = Some(UsageWindow::new_percent(monthly));
        s
    }

    /// 同 provider 两行（不同 email）→ **两段都继续贴厂商 logo**
    /// （use_logo=true、glyph=短名首字母回退值）；边框/行结构/血条全不变。
    /// 多账号 → 标签列带账号短标签（邮箱 @ 前段截 6 字），账号一眼可辨。
    #[test]
    fn chips_multi_account_rows_keep_vendor_logo() {
        let t = theme();
        let m = Metrics::new(96);
        let rows = vec![
            agy_row(
                "antigravity:aaaaaaaaaaaaaaaaaaaaaaaa",
                Some("ye267@gmail.com"),
                10.0,
            ),
            agy_row(
                "antigravity:bbbbbbbbbbbbbbbbbbbbbbbb",
                Some("jdoe@gmail.com"),
                20.0,
            ),
        ];
        let segs = build_segments(&rows, &t, 10, StripStyle::Chips, 48, &m);
        assert_eq!(segs.len(), 2);
        let c0 = segs[0].chip.as_ref().unwrap();
        let c1 = segs[1].chip.as_ref().unwrap();
        // 多账号仍贴 logo（不换邮箱首字母）
        assert!(c0.use_logo, "多账号各段仍贴厂商 logo");
        assert!(c1.use_logo);
        assert_eq!(c0.tile.glyph, "A"); // glyph = 短名 AGY 首字母（无资产回退值）
        assert_eq!(c1.tile.glyph, "A");
        // 边框仍按最严重窗口分级（10%/20% → 绿）
        assert_eq!(c0.tile.border, t.dot_ok);
        assert_eq!(c1.tile.border, t.dot_ok);
        // 行结构不变：各一根 月 血条行；标签列 = 账号短标签·槽位
        assert_eq!(c0.rows.len(), 1);
        assert_eq!(c0.rows[0].label, "ye26·月:");
        assert_eq!(c1.rows[0].label, "jdoe·月:");
        assert_eq!(c0.rows[0].bar_frac, Some(1000));
        assert!(!c0.single_row());
    }

    /// 单账号 provider（行数=1，即便带 row_key/email）保持旧格式（无账号标签）。
    #[test]
    fn chips_single_account_row_keeps_logo() {
        let t = theme();
        let m = Metrics::new(96);
        let row = agy_row(
            "antigravity:983960aba4e3fcf0bd4b2221",
            Some("ye267@gmail.com"),
            33.0,
        );
        let segs = build_segments(&[row], &t, 10, StripStyle::Chips, 48, &m);
        let chip = segs[0].chip.as_ref().unwrap();
        assert!(chip.use_logo, "单账号保持贴 logo");
        assert_eq!(chip.tile.glyph, "A"); // 短名 AGY 首字母（未走邮箱规则）
        assert_eq!(chip.rows[0].label, "月:", "单账号不加账号标签（旧格式）");
    }

    /// 有无 email 都不影响 logo 决策（邮箱只进面板/tooltip，不上 tile）。
    #[test]
    fn chips_multi_account_email_presence_does_not_change_logo() {
        let t = theme();
        let m = Metrics::new(96);
        let rows = vec![
            agy_row(
                "antigravity:aaaaaaaaaaaaaaaaaaaaaaaa",
                Some("ye267@gmail.com"),
                10.0,
            ),
            agy_row("antigravity:cccccccccccccccccccccccc", None, 20.0),
        ];
        let segs = build_segments(&rows, &t, 10, StripStyle::Chips, 48, &m);
        assert_eq!(segs.len(), 2);
        for s in &segs {
            let chip = s.chip.as_ref().unwrap();
            assert!(chip.use_logo, "无论有无 email 都贴 logo");
            assert_eq!(chip.tile.glyph, "A"); // 恒为短名首字母（回退值）
        }
    }

    /// 多账号下 error 行规则不变：仍是 `!` 灰 tile + 不贴 logo；
    /// 好行照常贴 logo。
    #[test]
    fn chips_error_row_keeps_bang_glyph_under_multi_account() {
        let t = theme();
        let m = Metrics::new(96);
        let good = agy_row(
            "antigravity:aaaaaaaaaaaaaaaaaaaaaaaa",
            Some("ye267@gmail.com"),
            10.0,
        );
        let mut err = ProviderSnapshot::error(ProviderId::Antigravity, "no-key", "未配置 API Key");
        err.row_key = "antigravity:eeeeeeeeeeeeeeeeeeeeeeee".into();
        err.account_label = Some("coyote@example.com".into());
        let segs = build_segments(&[good, err], &t, 10, StripStyle::Chips, 48, &m);
        assert_eq!(segs.len(), 2);
        // 好行：照常贴厂商 logo、glyph=短名首字母
        let ok_chip = segs[0].chip.as_ref().unwrap();
        assert_eq!(ok_chip.tile.glyph, "A");
        assert!(ok_chip.use_logo);
        // Errors retain provider identity; the message carries the error state.
        let err_chip = segs[1].chip.as_ref().unwrap();
        assert_eq!(err_chip.tile.glyph, "!");
        assert_eq!(err_chip.tile.border, t.dot_off);
        assert!(err_chip.use_logo);
        assert!(err_chip.single_row());
    }

    /// 多账号下余额段照常：glyph 保留 ¥（无资产回退值）、贴 logo、COIN 边框不变；
    /// 标签列 = `账号·余额`。
    #[test]
    fn chips_multi_account_balance_segment_keeps_coin_and_logo() {
        let t = theme();
        let m = Metrics::new(96);
        let mut a = agy_row(
            "antigravity:aaaaaaaaaaaaaaaaaaaaaaaa",
            Some("ye267@gmail.com"),
            10.0,
        );
        a.balance = Some(Money {
            amount: 12.34,
            unit: MoneyUnit::Cny,
        });
        let b = agy_row(
            "antigravity:bbbbbbbbbbbbbbbbbbbbbbbb",
            Some("jdoe@gmail.com"),
            20.0,
        );
        let segs = build_segments(&[a, b], &t, 10, StripStyle::Chips, 48, &m);
        // A 窗口段 + A 余额段 + B 窗口段
        assert_eq!(segs.len(), 3);
        let bal = segs[1].chip.as_ref().unwrap();
        assert_eq!(bal.tile.glyph, "¥"); // 保留 ¥（回退值；有资产时被 logo 覆盖）
        assert_eq!(bal.tile.border, theme::COIN); // COIN 蓝边不变
        assert!(bal.use_logo, "多账号余额段照常贴 logo");
        assert!(bal.single_row());
        assert_eq!(bal.rows[0].label, "ye26·余额");
        assert!(segs[0].chip.as_ref().unwrap().use_logo);
        assert!(segs[2].chip.as_ref().unwrap().use_logo);
    }

    // ================= Antigravity 额度分组（chips / text 两样式） =================

    fn grouped_row(row_key: &str, email: Option<&str>) -> ProviderSnapshot {
        let mut s = ProviderSnapshot::new(ProviderId::Antigravity);
        s.row_key = row_key.into();
        s.account_label = email.map(|e| e.to_string());
        s.groups = vec![
            crate::model::QuotaGroup {
                id: "gemini".into(),
                label: "Gemini 模型".into(),
                rolling: Some(UsageWindow::new_percent(10.0)),
                weekly: Some(UsageWindow::new_percent(2.0)),
                monthly: None,
            },
            crate::model::QuotaGroup {
                id: "third_party".into(),
                label: "第三方模型".into(),
                rolling: Some(UsageWindow::new_percent(0.0)),
                weekly: Some(UsageWindow::new_percent(0.0)),
                monthly: None,
            },
            crate::model::QuotaGroup {
                id: "gemini4".into(),
                label: "Gemini4 模型".into(),
                rolling: None,
                weekly: Some(UsageWindow::new_percent(41.0)),
                monthly: None,
            },
        ];
        let (r, w, m) = crate::model::project_groups_top(&s.groups);
        s.rolling = r;
        s.weekly = w;
        s.monthly = m;
        s
    }

    /// 「只显示 Gemini」（单池）+ 多账号：每个账号的模块各自贴自己的 logo
    /// （跨账号不去重），并且**都挂账号徽标**才认得出是哪个号。
    #[test]
    fn single_group_multi_account_keeps_per_account_logo_and_badge() {
        let t = theme();
        let m = Metrics::new(96);
        // 构造只有 gemini 一池的两个账号行
        let mut rows: Vec<ProviderSnapshot> = ["aaaa", "cccc"]
            .iter()
            .zip(["ye267@gmail.com", "sk010@gmail.com"])
            .map(|(id, email)| {
                let mut s = ProviderSnapshot::new(ProviderId::Antigravity);
                s.row_key = format!("antigravity:{id}");
                s.account_label = Some(email.into());
                s.groups = vec![crate::model::QuotaGroup {
                    id: "gemini".into(),
                    label: "Gemini 模型".into(),
                    rolling: Some(UsageWindow::new_percent(0.0)),
                    weekly: Some(UsageWindow::new_percent(6.0)),
                    monthly: None,
                }];
                s
            })
            .collect();
        rows[0].rolling = Some(UsageWindow::new_percent(0.0));
        rows[0].weekly = Some(UsageWindow::new_percent(6.0));
        rows[1].rolling = Some(UsageWindow::new_percent(0.0));
        rows[1].weekly = Some(UsageWindow::new_percent(20.0));
        let segs = build_segments(&rows, &t, 10, StripStyle::Chips, 48, &m);
        assert_eq!(segs.len(), 2, "两账号 × 单池 = 两段");
        // 两个账号各自贴 logo（每个账号是独立模块，跨账号不去重）
        assert!(segs[0].chip.as_ref().unwrap().use_logo);
        assert!(
            segs[1].chip.as_ref().unwrap().use_logo,
            "第二个账号也要有自己的供应商图标"
        );
        // 两条都带账号徽标（相邻模块靠它区分账号）
        assert_eq!(
            segs[0].chip.as_ref().unwrap().badge.as_deref(),
            Some("ye26")
        );
        assert_eq!(
            segs[1].chip.as_ref().unwrap().badge.as_deref(),
            Some("sk01")
        );
        // 单账号单池时不加徽标（省宽度，旧行为不变）
        let segs = build_segments(&rows[..1], &t, 10, StripStyle::Chips, 48, &m);
        assert_eq!(segs[0].chip.as_ref().unwrap().badge, None);
        assert!(segs[0].chip.as_ref().unwrap().use_logo);
    }

    /// 单账号三池 → 三个模块（每池一段、段内两根血条行）；标签列 = 池短
    /// 标签·槽位（`G·5h:` / `3P·周:` / `G4·周:`）；Gemini4 只有周窗。
    /// **只有首池贴 logo**（续接池不重复画同一家图标），边框按各池最差；
    /// 段带模块级 drag_key（可单独拖动）。
    #[test]
    fn chips_quota_groups_render_one_chip_per_pool() {
        let t = theme();
        let m = Metrics::new(96);
        let segs = build_segments(
            &[grouped_row("antigravity:aaaa", Some("one@gmail.com"))],
            &t,
            10,
            StripStyle::Chips,
            48,
            &m,
        );
        assert_eq!(segs.len(), 3, "三池三模块");
        let labels: Vec<Vec<&str>> = segs
            .iter()
            .map(|s| {
                s.chip
                    .as_ref()
                    .unwrap()
                    .rows
                    .iter()
                    .map(|r| r.label.as_str())
                    .collect()
            })
            .collect();
        // 标签列只写槽位；池身份走徽标（单账号 → 无账号前缀）。
        assert_eq!(labels[0], vec!["5h", "wk"]);
        assert_eq!(labels[1], vec!["5h", "wk"]);
        assert_eq!(labels[2], vec!["wk"], "Gemini4 只有周窗");
        assert_eq!(segs[0].chip.as_ref().unwrap().badge.as_deref(), Some("G"));
        assert_eq!(segs[1].chip.as_ref().unwrap().badge.as_deref(), Some("3P"));
        assert_eq!(segs[2].chip.as_ref().unwrap().badge.as_deref(), Some("G4"));
        // 同账号多池归组：首池贴 logo，续接池不贴（否则像 4 家不同供应商）。
        assert!(segs[0].chip.as_ref().unwrap().use_logo);
        assert!(
            !segs[1].chip.as_ref().unwrap().use_logo && !segs[2].chip.as_ref().unwrap().use_logo,
            "同一账号的续接池不重复贴 logo"
        );
        // 边框按各池最差：10% 绿 / 0% 绿 / 41% 绿（<50 都是绿档）
        assert_eq!(segs[0].chip.as_ref().unwrap().tile.border, t.dot_ok);
        assert_eq!(segs[2].chip.as_ref().unwrap().tile.border, t.dot_ok);
        // 数值与血条照旧
        assert_eq!(segs[0].chip.as_ref().unwrap().rows[0].text, "10%");
        assert_eq!(segs[0].chip.as_ref().unwrap().rows[0].bar_frac, Some(1000));
        // 模块级拖拽键（"{row_key}#{group_id}"）
        assert_eq!(segs[0].drag_key.as_deref(), Some("antigravity:aaaa#gemini"));
        assert_eq!(
            segs[1].drag_key.as_deref(),
            Some("antigravity:aaaa#third_party")
        );
        assert_eq!(
            segs[2].drag_key.as_deref(),
            Some("antigravity:aaaa#gemini4")
        );
    }

    /// 同账号多池归组：账号标签只贴首池，续接池靠池短标签区分。
    #[test]
    fn chips_quota_groups_tag_account_only_on_first_pool() {
        let t = theme();
        let m = Metrics::new(96);
        let rows = vec![
            grouped_row("antigravity:aaaa", Some("ye267@gmail.com")),
            grouped_row("antigravity:bbbb", Some("sk010@gmail.com")),
        ];
        let segs = build_segments(&rows, &t, 10, StripStyle::Chips, 48, &m);
        let labels: Vec<String> = segs
            .iter()
            .map(|s| s.chip.as_ref().unwrap().rows[0].label.clone())
            .collect();
        assert_eq!(
            labels,
            vec!["5h", "5h", "wk", "5h", "5h", "wk"],
            "所有模块的标签列都只有槽位（首行 5h；G4 只有周）"
        );
        let badges: Vec<String> = segs
            .iter()
            .map(|s| s.chip.as_ref().unwrap().badge.clone().unwrap_or_default())
            .collect();
        assert_eq!(
            badges,
            vec!["ye26G", "3P", "G4", "sk01G", "3P", "G4"],
            "每个账号的首池带账号标签，续接池只带池标签"
        );
        // 每个账号的**首池**贴 logo（同账号续接池不贴，靠徽标辨识）：
        // 跨账号各留一个，因为每个账号是可独立拖拽/换屏的模块。
        let logos: Vec<bool> = segs
            .iter()
            .map(|s| s.chip.as_ref().unwrap().use_logo)
            .collect();
        assert_eq!(
            logos,
            vec![true, false, false, true, false, false],
            "每个账号首池一个 logo（同家图标 3 次 → 每账号 1 次）"
        );
    }

    /// 多账号 × 多池：标签列只写槽位（`5h` / `周`），账号与池身份走
    /// logo 旁的徽标（`ye26G` / `3P`）——窄任务栏上 6 个模块才放得下。
    #[test]
    fn chips_multi_account_quota_groups_compose_tags() {
        let t = theme();
        let m = Metrics::new(96);
        let rows = vec![
            grouped_row(
                "antigravity:aaaaaaaaaaaaaaaaaaaaaaaa",
                Some("ye267@gmail.com"),
            ),
            grouped_row(
                "antigravity:bbbbbbbbbbbbbbbbbbbbbbbb",
                Some("sk010@gmail.com"),
            ),
        ];
        let segs = build_segments(&rows, &t, 10, StripStyle::Chips, 48, &m);
        assert_eq!(segs.len(), 6, "2 账号 × 3 池");
        let first = segs[0].chip.as_ref().unwrap();
        assert_eq!(first.rows[0].label, "5h", "标签列只剩槽位");
        assert_eq!(
            first.badge.as_deref(),
            Some("ye26G"),
            "首池徽标 = 账号 + 池"
        );
        assert_eq!(
            segs[1].chip.as_ref().unwrap().badge.as_deref(),
            Some("3P"),
            "续接池徽标只有池标签"
        );
        let second_acct = segs[3].chip.as_ref().unwrap();
        assert_eq!(second_acct.badge.as_deref(), Some("sk01G"));
        // 每个模块的 drag_key 带各自账号 id
        assert_eq!(
            segs[0].drag_key.as_deref(),
            Some("antigravity:aaaaaaaaaaaaaaaaaaaaaaaa#gemini")
        );
        assert_eq!(
            segs[3].drag_key.as_deref(),
            Some("antigravity:bbbbbbbbbbbbbbbbbbbbbbbb#gemini")
        );
    }

    /// 只剩一个池（其它被隐藏后）→ 不显示池标签，账号徽标仍保留。
    #[test]
    fn chips_single_visible_group_keeps_account_badge_only() {
        let t = theme();
        let m = Metrics::new(96);
        let mut row = grouped_row("antigravity:aaaa", Some("one@gmail.com"));
        row.groups.truncate(1); // 只留 Gemini 池
        let (r, w, mm) = crate::model::project_groups_top(&row.groups);
        row.rolling = r;
        row.weekly = w;
        row.monthly = mm;
        let segs = build_segments(&[row], &t, 10, StripStyle::Chips, 48, &m);
        assert_eq!(segs.len(), 1);
        let chip = segs[0].chip.as_ref().unwrap();
        assert_eq!(chip.rows[0].label, "5h");
        assert_eq!(chip.rows[1].label, "wk");
        assert_eq!(
            chip.badge, None,
            "单账号单池 → 无需辨识信息，徽标省略（与历史显示一致）"
        );
    }

    /// 模块顺序（拖拽交换产生）：连续模块段按 `group_order` 稳定重排，
    /// 可跨账号交错；未列出的模块排在已列出者之后；供应商级段不参与。
    #[test]
    fn group_order_reorders_module_runs_across_accounts() {
        let t = theme();
        let m = Metrics::new(96);
        let rows = vec![
            grouped_row("antigravity:aaaa", Some("ye267@gmail.com")),
            grouped_row("antigravity:bbbb", Some("sk010@gmail.com")),
        ];
        // 默认（空序）：A·G A·3P A·G4 B·G B·3P B·G4
        let plain = build_segments(&rows, &t, 10, StripStyle::Chips, 48, &m);
        let key_of = |i: usize| plain[i].drag_key.clone().unwrap();
        assert_eq!(key_of(0), "antigravity:aaaa#gemini");
        // 序：B·gemini → A·gemini → B·third_party（A·3P 未列出 → 排在后面，
        // G4 等保持原相对顺序）
        let order = vec![
            "antigravity:bbbb#gemini".to_string(),
            "antigravity:aaaa#gemini".to_string(),
            "antigravity:bbbb#third_party".to_string(),
        ];
        let segs = build_segments_ordered(&rows, &t, 10, StripStyle::Chips, 48, &m, &order);
        let keys: Vec<&str> = segs
            .iter()
            .map(|s| s.drag_key.as_deref().unwrap())
            .collect();
        assert_eq!(
            keys,
            vec![
                "antigravity:bbbb#gemini",
                "antigravity:aaaa#gemini",
                "antigravity:bbbb#third_party",
                // 未列出的按原相对顺序殿后：A·3P、A·G4、B·G4
                "antigravity:aaaa#third_party",
                "antigravity:aaaa#gemini4",
                "antigravity:bbbb#gemini4",
            ]
        );
    }

    /// text 样式：三池三段 `AGY·G 10% 2%` / `AGY·3P 0% 0%` / `AGY·G4 - 41%`；
    /// 多账号时名前带账号标签。
    #[test]
    fn text_segments_render_quota_groups_per_pool() {
        let t = theme();
        let m = Metrics::new(96);
        let segs = build_segments(
            &[grouped_row("antigravity:aaaa", Some("one@gmail.com"))],
            &t,
            10,
            StripStyle::Text,
            48,
            &m,
        );
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[0].spans[0].0, "AGY·G");
        assert_eq!(segs[0].spans[1].0, " 10%");
        assert_eq!(segs[0].spans[2].0, " 2%");
        assert_eq!(segs[1].spans[0].0, "AGY·3P");
        assert_eq!(segs[2].spans[0].0, "AGY·G4");
        assert_eq!(segs[2].spans[1].0, " -", "Gemini4 无 5h 窗 → 缺失划线");
        assert_eq!(segs[2].spans[2].0, " 41%");
        // 多账号 → 名前带账号标签
        let segs = build_segments(
            &[
                grouped_row(
                    "antigravity:aaaaaaaaaaaaaaaaaaaaaaaa",
                    Some("ye267@gmail.com"),
                ),
                grouped_row(
                    "antigravity:bbbbbbbbbbbbbbbbbbbbbbbb",
                    Some("sk010@gmail.com"),
                ),
            ],
            &t,
            10,
            StripStyle::Text,
            48,
            &m,
        );
        assert_eq!(segs.len(), 6);
        assert_eq!(segs[0].spans[0].0, "AGY·ye26·G");
        assert_eq!(segs[3].spans[0].0, "AGY·sk01·G");
    }

    /// 账号标签兜底链：邮箱 local part → 账号 id 前 4 位；非邮箱自定义名原样。
    #[test]
    fn account_tag_falls_back_to_id_prefix() {
        let mut r = ProviderSnapshot::new(ProviderId::Antigravity);
        r.row_key = "antigravity:983960aba4e3fcf0bd4b2221".into();
        assert_eq!(
            account_tag(&r, true).as_deref(),
            Some("9839"),
            "无 label → id 前 4 位"
        );
        r.account_label = Some("主号".into());
        assert_eq!(
            account_tag(&r, true).as_deref(),
            Some("主号"),
            "非邮箱名原样（≤4 字）"
        );
        r.account_label = Some("ye2670714515@gmail.com".into());
        assert_eq!(
            account_tag(&r, true).as_deref(),
            Some("ye26"),
            "邮箱 local part 截 4 字"
        );
        assert_eq!(account_tag(&r, false), None, "单账号不加标签");
        // 长自定义名截 4 字符
        r.account_label = Some("abcdefghijklmn".into());
        assert_eq!(account_tag(&r, true).as_deref(), Some("abcd"));
    }

    /// 条高不足 3 行 → 只画 2 行（5h/周优先，月进面板）。
    #[test]
    fn chips_rows_collapse_to_two_when_height_tight() {
        let t = theme();
        let m = Metrics::new(96);
        let mut s = ProviderSnapshot::new(ProviderId::Mimo);
        s.rolling = Some(UsageWindow::new_percent(10.0));
        s.weekly = Some(UsageWindow::new_percent(20.0));
        s.monthly = Some(UsageWindow::new_percent(65.0));
        // 40px 高（浮动条 96dpi 设计值）< 44 → 2 行
        let segs = build_segments(&[s], &t, 10, StripStyle::Chips, 40, &m);
        let chip = segs[0].chip.as_ref().unwrap();
        assert_eq!(chip.rows.len(), 2);
        assert_eq!(chip.rows[0].label, "5h:");
        assert_eq!(chip.rows[1].label, "周:");
        assert!(chip.rows.iter().all(|r| r.label != "月:"));
    }

    /// `rows_for_height` 纯函数边界：正好 3 行 / 差 1px → 2 / 极小保底 2 /
    /// 行高非法防御。
    #[test]
    fn rows_for_height_boundary() {
        let rh = 12;
        let pad = 4; // 3 行需 3*12 + 2*4 = 44
        assert_eq!(rows_for_height(44, rh, pad), 3); // 正好放得下
        assert_eq!(rows_for_height(43, rh, pad), 2); // 差 1px
        assert_eq!(rows_for_height(48, rh, pad), 3); // 充足
        assert_eq!(rows_for_height(8, rh, pad), 2); // 极小 → 保底 2 行
        assert_eq!(rows_for_height(1000, 0, pad), 2); // 行高非法 → 防御
    }

    /// 血条万分比计算与 clamp（0..=10000）。
    #[test]
    fn bar_frac_computes_and_clamps_basis_points() {
        assert_eq!(bar_frac(0.0), 0);
        assert_eq!(bar_frac(7.0), 700);
        assert_eq!(bar_frac(73.0), 7300);
        assert_eq!(bar_frac(100.0), 10_000);
        assert_eq!(bar_frac(-5.0), 0); // 负值钳 0
        assert_eq!(bar_frac(350.0), 10_000); // 越界钳满（100% 全填充）
    }

    /// tile 字形 = short_name 首字符（智谱 → '智' 原样）；边框随状态色。
    #[test]
    fn chips_tile_glyph_is_short_name_initial() {
        let t = theme();
        let m = Metrics::new(96);
        let mut mimo = ProviderSnapshot::new(ProviderId::Mimo);
        mimo.rolling = Some(UsageWindow::new_percent(10.0));
        let mut go = ProviderSnapshot::new(ProviderId::OpenCodeGo);
        go.weekly = Some(UsageWindow::new_percent(10.0));
        let mut zp = ProviderSnapshot::new(ProviderId::GlmZhipu);
        zp.monthly = Some(UsageWindow::new_percent(95.0));
        let segs = build_segments(&[mimo, go, zp], &t, 10, StripStyle::Chips, 48, &m);
        assert_eq!(segs[0].chip.as_ref().unwrap().tile.glyph, "M"); // MiMo
        assert_eq!(segs[1].chip.as_ref().unwrap().tile.glyph, "G"); // GO
        let zp_chip = segs[2].chip.as_ref().unwrap();
        assert_eq!(zp_chip.tile.glyph, "智"); // 智谱 → '智' 原样
        assert_eq!(zp_chip.tile.border, t.dot_low); // 95% → 红边
        assert_eq!(segs[2].dot, t.dot_low);
    }

    /// 窗口 + 余额并存 → 窗口盒之后跟**独立**的 ¥ 余额盒（绘制层以
    /// `CHIP_GAP` 纯间隙连接，不画 ` · `——目标图"余额独立成盒"）。
    #[test]
    fn chips_balance_is_its_own_boxed_segment() {
        let t = theme();
        let m = Metrics::new(96);
        let mut go = ProviderSnapshot::new(ProviderId::OpenCodeGo);
        go.rolling = Some(UsageWindow::new_percent(0.0));
        go.weekly = Some(UsageWindow::new_percent(2.0));
        go.monthly = Some(UsageWindow::new_percent(60.0));
        go.balance = Some(Money {
            amount: 18.80,
            unit: MoneyUnit::Cny,
        });
        let segs = build_segments(&[go], &t, 10, StripStyle::Chips, 48, &m);
        assert_eq!(segs.len(), 2); // 窗口盒 + 余额盒
        // 盒1：字母 tile + 三窗口血条行，金额不混入
        let win = segs[0].chip.as_ref().unwrap();
        assert_eq!(win.tile.glyph, "G");
        assert_eq!(win.rows.len(), 3);
        assert!(win.rows.iter().all(|r| !r.text.contains('¥')));
        assert!(win.rows.iter().any(|r| r.bar_frac.is_some()));
        // 盒2：¥ tile（COIN 蓝边）+ 单行 余额 + 金额
        let bal = segs[1].chip.as_ref().unwrap();
        assert_eq!(bal.tile.glyph, "¥");
        assert_eq!(bal.tile.border, theme::COIN);
        assert_eq!(segs[1].dot, theme::COIN);
        assert!(bal.single_row());
        let row = &bal.rows[0];
        assert_eq!(row.label, "余额");
        assert_eq!(row.label_color, t.fg_dim);
        assert_eq!(row.bar_frac, None);
        assert_eq!(row.text, "¥18.80");
        assert_eq!(row.text_color, t.fg);
        assert!(segs[1].spans.is_empty());
    }

    /// money-only（DeepSeek 类）：只有余额盒，不画空窗口盒。
    #[test]
    fn chips_money_only_has_only_coin_box() {
        let t = theme();
        let m = Metrics::new(96);
        let mut ds = ProviderSnapshot::new(ProviderId::DeepSeek);
        ds.balance = Some(Money {
            amount: 109.63,
            unit: MoneyUnit::Cny,
        });
        let segs = build_segments(&[ds], &t, 10, StripStyle::Chips, 48, &m);
        assert_eq!(segs.len(), 1);
        let chip = segs[0].chip.as_ref().unwrap();
        assert_eq!(chip.tile.glyph, "¥");
        assert_eq!(chip.tile.border, theme::COIN);
        assert!(chip.single_row());
        assert_eq!(chip.rows[0].text, "¥109.63");
        // 没有任何窗口行
        assert!(chip.rows.iter().all(|r| !r.label.contains("5h")));
    }

    /// 网关（金额 + 派生指标）：一个纯文本盒里「余额 / 今日 / 1M tok」三行，
    /// `panel_only` 的指标不上条；金额没取到时指标自己成段（不画占位 `--`）。
    /// magpie 品牌模块：同上游品牌的多个账号合并成**一个模块**（一个 tile +
    /// 每账号一行），模块带 `drag_key`（可单独拖拽换序 / 钉屏）；面板专属明细
    /// 不会生成"logo + 0 行"的空段。
    #[test]
    fn brand_rows_merge_into_one_module_per_upstream() {
        use crate::model::{Metric, UsageWindow};
        let t = theme();
        let m = Metrics::new(96);
        let mut q1 = ProviderSnapshot::new(ProviderId::Magpie);
        q1.brand = Some("qoder-cn".into());
        q1.row_key = "magpie:qoder-cn/1".into();
        q1.account_label = Some("166****5277".into());
        q1.balance = Some(Money {
            amount: 3092.0,
            unit: MoneyUnit::Credits,
        });
        q1.metrics = vec![Metric {
            label: "Total credits".into(),
            value: "1908 / 5000 credits".into(),
            tone: None,
            panel_only: true,
        }];
        let mut q2 = q1.clone();
        q2.row_key = "magpie:qoder-cn/2".into();
        q2.account_label = Some("190****8211".into());
        q2.balance = Some(Money {
            amount: 1900.0,
            unit: MoneyUnit::Credits,
        });
        let mut q3 = q2.clone();
        q3.row_key = "magpie:qoder-cn/3".into();
        q3.account_label = Some("133****0000".into());
        let mut cx = ProviderSnapshot::new(ProviderId::Magpie);
        cx.brand = Some("codex".into());
        cx.row_key = "magpie:codex/bolt@example.com".into();
        cx.account_label = Some("bolt@example.com".into());
        cx.rolling = Some(UsageWindow::new_percent(90.0));
        cx.metrics = vec![Metric {
            label: "5 hours".into(),
            value: "90%".into(),
            tone: None,
            panel_only: true,
        }];

        let segs = build_segments(
            &[q1.clone(), q2.clone(), cx],
            &t,
            10,
            StripStyle::Chips,
            48,
            &m,
        );
        assert_eq!(segs.len(), 2, "两个上游品牌 → 两个模块（同品牌两账号合并）");
        // Qoder 模块：一个 tile + 每账号一行余额。
        let q = segs[0].chip.as_ref().unwrap();
        assert_eq!(q.tile.glyph, "Q", "无资产 → 字母 tile = 品牌短名首字符");
        assert!(q.use_logo, "每个品牌模块各贴自己的标识（跨品牌不去重）");
        let labels: Vec<&str> = q.rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, vec!["166*·余额", "190*·余额"]);
        let texts: Vec<&str> = q.rows.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, vec!["3092 cr", "1900 cr"]);
        assert!(
            q.rows.iter().all(|r| r.bar_frac.is_none()),
            "余额式不画血条"
        );
        assert_eq!(segs[0].drag_key.as_deref(), Some("magpie#qoder-cn"));
        // Codex 模块：单账号不带账号标签，时间窗口照旧画血条。
        let c = segs[1].chip.as_ref().unwrap();
        assert_eq!(c.rows[0].label, "5h:");
        assert!(c.rows[0].bar_frac.is_some());
        assert_eq!(segs[1].drag_key.as_deref(), Some("magpie#codex"));
        assert!(
            segs.iter()
                .all(|s| !s.chip.as_ref().unwrap().rows.is_empty()),
            "没有空段"
        );

        // 三个账号、矮条只放得下两行 → 最后一行提示 `+N 账号`。
        let segs = build_segments(&[q1, q2, q3], &t, 10, StripStyle::Chips, 28, &m);
        let rows = &segs[0].chip.as_ref().unwrap().rows;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].text, "+1 账号");

        // text 样式：每账号一段，但共用模块键（拖任一段 = 整个品牌模块）。
        let mut q1 = ProviderSnapshot::new(ProviderId::Magpie);
        q1.brand = Some("qoder-cn".into());
        q1.row_key = "magpie:qoder-cn/1".into();
        q1.account_label = Some("166****5277".into());
        q1.balance = Some(Money {
            amount: 3092.0,
            unit: MoneyUnit::Credits,
        });
        let mut q2 = q1.clone();
        q2.row_key = "magpie:qoder-cn/2".into();
        q2.account_label = Some("190****8211".into());
        let segs = build_segments(&[q1, q2], &t, 10, StripStyle::Text, 48, &m);
        assert_eq!(segs.len(), 2);
        assert!(
            segs.iter()
                .all(|s| s.drag_key.as_deref() == Some("magpie#qoder-cn"))
        );
    }

    #[test]
    fn chips_gateway_shows_balance_plus_metrics_in_one_box() {
        use crate::model::Metric;
        let t = theme();
        let m = Metrics::new(96);
        let mut wb = ProviderSnapshot::new(ProviderId::WorkBuddy);
        wb.balance = Some(Money {
            amount: 47038.0,
            unit: MoneyUnit::Credits,
        });
        wb.metrics = vec![
            Metric {
                label: "账号池".into(),
                value: "10 / 10 健康".into(),
                tone: None,
                panel_only: true,
            },
            Metric {
                label: "今日".into(),
                value: "51.70 cr".into(),
                tone: None,
                panel_only: false,
            },
            Metric {
                label: "1M tok".into(),
                value: "2.51 cr".into(),
                tone: None,
                panel_only: false,
            },
            Metric {
                label: "今日 tok".into(),
                value: "20.6m".into(),
                tone: None,
                panel_only: true,
            },
        ];
        let segs = build_segments(&[wb.clone()], &t, 10, StripStyle::Chips, 48, &m);
        assert_eq!(segs.len(), 1, "只有一个纯文本盒");
        let chip = segs[0].chip.as_ref().unwrap();
        assert_eq!(chip.tile.glyph, "¥");
        assert!(chip.text_rows(), "多行纯文本盒（无血条轨道）");
        let labels: Vec<&str> = chip.rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, vec!["余额", "今日", "1M tok"], "panel_only 不上条");
        assert_eq!(chip.rows[0].text, "47038 cr");
        assert!(chip.rows.iter().all(|r| r.bar_frac.is_none()));

        // 矮条：行数受 max_rows 约束（余额 + 今日，1M 让给面板）
        let tight = build_segments(&[wb.clone()], &t, 10, StripStyle::Chips, 28, &m);
        assert_eq!(tight[0].chip.as_ref().unwrap().rows.len(), 2);

        // 余额缺失但指标在 → 指标自己成段（不消失、不画 `--`）
        let mut no_balance = wb;
        no_balance.balance = None;
        let segs = build_segments(&[no_balance], &t, 10, StripStyle::Chips, 48, &m);
        let chip = segs[0].chip.as_ref().unwrap();
        assert_eq!(chip.rows[0].label, "今日");
        assert!(chip.rows.iter().all(|r| r.text != "--"));
    }

    /// text 样式：网关行 = `WB 47038 cr · 今日 1.00 cr`（指标跟在金额后）。
    #[test]
    fn text_gateway_appends_metrics_after_balance() {
        use crate::model::Metric;
        let t = theme();
        let m = Metrics::new(96);
        let mut wb = ProviderSnapshot::new(ProviderId::WorkBuddy);
        wb.balance = Some(Money {
            amount: 47038.0,
            unit: MoneyUnit::Credits,
        });
        wb.metrics = vec![
            Metric {
                label: "今日".into(),
                value: "1.00 cr".into(),
                tone: None,
                panel_only: false,
            },
            Metric {
                label: "今日 tok".into(),
                value: "1m".into(),
                tone: None,
                panel_only: true,
            },
        ];
        let segs = build_segments(&[wb], &t, 10, StripStyle::Text, 48, &m);
        let spans: Vec<&str> = segs[0].spans.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(spans, vec!["WB", " 47038 cr", " · 今日 1.00 cr"]);
    }

    /// error 盒：灰边 `!` tile + 单行截断原因（`!` 由 tile 承载，不画 !短名）。
    #[test]
    fn chips_error_box_shows_bang_tile_with_reason() {
        let t = theme();
        let m = Metrics::new(96);
        let err = ProviderSnapshot::error(
            ProviderId::DeepSeek,
            "http",
            "连接额度服务超时（timeout after 20s）",
        );
        let segs = build_segments(&[err], &t, 10, StripStyle::Chips, 48, &m);
        assert_eq!(segs.len(), 1);
        let chip = segs[0].chip.as_ref().unwrap();
        assert_eq!(chip.tile.glyph, "!");
        assert_eq!(chip.tile.border, t.dot_off);
        assert_eq!(segs[0].dot, t.dot_off);
        assert!(chip.single_row());
        assert!(segs[0].spans.is_empty());
        let row = &chip.rows[0];
        assert_eq!(row.label, ""); // 无标签，整行只有原因
        assert_eq!(row.bar_frac, None);
        assert!(row.text.chars().count() <= MAX_STRIP_ERROR_CHARS);
        assert!(row.text.ends_with('…'));
        assert_eq!(row.text_color, t.fg_dim);
    }

    /// 占位盒（无数据无错误）：字母 tile（保留身份）+ 单行 `--`。
    #[test]
    fn chips_placeholder_keeps_tile_and_dash_box() {
        let t = theme();
        let m = Metrics::new(96);
        let ph = ProviderSnapshot::new(ProviderId::OpenCodeGo);
        let segs = build_segments(&[ph], &t, 10, StripStyle::Chips, 48, &m);
        assert_eq!(segs.len(), 1);
        let chip = segs[0].chip.as_ref().unwrap();
        assert_eq!(chip.tile.glyph, "G");
        assert_eq!(chip.tile.border, t.dot_off);
        assert_eq!(segs[0].dot, t.dot_off);
        assert!(chip.single_row());
        assert_eq!(chip.rows[0].text, "--");
        assert_eq!(chip.rows[0].text_color, t.fg_dim);
    }

    // ================= 更新时间（fetched_at → 本地 HH:MM） =================

    /// 本地时分换算（bias 西向分钟语义）：0 点 / 23:59 / +8 时区 / 半小时区。
    #[test]
    fn local_hm_core_converts_bias_to_local_hm() {
        // UTC 本体
        assert_eq!(local_hm_core(0, 0), "00:00");
        assert_eq!(local_hm_core(86_399, 0), "23:59");
        // 中国 bias=-480 → +8h
        assert_eq!(local_hm_core(0, -480), "08:00");
        // 印度 bias=-330 → +5:30（半小时区）
        assert_eq!(local_hm_core(0, -330), "05:30");
        assert_eq!(local_hm_core(1_800, -330), "06:00"); // 00:30 UTC + 5:30
    }

    /// 正 bias（西半球）：负秒 `rem_euclid` 回绕取模到前一日。
    #[test]
    fn local_hm_core_positive_bias_wraps_modulo_day() {
        // 00:00 UTC − 5h → 前日 19:00（bias=+300 是 Windows 西向语义 UTC-5）
        assert_eq!(local_hm_core(0, 300), "19:00");
        assert_eq!(local_hm_core(7_200, 300), "21:00"); // 02:00 − 5h
        assert_eq!(local_hm_core(54_000, 600), "05:00"); // 15:00 − 10h
    }

    /// 只取时分：跨多日 / 换日偏移不影响输出（恒为 `HH:MM` 五字符）。
    #[test]
    fn local_hm_core_only_hm_regardless_of_day_count() {
        // 100 天 + 3661s → 当日 01:01（多日整块被取模掉）
        assert_eq!(local_hm_core(86_400 * 100 + 3_661, 0), "01:01");
        // +8 跨日：21:00 UTC → 次日 05:00（换日不影响取时分）
        assert_eq!(local_hm_core(3_600 * 21, -480), "05:00");
        // 输出格式恒定
        assert_eq!(local_hm_core(7, -480).len(), 5);
    }

    /// Update time belongs to the quota value, independent of account metadata.
    #[test]
    fn panel_quota_keeps_own_update_time() {
        let mut s = ProviderSnapshot::new(ProviderId::Mimo);
        s.level = Some("标准".into());
        s.account_label = Some("a@x.com".into());
        s.monthly = Some(UsageWindow::new_percent(63.0));
        s.fetched_at = 1_000_000;
        let rows = super::super::graphite::rows(&[s], 10);
        assert_eq!(rows[0].level, "标准");
        assert_eq!(rows[0].account, "a@x.com");
        assert_eq!(
            rows[0].details[0].updated,
            format!("{} 更新", local_hm(1_000_000))
        );
    }

    /// fetched_at == 0 → 不加时间 span（容错）。
    #[test]
    fn panel_quota_omits_unknown_fetch_time() {
        let mut s = ProviderSnapshot::new(ProviderId::Mimo);
        s.monthly = Some(UsageWindow::new_percent(63.0));
        s.fetched_at = 0;
        let rows = super::super::graphite::rows(&[s], 10);
        assert!(rows[0].details[0].updated.is_empty());
    }

    #[test]
    fn segment_dot_color_follows_low_threshold() {
        let t = theme();
        let mut low = ProviderSnapshot::new(ProviderId::Mimo);
        low.weekly = Some(UsageWindow::new_percent(95.0)); // 剩 5% ≤ 10 → 红
        let mut mid = ProviderSnapshot::new(ProviderId::Claude);
        mid.weekly = Some(UsageWindow::new_percent(60.0));
        let segs = build_segments(&[low, mid], &t, 10, StripStyle::Text, 48, &Metrics::new(96));
        assert_eq!(segs[0].dot, t.dot_low);
        assert_eq!(segs[1].dot, t.dot_mid);
        // 段间分隔常量就是 ` · `
        assert_eq!(crate::strip::geometry::SEP_TEXT, " · ");
    }

    #[test]
    fn panel_block_lines_match_spec_example() {
        let mut s = ProviderSnapshot::new(ProviderId::Mimo);
        s.rolling = Some(UsageWindow::new_percent(0.0));
        s.weekly = Some(UsageWindow::new_percent(3.0));
        s.monthly = Some(UsageWindow::new_percent(63.0));
        s.balance = Some(Money {
            amount: 12.34,
            unit: MoneyUnit::Cny,
        });
        let rows = super::super::graphite::rows(&[s], 10);
        let values: Vec<_> = rows[0].details.iter().map(|d| d.value.as_str()).collect();
        assert_eq!(values, vec!["0%", "3%", "63%", "¥12.34"]);
    }

    #[test]
    fn panel_openocode_balance_with_use_balance_suffix() {
        let mut s = ProviderSnapshot::new(ProviderId::OpenCodeGo);
        s.balance = Some(Money {
            amount: 5.0,
            unit: MoneyUnit::Usd,
        });
        s.use_balance = true;
        let rows = super::super::graphite::rows(&[s], 10);
        assert_eq!(rows[0].details[0].value, "$5.00");
        assert_eq!(rows[0].details[0].reset, "超量扣余额");
    }

    #[test]
    fn panel_account_level_and_error_lines() {
        let mut s = ProviderSnapshot::new(ProviderId::Antigravity);
        let account = format!("ye267{}15@gmail.com", "x".repeat(20));
        s.account_label = Some(account.clone());
        s.level = Some("标准".into());
        s.weekly = Some(UsageWindow::new_percent(2.0));
        let message = "超长错误信息".repeat(20);
        let error = ProviderSnapshot::error(ProviderId::DeepSeek, "http", &message);
        let rows = super::super::graphite::rows(&[s, error], 10);
        assert_eq!(rows[0].account, account);
        assert_eq!(rows[0].level, "标准");
        assert_eq!(rows[1].details[0].value, message);
        assert!(rows[1].details[0].error);
    }

    #[test]
    fn panel_reset_countdown_uses_injected_now() {
        let now = 1_700_000_000i64;
        let mut s = ProviderSnapshot::new(ProviderId::Mimo);
        s.rolling = Some(UsageWindow {
            percent: Some(50.0),
            resets_at: Some(now + 7200),
            ..Default::default()
        });
        s.weekly = Some(UsageWindow {
            percent: Some(1.0),
            resets_at: Some(now + 999),
            reset_in_sec: Some(120.0),
            ..Default::default()
        });
        let rows = super::super::graphite::rows_at(&[s], 10, now);
        assert_eq!(rows[0].details[0].reset, "2h后重置");
        assert_eq!(rows[0].details[1].reset, "2m后重置");
    }

    #[test]
    fn slot_tags_match_spec_example() {
        assert_eq!(slot_tag(WindowSlot::Rolling), "5h");
        assert_eq!(slot_tag(WindowSlot::Weekly), "周");
        assert_eq!(slot_tag(WindowSlot::Monthly), "月");
    }

    /// 拖拽热区 = 整个 chip 模块的宽（不再只有 logo 方块）——
    /// 用户按住文字/血条也能拖；上下留边、且内容高度兜底为正。
    #[test]
    fn drag_hit_rect_covers_whole_chip_module() {
        let m = Metrics::new(96);
        let avail_h = 48;
        let r = drag_hit_rect(true, 100, 180, avail_h, &m);
        assert_eq!(
            (r.left, r.right),
            (100, 280),
            "横向覆盖整个模块（含标签/血条/数值）"
        );
        assert_eq!(r.top, m.st(2));
        assert_eq!(r.bottom, (avail_h - m.st(2)).max(r.top + 1));
        assert!(r.bottom > r.top, "高度必须为正，否则命中测试恒失败");
        // 极窄条：仍保底 1px 高
        let tight = drag_hit_rect(true, 0, 40, 3, &m);
        assert!(tight.bottom > tight.top);
        // text 段只裹色点（旧行为不变）
        let t = drag_hit_rect(false, 50, 120, avail_h, &m);
        assert_eq!((t.left, t.right), (50, 50 + m.st(DOT).max(m.sc(16))));
    }
}
