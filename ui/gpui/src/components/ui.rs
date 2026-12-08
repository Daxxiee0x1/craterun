use craterun_core::{DefaultMode, Locale, TrustLevel};
use craterun_i18n::tr;
use gpui::{
    App, ClickEvent, CursorStyle, Div, ElementId, FontWeight, SharedString, Stateful, Window, div,
    prelude::*, px,
};

use crate::assets::icon_svg;
use crate::theme::{Palette, TypeScale};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastTone {
    Neutral,
    Trusted,
    Warning,
    Error,
}

#[derive(Debug, Clone)]
pub struct ToastNotice {
    pub id: u64,
    pub message: String,
    pub detail: Option<String>,
    pub tone: ToastTone,
}

/// Primary elevated card surface for workspace panels and settings sections.
pub fn surface_card(pal: Palette) -> Div {
    div()
        .rounded(px(8.0))
        .border_1()
        .border_color(pal.divider)
        .bg(pal.surface)
        .flex()
        .flex_col()
}

/// Recessed concentric sub-card nested inside a `surface_card`.
pub fn inset_card(pal: Palette) -> Div {
    div()
        .rounded(px(6.0))
        .border_1()
        .border_color(pal.divider)
        .bg(pal.bg)
        .flex()
        .flex_col()
}

/// Semantic notice card with non-shrinking icon and wrapped body text.
pub fn notice_card(
    tone: ToastTone,
    icon: &'static str,
    title: Option<SharedString>,
    body: SharedString,
    pal: Palette,
    ty: TypeScale,
) -> Div {
    let (fg, bg, border) = match tone {
        ToastTone::Neutral => (pal.text_secondary, pal.bg, pal.divider),
        ToastTone::Trusted => (pal.trusted, pal.trusted_bg, pal.trusted_border),
        ToastTone::Warning => (pal.warning, pal.warning_bg, pal.warning_border),
        ToastTone::Error => (pal.error, pal.error_bg, pal.error_border),
    };
    let mut text_col = div().flex_1().min_w_0().flex().flex_col().gap_1();
    if let Some(heading) = title {
        text_col = text_col.child(
            div()
                .text_size(px(ty.meta))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .child(heading),
        );
    }
    text_col = text_col.child(div().text_size(px(ty.meta)).text_color(fg).child(body));

    div()
        .w_full()
        .p_3()
        .rounded(px(6.0))
        .border_1()
        .border_color(border)
        .bg(bg)
        .flex()
        .items_start()
        .gap_2()
        .child(
            div()
                .flex_shrink_0()
                .pt(px(2.0))
                .child(icon_svg(icon, 15.0, fg)),
        )
        .child(text_col)
}

