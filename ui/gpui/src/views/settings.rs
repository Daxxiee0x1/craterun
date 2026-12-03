use craterun_core::Locale;
use craterun_i18n::tr;
use gpui::{Context, Div, FontWeight, Stateful, div, prelude::*, px};

use crate::app_state::{ConfirmAction, CrateRunApp, ModalKind};
use crate::assets::icon_svg;
use crate::components::ui::{danger_button, secondary_button, surface_card};
use crate::theme::{Palette, TextScale, ThemeMode, TypeScale};

pub fn render_settings(
    app: &CrateRunApp,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Stateful<Div> {
    let loc = app.locale;

    let mut scroll = div()
        .id("settings-scroll")
        .size_full()
        .overflow_y_scroll()
        .p_6()
        .flex()
        .flex_col()
        .gap_5();

    scroll = scroll.child(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(px(ty.title))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.text_primary)
                    .child(tr(loc, "settings.title")),
            )
            .child(
                div()
                    .text_size(px(ty.body))
                    .text_color(pal.text_secondary)
                    .child(tr(loc, "settings.subtitle")),
            ),
    );

    // Section 1: Appearance & Accessibility
    scroll = scroll.child(
        surface_card(pal)
            .max_w(px(860.0))
            .child(
                div()
                    .px_5()
                    .py_3()
                    .border_b_1()
                    .border_color(pal.divider)
                    .text_size(px(ty.meta))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.text_muted)
                    .child(tr(loc, "settings.appearance")),
            )
            .child(
                div()
                    .px_5()
                    .py_4()
                    .border_b_1()
                    .border_color(pal.divider)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .flex_wrap()
                    .child(
                        div()
                            .text_size(px(ty.body))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.text_primary)
                            .child(tr(loc, "settings.theme")),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(secondary_button(
                                "set-theme-dark",
                                tr(loc, "settings.theme.dark"),
                                app.theme == ThemeMode::Dark,
                                false,
                                pal,
                                ty,
                                cx.listener(|this, _, _, cx| {
                                    this.set_theme(ThemeMode::Dark, cx);
                                }),
                            ))
                            .child(secondary_button(
                                "set-theme-light",
                                tr(loc, "settings.theme.light"),
                                app.theme == ThemeMode::Light,
                                false,
                                pal,
                                ty,
                                cx.listener(|this, _, _, cx| {
                                    this.set_theme(ThemeMode::Light, cx);
                                }),
                            )),
                    ),
            )
            .child(
                div()
                    .px_5()
                    .py_4()
                    .border_b_1()
                    .border_color(pal.divider)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .flex_wrap()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(ty.body))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.text_primary)
                                    .child(tr(loc, "settings.lang")),
                            )
                            .child(
                                div()
                                    .text_size(px(ty.meta))
                                    .text_color(pal.text_secondary)
                                    .child(tr(loc, "settings.lang.desc")),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .gap_2()
                            .child(secondary_button(
                                "set-lang-id",
                                "Indonesia",
                                loc == Locale::Id,
                                false,
                                pal,
                                ty,
                                cx.listener(|this, _, _, cx| {
                                    this.set_locale(Locale::Id, cx);
                                }),
                            ))
                            .child(secondary_button(
                                "set-lang-en",
                                "English",
                                loc == Locale::En,
                                false,
                                pal,
                                ty,
                                cx.listener(|this, _, _, cx| {
                                    this.set_locale(Locale::En, cx);
                                }),
                            )),
                    ),
            )
            .child(
                div()
                    .px_5()
                    .py_4()
                    .border_b_1()
                    .border_color(pal.divider)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .flex_wrap()
                    .child(
                        div()
                            .text_size(px(ty.body))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.text_primary)
                            .child(tr(loc, "settings.scale")),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(secondary_button(
                                "set-scale-100",
                                tr(loc, "settings.scale.normal"),
                                app.text_scale == TextScale::Normal,
                                false,
                                pal,
                                ty,
                                cx.listener(|this, _, _, cx| {
                                    this.set_text_scale(TextScale::Normal, cx);
                                }),
                            ))
                            .child(secondary_button(
                                "set-scale-115",
                                tr(loc, "settings.scale.large"),
                                app.text_scale == TextScale::Large,
                                false,
                                pal,
                                ty,
                                cx.listener(|this, _, _, cx| {
                                    this.set_text_scale(TextScale::Large, cx);
                                }),
                            ))
                            .child(secondary_button(
                                "set-scale-200",
                                tr(loc, "settings.scale.double"),
                                app.text_scale == TextScale::Double,
                                false,
                                pal,
                                ty,
                                cx.listener(|this, _, _, cx| {
                                    this.set_text_scale(TextScale::Double, cx);
                                }),
                            )),
                    ),
            )
            .child(
                div()
                    .px_5()
                    .py_4()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(ty.body))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.text_primary)
                                    .child(tr(loc, "settings.reduced_motion")),
                            )
                            .child(
                                div()
                                    .text_size(px(ty.meta))
                                    .text_color(pal.text_secondary)
                                    .child(tr(loc, "settings.reduced_motion.desc")),
                            ),
                    )
                    .child(div().flex_shrink_0().child(secondary_button(
                        "set-reduced-motion",
                        if app.reduced_motion { "ON" } else { "OFF" },
                        app.reduced_motion,
                        true,
                        pal,
                        ty,
                        cx.listener(|this, _, _, cx| {
                            this.toggle_reduced_motion(cx);
                        }),
                    ))),
            ),
    );

    // Section 2: System Diagnostics (`doctor.run`, FR-50)
    let mut doctor_list = div().flex().flex_col();
    for check in &app.doctor_checks {
        let (icon, color) = match check.status.as_str() {
            "ok" => ("icons/trusted.svg", pal.trusted),
            "warning" => ("icons/untrusted.svg", pal.warning),
            "error" => ("icons/blocked.svg", pal.error),
            _ => ("icons/info.svg", pal.sandbox),
        };
        doctor_list = doctor_list.child(
            div()
                .px_5()
                .py_3()
                .border_t_1()
                .border_color(pal.divider)
                .flex()
                .items_start()
                .gap_3()
                .child(
                    div()
                        .flex_shrink_0()
                        .pt(px(2.0))
                        .child(icon_svg(icon, 16.0, color)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .font_family("IBM Plex Mono")
                                .text_size(px(ty.body))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.text_primary)
                                .child(format!("{} [{}]", check.id, check.status)),
                        )
                        .child(
                            div()
                                .text_size(px(ty.meta))
                                .text_color(pal.text_secondary)
                                .child(check.detail.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(ty.meta))
                                .text_color(pal.text_muted)
                                .child(check.fix.clone()),
                        ),
                ),
        );
    }

    scroll = scroll.child(
        surface_card(pal)
            .max_w(px(860.0))
            .child(
                div()
                    .px_5()
                    .py_4()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap_3()
                    .flex_wrap()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(ty.subhead))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.text_primary)
                                    .child(tr(loc, "settings.doctor.title")),
                            )
                            .child(
                                div()
                                    .text_size(px(ty.meta))
                                    .text_color(pal.text_secondary)
                                    .child(tr(loc, "settings.doctor.desc")),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .gap_2()
                            .child(secondary_button(
                                "doctor-run-btn",
                                tr(loc, "settings.doctor.run_btn"),
                                app.loading_doctor,
                                false,
                                pal,
                                ty,
                                cx.listener(|this, _, _, cx| {
                                    this.trigger_run_doctor(cx);
                                }),
                            ))
                            .child(secondary_button(
                                "doctor-copy-btn",
                                tr(loc, "settings.doctor.copy_btn"),
                                false,
                                false,
                                pal,
                                ty,
                                cx.listener(|this, _, _, cx| {
                                    this.copy_redacted_doctor(cx);
                                }),
                            )),
                    ),
            )
            .child(doctor_list),
    );

    // Section 3: Optional Update Check (off by default, FR-48) + Daemon Shutdown (FR-37)
    scroll = scroll.child(
        surface_card(pal)
            .max_w(px(860.0))
            .child(
                div()
                    .px_5()
                    .py_4()
                    .border_b_1()
                    .border_color(pal.divider)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .flex_wrap()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(ty.body))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.text_primary)
                                    .child(tr(loc, "settings.updates")),
                            )
                            .child(
                                div()
                                    .text_size(px(ty.meta))
                                    .text_color(pal.text_secondary)
                                    .child(tr(loc, "settings.updates.desc")),
                            )
                            .when_some(app.update_result.as_ref(), |el, info| {
                                let latest_str = info.latest.as_deref().unwrap_or("-");
                                let url_str = info.url.as_deref().unwrap_or("");
                                el.child(
                                    div()
                                        .font_family("IBM Plex Mono")
                                        .text_size(px(ty.meta))
                                        .text_color(pal.sandbox)
                                        .child(format!(
                                            "v{} -> {latest_str} | {} {url_str}",
                                            info.current, info.note
                                        )),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .gap_2()
                            .child(secondary_button(
                                "set-update-toggle",
                                if app.update_check_enabled {
                                    "ON"
                                } else {
                                    "OFF"
                                },
                                app.update_check_enabled,
                                true,
                                pal,
                                ty,
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_update_check(cx);
                                }),
                            ))
                            .child(secondary_button(
                                "set-update-check",
                                tr(loc, "settings.updates.check_btn"),
                                false,
                                true,
                                pal,
                                ty,
                                cx.listener(|this, _, _, cx| {
                                    this.trigger_update_check(cx);
                                }),
                            )),
                    ),
            )
            .child(
                div()
                    .px_5()
                    .py_4()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(ty.body))
                            .text_color(pal.text_secondary)
                            .child(tr(loc, "daemon.shutdown.confirm")),
                    )
                    .child(div().flex_shrink_0().child(danger_button(
                        "daemon-shutdown-btn",
                        tr(loc, "daemon.shutdown"),
                        false,
                        pal,
                        ty,
                        cx.listener(|this, _, _, cx| {
                            this.modal = Some(ModalKind::Confirm(ConfirmAction::ShutdownDaemon));
                            cx.notify();
                        }),
                    ))),
            ),
    );

    // Section 4: Advanced P2 settings (collapsed and off by default, UX-05)
    scroll.child(
        surface_card(pal)
            .max_w(px(860.0))
            .child(
                div()
                    .px_5()
                    .py_4()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(ty.body))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.text_primary)
                                    .child(tr(loc, "settings.advanced.title")),
                            )
                            .child(
                                div()
                                    .text_size(px(ty.meta))
                                    .text_color(pal.text_secondary)
                                    .child(tr(loc, "settings.advanced.desc")),
                            ),
                    )
                    .child(div().flex_shrink_0().child(secondary_button(
                        "adv-toggle-btn",
                        tr(loc, "settings.advanced.toggle"),
                        app.show_advanced_settings,
                        true,
                        pal,
                        ty,
                        cx.listener(|this, _, _, cx| {
                            this.show_advanced_settings = !this.show_advanced_settings;
                            cx.notify();
                        }),
                    ))),
            )
            .when(app.show_advanced_settings, |el| {
                el.child(adv_row(
                    "adv-deps",
                    tr(loc, "settings.advanced.deps"),
                    app.adv_deps_enabled,
                    pal,
                    ty,
                    cx.listener(|this, _, _, cx| {
                        this.adv_deps_enabled = !this.adv_deps_enabled;
                        this.persist_setting(
                            "p2.deps",
                            serde_json::json!(this.adv_deps_enabled),
                            cx,
                        );
                        cx.notify();
                    }),
                ))
                .child(adv_row(
                    "adv-plugins",
                    tr(loc, "settings.advanced.plugins"),
                    app.adv_plugins_enabled,
                    pal,
                    ty,
                    cx.listener(|this, _, _, cx| {
                        this.adv_plugins_enabled = !this.adv_plugins_enabled;
                        this.persist_setting(
                            "p2.plugins",
                            serde_json::json!(this.adv_plugins_enabled),
                            cx,
                        );
                        cx.notify();
                    }),
                ))
                .child(adv_row(
                    "adv-ai",
                    tr(loc, "settings.advanced.ai"),
                    app.adv_ai_enabled,
                    pal,
                    ty,
                    cx.listener(|this, _, _, cx| {
                        this.adv_ai_enabled = !this.adv_ai_enabled;
                        this.persist_setting("p2.ai", serde_json::json!(this.adv_ai_enabled), cx);
                        cx.notify();
                    }),
                ))
            }),
    )
}

fn adv_row(
    id: &'static str,
    label: &'static str,
    enabled: bool,
    pal: Palette,
    ty: TypeScale,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> Div {
    div()
        .px_5()
        .py_3()
        .border_t_1()
        .border_color(pal.divider)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(ty.body))
                .text_color(pal.text_primary)
                .child(label),
        )
        .child(div().flex_shrink_0().child(secondary_button(
            id,
            if enabled { "ON" } else { "OFF" },
            enabled,
            true,
            pal,
            ty,
            on_click,
        )))
}
