//! Graphite list presentation. Data remains projected by the existing account and
//! DisplayMode filters; timestamps always come from the individual snapshot.
use windows::Win32::Foundation::{COLORREF, POINT, RECT};
use windows::Win32::Graphics::Gdi::*;

use super::{geometry::Metrics, layout::local_hm, logos, paint};
use crate::model::{ProviderId, ProviderSnapshot};
use crate::theme::{self, Theme};

pub const PAD: i32 = 18;
pub const WIDTH: i32 = 460;
pub const MAX_HEIGHT: i32 = 560;
pub const HEADER: i32 = 72;
pub const FOOTER: i32 = 52;
pub const DETAIL_LINE: i32 = 20;
pub const DIM: u32 = theme::rgb(0xA8, 0xB2, 0xBF);

#[derive(Debug)]
pub struct Detail {
    pub label: String,
    pub value: String,
    pub updated: String,
    pub reset: String,
    pub progress: Option<u32>,
    pub color: u32,
    pub error: bool,
    /// 标签列按**内容实测**宽度排（不套固定 42 DIP）：网关的逐账号明细里标签
    /// 就是账号名（`193****3905`），固定列会把名字截成 `193**…`。
    /// 数值列随之拿到剩余宽度。默认 false = 原固定列（窗口/余额行不变）。
    pub flex: bool,
}

#[derive(Debug)]
pub struct Row {
    pub provider: ProviderId,
    /// 上游品牌（magpie 行）：面板据此选 logo 与展示名；`None` = 用 `provider`。
    pub brand: Option<String>,
    pub account: String,
    pub level: String,
    pub details: Vec<Detail>,
}

pub fn rows(snapshots: &[ProviderSnapshot], threshold: u8) -> Vec<Row> {
    rows_at(snapshots, threshold, crate::model::now_sec() as i64)
}

pub fn rows_at(snapshots: &[ProviderSnapshot], threshold: u8, now: i64) -> Vec<Row> {
    let t = theme::detect();
    snapshots
        .iter()
        .flat_map(|snapshot| panel_rows(snapshot, &t, threshold, now))
        .collect()
}