/// Fixed-shape TrustBadge pairing pictogram + localized text label (UX-09, UX-10, UX-18).
pub fn trust_badge(
    level: TrustLevel,
    needs_reconfirm: bool,
    locale: Locale,
    pal: Palette,
    ty: TypeScale,
) -> Div {
    let (icon, label_key, fg, bg, border) = match level {
        TrustLevel::Trusted => (
            "icons/trusted.svg",
            "trust.trusted",
            pal.trusted,
            pal.trusted_bg,
            pal.trusted_border,
        ),
        TrustLevel::Untrusted => (
            "icons/untrusted.svg",
            "trust.untrusted",
            pal.warning,
            pal.warning_bg,
            pal.warning_border,
        ),
        TrustLevel::Blocked => (
            "icons/blocked.svg",
            "trust.blocked",
            pal.error,
            pal.error_bg,
            pal.error_border,
        ),
    };

    let mut row = div().flex().items_center().gap_1().flex_wrap().child(
        div()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .py(px(3.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_color(fg)
            .text_size(px(ty.meta))
            .font_weight(FontWeight::MEDIUM)
            .child(icon_svg(icon, 14.0, fg))
            .child(tr(locale, label_key)),
    );

    if needs_reconfirm {
        row = row.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(pal.warning_border)
                .bg(pal.warning_bg)
                .text_color(pal.warning)
                .text_size(px(ty.meta))
                .font_weight(FontWeight::MEDIUM)
                .child(icon_svg("icons/untrusted.svg", 14.0, pal.warning))
                .child(tr(locale, "trust.needs_reconfirm")),
        );
    }
    row
}

/// IsolationBadge always pairs with TrustBadge in project headers (UX-08).
pub fn isolation_badge(
    mode: DefaultMode,
    engine_note: Option<&str>,
    locale: Locale,
    pal: Palette,
    ty: TypeScale,
) -> Div {
    let (icon, label, fg, bg, border) = match mode {
        DefaultMode::Sandbox => {
            let base = tr(locale, "isolation.sandbox");
            let text = match engine_note {
                Some(eng) if !eng.is_empty() => format!("{base} ({eng})"),
                _ => format!("{base} · {}", tr(locale, "isolation.network_off")),
            };
            (
                "icons/sandbox.svg",
                text,
                pal.sandbox,
                pal.sandbox_bg,
                pal.sandbox_border,
            )
        }
        DefaultMode::Host => (
            "icons/trusted.svg",
            tr(locale, "isolation.host").to_string(),
            pal.trusted,
            pal.trusted_bg,
            pal.trusted_border,
        ),
        DefaultMode::ReadOnly => (
            "icons/info.svg",
            tr(locale, "isolation.readonly").to_string(),
            pal.text_secondary,
            pal.surface_hover,
            pal.divider,
        ),
    };

    div()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py(px(3.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .text_size(px(ty.meta))
        .font_weight(FontWeight::MEDIUM)
        .child(icon_svg(icon, 14.0, fg))
        .child(label)
}

/// Circular Play/Stop transport control (CrateRun's single fully rounded identity motif, UX-04).
pub fn play_stop_button(
    id: impl Into<ElementId>,
    running: bool,
    disabled: bool,
    size_px: f32,
    pal: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let bg = if disabled {
        pal.surface_hover
    } else if running {
        pal.error
    } else {
        pal.btn_primary_bg
    };
    let fg = if disabled {
        pal.text_muted
    } else if running {
        pal.bg
    } else {
        pal.btn_primary_text
    };
    let glyph = if running {
        "icons/stop.svg"
    } else {
        "icons/play.svg"
    };

    let mut btn = div()
        .id(id)
        .size(px(size_px))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(bg)
        .border_1()
        .border_color(if disabled { pal.divider } else { bg })
        .child(icon_svg(glyph, (size_px * 0.44).round(), fg));

    if disabled {
        btn = btn.cursor(CursorStyle::OperationNotAllowed).opacity(0.5);
    } else {
        btn = btn
            .cursor_pointer()
            .hover(move |s| s.opacity(0.88))
            .on_click(on_click);
    }
    btn
}

pub fn primary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    disabled: bool,
    pal: Palette,
    ty: TypeScale,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut el = div()
        .id(id)
        .min_h(px(40.0))
        .min_w(px(128.0))
        .px_4()
        .rounded(px(8.0))
        .flex()
        .items_center()
        .justify_center()
        .gap_2()
        .bg(if disabled {
            pal.surface_hover
        } else {
            pal.btn_primary_bg
        })
        .text_color(if disabled {
            pal.text_muted
        } else {
            pal.btn_primary_text
        })
        .text_size(px(ty.body))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.into());

    if disabled {
        el = el.cursor(CursorStyle::OperationNotAllowed).opacity(0.55);
    } else {
        el = el
            .cursor_pointer()
            .hover(|s| s.opacity(0.9))
            .on_click(on_click);
    }
    el
}

pub fn secondary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    compact: bool,
    pal: Palette,
    ty: TypeScale,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .min_h(px(if compact { 32.0 } else { 40.0 }))
        .px(px(if compact { 10.0 } else { 14.0 }))
        .rounded(px(if compact { 6.0 } else { 8.0 }))
        .flex()
        .items_center()
        .justify_center()
        .gap_1()
        .border_1()
        .border_color(if active {
            pal.text_primary
        } else {
            pal.border_control
        })
        .bg(if active {
            pal.surface_hover
        } else {
            pal.surface
        })
        .text_color(pal.text_primary)
        .text_size(px(if compact { ty.meta } else { ty.body }))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .cursor_pointer()
        .hover(move |s| s.bg(pal.surface_hover).border_color(pal.text_secondary))
        .on_click(on_click)
        .child(label.into())
}

pub fn compact_icon_button(
    id: impl Into<ElementId>,
    icon: &'static str,
    label: impl Into<SharedString>,
    pal: Palette,
    ty: TypeScale,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .min_w_0()
        .min_h(px(32.0))
        .px(px(10.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .gap_2()
        .border_1()
        .border_color(pal.border_control)
        .bg(pal.surface)
        .text_color(pal.text_primary)
        .text_size(px(ty.meta))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(move |s| s.bg(pal.surface_hover).border_color(pal.text_secondary))
        .on_click(on_click)
        .child(icon_svg(icon, 14.0, pal.text_secondary))
        .child(label.into())
}

pub fn danger_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    compact: bool,
    pal: Palette,
    ty: TypeScale,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .min_h(px(if compact { 32.0 } else { 40.0 }))
        .px(px(if compact { 10.0 } else { 14.0 }))
        .rounded(px(if compact { 6.0 } else { 8.0 }))
        .flex()
        .items_center()
        .justify_center()
        .gap_1()
        .border_1()
        .border_color(pal.error_border)
        .bg(pal.error_bg)
        .text_color(pal.error)
        .text_size(px(if compact { ty.meta } else { ty.body }))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(move |s| s.border_color(pal.error))
        .on_click(on_click)
        .child(label.into())
}

pub fn skeleton_rows(label: &str, count: usize, pal: Palette, ty: TypeScale) -> Div {
    let mut list = div()
        .rounded(px(8.0))
        .border_1()
        .border_color(pal.divider)
        .bg(pal.surface)
        .flex()
        .flex_col()
        .child(
            div()
                .px_4()
                .py_3()
                .border_b_1()
                .border_color(pal.divider)
                .text_size(px(ty.meta))
                .text_color(pal.text_secondary)
                .child(label.to_string()),
        );

    for i in 0..count {
        let w_primary = if i % 2 == 0 { 180.0 } else { 220.0 };
        list = list.child(
            div()
                .px_4()
                .py_3()
                .border_b_1()
                .border_color(pal.divider)
                .flex()
                .items_center()
                .justify_between()
                .gap_4()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .h(px(14.0))
                                .w(px(w_primary))
                                .rounded(px(4.0))
                                .bg(pal.surface_hover),
                        )
                        .child(
                            div()
                                .h(px(10.0))
                                .w(px(260.0))
                                .rounded(px(4.0))
                                .bg(pal.divider),
                        ),
                )
                .child(div().size(px(32.0)).rounded_full().bg(pal.surface_hover)),
        );
    }
    list
}