/// 单个快照 → 面板行（Antigravity 分组数据**逐池一行**，`level` 行 = 池名；
/// 余额 / 错误详情跟首行；无分组 = 原单行）。
fn panel_rows(snapshot: &ProviderSnapshot, t: &Theme, threshold: u8, now: i64) -> Vec<Row> {
    let updated = if snapshot.fetched_at == 0 {
        String::new()
    } else {
        format!("{} 更新", local_hm(snapshot.fetched_at))
    };
    // 分组池：每池一行；池窗口 + （首行）余额/错误。
    if !snapshot.groups.is_empty() {
        return snapshot
            .groups
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let mut details = window_details(
                    g.rolling.as_ref(),
                    g.weekly.as_ref(),
                    g.monthly.as_ref(),
                    &updated,
                    t,
                    threshold,
                    now,
                );
                if i == 0 {
                    if let Some(balance) = snapshot.balance {
                        details.push(Detail {
                            label: "余额".into(),
                            value: balance.format(),
                            updated: updated.clone(),
                            reset: if snapshot.use_balance {
                                "超量扣余额".into()
                            } else {
                                String::new()
                            },
                            progress: None,
                            color: t.dot_off,
                            error: false,
                            flex: false,
                        });
                    }
                    if snapshot.error.is_some() {
                        details.push(Detail {
                            label: "!".into(),
                            value: snapshot
                                .message
                                .clone()
                                .unwrap_or_else(|| "额度暂不可用".into()),
                            updated: String::new(),
                            reset: String::new(),
                            progress: None,
                            color: t.dot_low,
                            error: true,
                            flex: false,
                        });
                    }
                }
                if details.is_empty() {
                    details.push(Detail {
                        label: "额度".into(),
                        value: "--".into(),
                        updated: String::new(),
                        reset: "等待获取额度".into(),
                        progress: None,
                        color: t.dot_off,
                        error: false,
                        flex: false,
                    });
                }
                Row {
                    provider: snapshot.provider,
                    brand: snapshot.brand.clone(),
                    account: snapshot.account_label.clone().unwrap_or_default(),
                    level: g.label.clone(),
                    details,
                }
            })
            .collect();
    }

    // 无分组：原单行（三窗口 + 余额 + 错误）。
    let mut details = window_details(
        snapshot.rolling.as_ref(),
        snapshot.weekly.as_ref(),
        snapshot.monthly.as_ref(),
        &updated,
        t,
        threshold,
        now,
    );
    if let Some(balance) = snapshot.balance {
        details.push(Detail {
            label: "余额".into(),
            value: balance.format(),
            updated: updated.clone(),
            reset: if snapshot.use_balance {
                "超量扣余额".into()
            } else {
                String::new()
            },
            progress: None,
            color: t.dot_off,
            error: false,
            flex: false,
        });
    }
    // 派生指标（网关：今日消耗 / 每兆 token 积分）：无进度条、无重置倒计时。
    for metric in &snapshot.metrics {
        details.push(Detail {
            label: metric.label.clone(),
            value: metric.value.clone(),
            // 更新时刻只在首行（余额）出现一次：每行重复「22:22 更新」纯噪音。
            updated: String::new(),
            reset: String::new(),
            progress: None,
            color: if metric.tone.as_deref() == Some("warn") {
                t.dot_low
            } else {
                t.dot_off
            },
            error: false,
            // 标签 = 上游指标名（`1M tok` / `账号池`），固定 42 DIP 会截断。
            flex: true,
        });
    }
    // 逐账号明细（网关上游池）：每个账号一行，名称在左、余额+今日在右。
    for sub in &snapshot.sub_rows {
        let mut value = sub.balance.clone();
        if !sub.today.is_empty() {
            if value.is_empty() {
                value = format!("今日 {}", sub.today);
            } else {
                value.push_str(&format!(" · 今日 {}", sub.today));
            }
        }
        if value.is_empty() {
            value = "--".into();
        }
        details.push(Detail {
            label: sub.name.clone(),
            value,
            updated: String::new(),
            reset: sub.state.clone(),
            progress: None,
            color: if sub.warn { t.dot_low } else { t.dot_off },
            error: false,
            // 标签 = 账号名，套 42 DIP 固定列会被截成 `193**…`。
            flex: true,
        });
    }
    if snapshot.error.is_some() {
        details.push(Detail {
            label: "!".into(),
            value: snapshot
                .message
                .clone()
                .or_else(|| snapshot.error.clone())
                .unwrap_or_else(|| "额度暂不可用".into()),
            updated: String::new(),
            reset: String::new(),
            progress: None,
            color: t.dot_low,
            error: true,
            flex: false,
        });
    }
    if details.is_empty() {
        details.push(Detail {
            label: "额度".into(),
            value: "--".into(),
            updated: String::new(),
            reset: "等待获取额度".into(),
            progress: None,
            color: t.dot_off,
            error: false,
            flex: false,
        });
    }
    vec![Row {
        provider: snapshot.provider,
        brand: snapshot.brand.clone(),
        account: snapshot.account_label.clone().unwrap_or_default(),
        level: snapshot.level.clone().unwrap_or_default(),
        details,
    }]
}

/// 三窗口 → Detail 列表（缺窗口跳过，绝不造 0）。
fn window_details(
    rolling: Option<&crate::model::UsageWindow>,
    weekly: Option<&crate::model::UsageWindow>,
    monthly: Option<&crate::model::UsageWindow>,
    updated: &str,
    t: &Theme,
    threshold: u8,
    now: i64,
) -> Vec<Detail> {
    let mut details = Vec::new();
    for (label, window) in [("5小时", rolling), ("周", weekly), ("月", monthly)] {
        let Some(window) = window else {
            continue;
        };
        let pct = window.pct();
        let remaining = window
            .reset_in_sec
            .map(|s| s.max(0.0) as i64)
            .or_else(|| window.resets_at.map(|at| (at - now).max(0)));
        details.push(Detail {
            label: label.into(),
            value: pct
                .map(|p| format!("{p:.0}%"))
                .unwrap_or_else(|| "--".into()),
            updated: updated.to_string(),
            reset: remaining
                .map(|s| format!("{}后重置", paint::format_reset(s)))
                .unwrap_or_default(),
            progress: pct.map(|p| (p.clamp(0.0, 100.0) * 100.0).round() as u32),
            color: theme::level_color(t, pct, threshold),
            error: false,
            flex: false,
        });
    }
    details
}

pub fn detail_height(detail: &Detail, m: &Metrics) -> i32 {
    m.st(DETAIL_LINE + if detail.progress.is_some() { 8 } else { 0 } + 4)
}

fn inline_context(detail: &Detail) -> String {
    match (detail.updated.is_empty(), detail.reset.is_empty()) {
        (false, false) => format!("{} · {}", detail.updated, detail.reset),
        (false, true) => detail.updated.clone(),
        (true, false) => detail.reset.clone(),
        (true, true) => String::new(),
    }
}

pub fn row_height(row: &Row, m: &Metrics, narrow: bool) -> i32 {
    let identity = m.st(24
        + if row.account.is_empty() { 0 } else { 18 }
        + if row.level.is_empty() { 0 } else { 18 });
    let details: i32 = row.details.iter().map(|d| detail_height(d, m)).sum();
    m.st(20)
        + if narrow {
            identity + m.st(8) + details
        } else {
            identity.max(details)
        }
}

pub fn body_height(rows: &[Row], m: &Metrics, narrow: bool) -> i32 {
    if rows.is_empty() {
        m.st(72)
    } else {
        rows.iter().map(|r| row_height(r, m, narrow)).sum()
    }
}

pub fn narrow(width: i32, m: &Metrics) -> bool {
    width < m.st(400)
}

/// Squircle corners with a 24-DIP extent. The region also clips window hit testing.
pub fn corner_points(w: i32, h: i32, radius: i32) -> Vec<POINT> {
    let r = radius.min(w / 2).min(h / 2).max(1) as f64;
    let mut points = Vec::with_capacity(100);
    for (cx, cy, start) in [
        (w as f64 - r, r, -90.0_f64),
        (w as f64 - r, h as f64 - r, 0.0),
        (r, h as f64 - r, 90.0),
        (r, r, 180.0),
    ] {
        for i in 0..=24 {
            let a = (start + f64::from(i) * 90.0 / 24.0).to_radians();
            let c = a.cos();
            let s = a.sin();
            points.push(POINT {
                x: (cx + r * c.signum() * c.abs().sqrt()).round() as i32,
                y: (cy + r * s.signum() * s.abs().sqrt()).round() as i32,
            });
        }
    }
    points
}

pub fn region(w: i32, h: i32, radius: i32) -> HRGN {
    unsafe { CreatePolygonRgn(&corner_points(w, h, radius), WINDING) }
}

pub fn fill(dc: HDC, rect: RECT, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(COLORREF(color));
        let _ = FillRect(dc, &rect, brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

pub fn text(dc: HDC, font: i64, rect: RECT, value: &str, color: u32, right: bool) {
    unsafe {
        let old = SelectObject(dc, HGDIOBJ(font as _));
        let _ = SetBkMode(dc, TRANSPARENT);
        let _ = SetTextColor(dc, COLORREF(color));
        let mut buffer: Vec<u16> = value.encode_utf16().collect();
        let mut rect = rect;
        let _ = DrawTextW(
            dc,
            &mut buffer,
            &mut rect,
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | if right { DT_RIGHT } else { DT_LEFT },
        );
        SelectObject(dc, old);
    }
}

pub fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

#[allow(dead_code)] // 按 provider 画图的入口（面板走 logo_key）
pub fn logo(dc: HDC, provider: ProviderId, x: i32, y: i32, size: i32) {
    logo_key(dc, provider.as_str(), x, y, size);
}

/// 同 [`logo`]，按字符串键（magpie 行用它贴上游品牌的图标）。
pub fn logo_key(dc: HDC, key: &str, x: i32, y: i32, size: i32) {
    let Some(bitmap) = logos::logo_bitmap_key(key, size as u32) else {
        return;
    };
    unsafe {
        let src = CreateCompatibleDC(dc);
        let old = SelectObject(src, HGDIOBJ(bitmap.0));
        let _ = AlphaBlend(
            dc,
            x,
            y,
            size,
            size,
            src,
            0,
            0,
            size,
            size,
            BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            },
        );
        SelectObject(src, old);
        let _ = DeleteDC(src);
    }
}

pub fn paint_row(
    dc: HDC,
    row: &Row,
    m: &Metrics,
    width: i32,
    top: i32,
    fonts: (i64, i64, i64),
    t: &Theme,
) {
    let pad = m.st(PAD);
    let line = m.st(DETAIL_LINE);
    let is_narrow = narrow(width, m);
    let identity_w = if is_narrow {
        width - pad * 2
    } else {
        m.st(142)
    };
    let y = top + m.st(10);
    let icon = m.sc(24);
    if let Some(key) = logos::brand_logo_key(row.provider, row.brand.as_deref()) {
        logo_key(dc, key, pad, y, icon);
    }
    let name_x = pad + icon + m.st(8);
    let name: String = match row.brand.as_deref() {
        // magpie 行：展示上游供应商名（`ChatGPT` / `Qoder CN` / `MiniMax Code`）。
        Some(brand) => crate::providers::magpie::brand_display(brand, None),
        None => match row.provider {
            ProviderId::Codex => "ChatGPT".into(),
            ProviderId::Mimo => "MiMo".into(),
            ProviderId::MimoSg => "MiMo 新加坡".into(),
            ProviderId::Antigravity => "Antigravity".into(),
            ProviderId::StepFun => "StepFun".into(),
            _ => row.provider.display_name().into(),
        },
    };
    text(
        dc,
        fonts.0,
        rect(name_x, y, identity_w - icon - m.st(8), line),
        &name,
        t.fg,
        false,
    );
    let mut identity_h = m.st(24);
    for value in [&row.account, &row.level] {
        if !value.is_empty() {
            text(
                dc,
                fonts.2,
                rect(
                    name_x,
                    y + identity_h,
                    identity_w - icon - m.st(8),
                    m.st(20),
                ),
                value,
                DIM,
                false,
            );
            identity_h += m.st(18);
        }
    }
    let x = if is_narrow {
        pad
    } else {
        pad + identity_w + m.st(14)
    };
    let w = width - pad - x;
    let mut dy = if is_narrow {
        y + identity_h + m.st(8)
    } else {
        y
    };
    // flex 行（网关指标 / 逐账号明细）共用**同一列宽**：各行标签长度不同，
    // 逐行测宽会让数值列左缘参差；取该行所有 flex 标签的最大实测宽。
    let flex_label_w = {
        let old = unsafe { SelectObject(dc, HGDIOBJ(fonts.2 as _)) };
        let widest = row
            .details
            .iter()
            .filter(|d| d.flex)
            .map(|d| paint::text_size(dc, &d.label).0)
            .max()
            .unwrap_or(0);
        unsafe {
            SelectObject(dc, old);
        }
        (widest + m.st(10)).min(w / 2).max(m.st(42))
    };
    for detail in &row.details {
        // 固定列（窗口/余额行，42/76 DIP）保证同类行纵向对齐；flex 行（网关的
        // 指标与逐账号明细）标签是账号名/指标名，按实测宽度给列。
        let (label_w, value_w) = if detail.flex {
            (flex_label_w, (w - flex_label_w).max(0))
        } else if detail.error {
            (m.st(42), w - m.st(42))
        } else {
            (m.st(42), m.st(76).min(w - m.st(42)))
        };
        text(
            dc,
            fonts.2,
            rect(x, dy, label_w, line),
            &detail.label,
            t.fg,
            false,
        );
        text(
            dc,
            fonts.1,
            rect(x + label_w, dy, value_w, line),
            &detail.value,
            if detail.error { t.dot_low } else { t.fg },
            false,
        );
        let context = inline_context(detail);
        if !context.is_empty() {
            // Timestamp is placed directly after the measured amount, not after the provider name.
            let old = unsafe { SelectObject(dc, HGDIOBJ(fonts.1 as _)) };
            let used = paint::text_size(dc, &detail.value).0.min(value_w);
            unsafe {
                SelectObject(dc, old);
            }
            let tx = x + label_w + used + m.st(8);
            text(
                dc,
                fonts.2,
                rect(tx, dy, (x + w - tx).max(0), line),
                &context,
                DIM,
                false,
            );
        }
        if let Some(progress) = detail.progress {
            paint::draw_bar(
                dc,
                x,
                dy + line + m.st(4),
                w,
                m.sc(4),
                t.panel_border,
                Some(progress),
                detail.color,
            );
        }
        dy += detail_height(detail, m);
    }
    let bottom = top + row_height(row, m, is_narrow) - 1;
    fill(dc, rect(pad, bottom, width - pad * 2, 1), t.panel_border);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Money, MoneyUnit, UsageWindow};
    #[test]
    fn each_account_keeps_its_fetch_time_and_missing_is_not_zero() {
        let mut first = ProviderSnapshot::new(ProviderId::Codex);
        first.fetched_at = 1_700_000_000;
        first.rolling = Some(UsageWindow::new_percent(0.0));
        first.weekly = Some(UsageWindow::default());
        let mut second = first.clone();
        second.fetched_at += 60;
        let result = rows(&[first, second], 10);
        assert_eq!(result[0].details[0].value, "0%");
        assert_eq!(result[0].details[0].progress, Some(0));
        assert_eq!(result[0].details[1].value, "--");
        assert_eq!(result[0].details[1].progress, None);
        assert_ne!(result[0].details[0].updated, result[1].details[0].updated);
    }
    #[test]
    fn projected_balance_and_error_rows_remain_visible() {
        let mut raw = ProviderSnapshot::new(ProviderId::Mimo);
        raw.monthly = Some(UsageWindow::new_percent(90.0));
        raw.balance = Some(Money {
            amount: 12.34,
            unit: MoneyUnit::Cny,
        });
        let balance = crate::config::DisplayMode::Balance.project(raw);
        let error = ProviderSnapshot::error(ProviderId::Claude, "expired", "请重新登录");
        let result = rows(&[balance, error], 10);
        assert_eq!(result[0].details.len(), 1);
        assert_eq!(result[0].details[0].value, "¥12.34");
        assert!(result[1].details[0].error);
        assert!(logos::logo_bytes(result[1].provider).is_some());
    }
    #[test]
    fn antigravity_groups_expand_into_one_panel_row_per_pool() {
        use crate::model::QuotaGroup;
        let mut s = ProviderSnapshot::new(ProviderId::Antigravity);
        s.account_label = Some("ye267@gmail.com".into());
        s.balance = Some(Money {
            amount: 888.0,
            unit: MoneyUnit::Credits,
        });
        s.fetched_at = 1_700_000_000;
        s.groups = vec![
            QuotaGroup {
                id: "gemini".into(),
                label: "Gemini 模型".into(),
                rolling: Some(UsageWindow::new_percent(10.0)),
                weekly: Some(UsageWindow::new_percent(2.0)),
                monthly: None,
            },
            QuotaGroup {
                id: "gemini4".into(),
                label: "Gemini4 模型".into(),
                rolling: None,
                weekly: Some(UsageWindow::new_percent(41.0)),
                monthly: None,
            },
        ];
        let result = rows(&[s], 10);
        assert_eq!(result.len(), 2, "两池两行");
        // 行标识：账号 = 邮箱，level 行 = 池名
        assert_eq!(result[0].account, "ye267@gmail.com");
        assert_eq!(result[0].level, "Gemini 模型");
        assert_eq!(result[1].level, "Gemini4 模型");
        // 各池自己的窗口；Gemini4 只有周
        let v0: Vec<&str> = result[0].details.iter().map(|d| d.value.as_str()).collect();
        assert_eq!(v0, vec!["10%", "2%", "888 cr"], "首行带余额");
        let v1: Vec<&str> = result[1].details.iter().map(|d| d.value.as_str()).collect();
        assert_eq!(v1, vec!["41%"], "次行无余额（跟首行）");
    }
    #[test]
    fn corners_and_layout_scale_without_clipping() {
        for dpi in [96, 120, 144, 192] {
            let m = Metrics::with_text_pct(dpi, 100);
            let w = m.st(520);
            let h = m.st(400);
            let points = corner_points(w, h, m.sc(24));
            assert!(
                points
                    .iter()
                    .all(|p| p.x >= 0 && p.x <= w && p.y >= 0 && p.y <= h)
            );
            assert!(!points.iter().any(|p| p.x == 0 && p.y == 0));
            let rows = rows(&[ProviderSnapshot::new(ProviderId::Mimo)], 10);
            assert!(body_height(&rows, &m, true) >= body_height(&rows, &m, false));
        }
    }
}
