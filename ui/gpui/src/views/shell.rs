use craterun_core::{DefaultMode, IsolationLevel};
use craterun_i18n::tr;
use gpui::{Context, Div, FontWeight, SharedString, Window, div, prelude::*, px};

use crate::app_state::{CrateRunApp, ModalKind, ProjectTab, Screen};
use crate::assets::icon_svg;
use crate::components::ui::{ToastTone, isolation_badge, play_stop_button, secondary_button};
use crate::theme::{Palette, ThemeMode, TypeScale};

type ClickHandler = Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewportTier {
    Wide,    // >= 1200 px: full collapsible sidebar
    Compact, // 800..1199 px: 68 px icon rail
    Narrow,  // < 800 px: bottom navigation bar (UX-20)
}

pub fn viewport_tier(window: &Window) -> ViewportTier {
    let w: f32 = window.viewport_size().width.into();
    if w >= 1200.0 {
        ViewportTier::Wide
    } else if w >= 800.0 {
        ViewportTier::Compact
    } else {
        ViewportTier::Narrow
    }
}

pub fn render_top_utility_bar(
    app: &CrateRunApp,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    let loc = app.locale;
    let conn_color = if app.daemon_connected {
        pal.trusted
    } else {
        pal.error
    };
    let conn_label = if app.daemon_connected {
        tr(loc, "daemon.connected")
    } else {
        tr(loc, "daemon.disconnected")
    };

    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .px_4()
        .py_2()
        .bg(pal.surface)
        .border_b_1()
        .border_color(pal.divider)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .font_family("IBM Plex Mono")
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(ty.meta))
                        .text_color(pal.text_primary)
                        .child(tr(loc, "app.name")),
                )
                .child(
                    div()
                        .text_size(px(ty.meta))
                        .text_color(pal.text_muted)
                        .child("·"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_size(px(ty.meta))
                        .text_color(conn_color)
                        .child(icon_svg(
                            if app.daemon_connected {
                                "icons/trusted.svg"
                            } else {
                                "icons/blocked.svg"
                            },
                            14.0,
                            conn_color,
                        ))
                        .child(conn_label),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(secondary_button(
                    "top-palette-btn",
                    "Ctrl K",
                    false,
                    true,
                    pal,
                    ty,
                    cx.listener(|this, _, window, cx| {
                        this.on_open_palette(&crate::app_state::OpenPalette, window, cx);
                    }),
                ))
                .child(secondary_button(
                    "top-shortcuts-btn",
                    format!("{} (Ctrl /)", tr(loc, "nav.shortcuts")),
                    false,
                    true,
                    pal,
                    ty,
                    cx.listener(|this, _, _, cx| {
                        this.modal = Some(ModalKind::Shortcuts);
                        cx.notify();
                    }),
                ))
                .child(secondary_button(
                    "top-lang-btn",
                    if loc == craterun_core::Locale::Id {
                        "ID"
                    } else {
                        "EN"
                    },
                    false,
                    true,
                    pal,
                    ty,
                    cx.listener(|this, _, _, cx| {
                        let next = match this.locale {
                            craterun_core::Locale::Id => craterun_core::Locale::En,
                            craterun_core::Locale::En => craterun_core::Locale::Id,
                        };
                        this.set_locale(next, cx);
                    }),
                ))
                .child(
                    div()
                        .id("top-theme-btn")
                        .min_h(px(32.0))
                        .min_w(px(32.0))
                        .px_2()
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(pal.border_control)
                        .bg(pal.surface)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(pal.surface_hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let next = match this.theme {
                                ThemeMode::Dark => ThemeMode::Light,
                                ThemeMode::Light => ThemeMode::Dark,
                            };
                            this.set_theme(next, cx);
                        }))
                        .child(icon_svg(
                            if app.theme == ThemeMode::Dark {
                                "icons/sun.svg"
                            } else {
                                "icons/moon.svg"
                            },
                            16.0,
                            pal.text_primary,
                        )),
                ),
        )
}

pub fn render_sidebar(
    app: &CrateRunApp,
    tier: ViewportTier,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    let loc = app.locale;
    let expanded = tier == ViewportTier::Wide && !app.sidebar_collapsed;
    let width = if expanded { 244.0 } else { 68.0 };

    let is_projects = matches!(app.screen, Screen::Library | Screen::Project);
    let is_snippets = app.screen == Screen::Snippets;
    let is_settings = app.screen == Screen::Settings;

    let sb_text = match &app.sandbox {
        Some(sb) if sb.available => format!(
            "{} {}",
            sb.engine.as_deref().unwrap_or("container"),
            sb.version.as_deref().unwrap_or("")
        )
        .trim()
        .to_string(),
        Some(sb) => sb
            .reason
            .clone()
            .unwrap_or_else(|| tr(loc, "sandbox.status.unavailable").to_string()),
        None => tr(loc, "sandbox.status.checking").to_string(),
    };
    let sb_ok = app.sandbox.as_ref().is_some_and(|s| s.available);
    let sb_color = if sb_ok { pal.sandbox } else { pal.warning };

    let nav_item = |id: &'static str,
                    icon: &'static str,
                    label: &'static str,
                    active: bool,
                    on_click: ClickHandler| {
        let mut btn = div()
            .id(SharedString::from(id))
            .min_h(px(40.0))
            .w_full()
            .px_2()
            .rounded(px(8.0))
            .flex()
            .items_center()
            .gap_3()
            .cursor_pointer()
            .bg(if active {
                pal.surface_hover
            } else {
                pal.surface
            })
            .text_color(if active {
                pal.text_primary
            } else {
                pal.text_secondary
            })
            .text_size(px(ty.body))
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            })
            .hover(move |s| s.bg(pal.surface_hover))
            .on_click(move |ev, w, cx| on_click(ev, w, cx));

        if !expanded {
            btn = btn.justify_center();
        }
        if active {
            btn = btn.border_l_2().border_color(pal.text_primary);
        }
        btn = btn.child(icon_svg(
            icon,
            18.0,
            if active {
                pal.text_primary
            } else {
                pal.text_secondary
            },
        ));
        if expanded {
            btn = btn.child(tr(loc, label));
        }
        btn
    };

    div()
        .w(px(width))
        .flex_shrink_0()
        .h_full()
        .bg(pal.surface)
        .border_r_1()
        .border_color(pal.divider)
        .flex()
        .flex_col()
        .justify_between()
        .child(
            div()
                .p_3()
                .flex()
                .flex_col()
                .gap_4()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .when(expanded, |el| {
                            el.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(px(ty.subhead))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(pal.text_primary)
                                            .child(tr(loc, "app.name")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(ty.meta))
                                            .text_color(pal.text_muted)
                                            .child(tr(loc, "app.subtitle")),
                                    ),
                            )
                        })
                        .when(tier == ViewportTier::Wide, |el| {
                            el.child(
                                div()
                                    .id("sidebar-toggle")
                                    .size(px(34.0))
                                    .rounded(px(8.0))
                                    .border_1()
                                    .border_color(pal.divider)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(pal.surface_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.sidebar_collapsed = !this.sidebar_collapsed;
                                        cx.notify();
                                    }))
                                    .child(icon_svg(
                                        "icons/sidebar-toggle.svg",
                                        16.0,
                                        pal.text_secondary,
                                    )),
                            )
                        }),
                )
                // Primary navigation group (max 7 items, UX-05)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .when(expanded, |el| {
                            el.child(
                                div()
                                    .px_2()
                                    .pb_1()
                                    .text_size(px(ty.meta))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.text_muted)
                                    .child(tr(loc, "nav.group.main")),
                            )
                        })
                        .child(nav_item(
                            "nav-projects",
                            "icons/folder.svg",
                            "nav.projects",
                            is_projects,
                            Box::new(cx.listener(|this, _, _, cx| {
                                this.screen = Screen::Library;
                                this.refresh_snapshot(cx);
                                cx.notify();
                            })),
                        ))
                        .child(nav_item(
                            "nav-snippets",
                            "icons/snippet.svg",
                            "nav.snippets",
                            is_snippets,
                            Box::new(cx.listener(|this, _, _, cx| {
                                this.screen = Screen::Snippets;
                                this.reload_snippets(cx);
                                cx.notify();
                            })),
                        ))
                        .child(nav_item(
                            "nav-settings",
                            "icons/sliders.svg",
                            "nav.settings",
                            is_settings,
                            Box::new(cx.listener(|this, _, _, cx| {
                                this.screen = Screen::Settings;
                                if this.doctor_checks.is_empty() {
                                    this.trigger_run_doctor(cx);
                                }
                                cx.notify();
                            })),
                        )),
                )
                // Reference / onboarding group
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .when(expanded, |el| {
                            el.child(
                                div()
                                    .px_2()
                                    .pb_1()
                                    .text_size(px(ty.meta))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.text_muted)
                                    .child(tr(loc, "nav.group.ref")),
                            )
                        })
                        .child(nav_item(
                            "nav-onboarding",
                            "icons/compass.svg",
                            "nav.onboarding",
                            false,
                            Box::new(cx.listener(|this, _, _, cx| {
                                this.modal = Some(ModalKind::Onboarding { step: 1 });
                                cx.notify();
                            })),
                        )),
                ),
        )
        // Sandbox status card at sidebar bottom (real `sandbox.status`, S-06)
        .child(
            div().p_3().border_t_1().border_color(pal.divider).child(
                div()
                    .p_2()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(pal.divider)
                    .bg(pal.bg)
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(!expanded, |el| el.justify_center())
                    .child(icon_svg(
                        if sb_ok {
                            "icons/sandbox.svg"
                        } else {
                            "icons/untrusted.svg"
                        },
                        18.0,
                        sb_color,
                    ))
                    .when(expanded, |el| {
                        el.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .text_size(px(ty.meta))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(pal.text_primary)
                                        .child(tr(loc, "sandbox.status.title")),
                                )
                                .child(
                                    div()
                                        .text_size(px(ty.meta))
                                        .text_color(sb_color)
                                        .child(sb_text),
                                ),
                        )
                    }),
            ),
        )
}

/// Compact bottom nav bar shown under 800 px width (UX-20, R-03).
pub fn render_narrow_nav(
    app: &CrateRunApp,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    let loc = app.locale;
    let mk = |id: &'static str,
              icon: &'static str,
              label: &'static str,
              active: bool,
              on_click: ClickHandler| {
        let fg = if active {
            pal.text_primary
        } else {
            pal.text_secondary
        };
        div()
            .id(SharedString::from(id))
            .flex_1()
            .min_h(px(48.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_1()
            .cursor_pointer()
            .bg(if active {
                pal.surface_hover
            } else {
                pal.surface
            })
            .text_color(fg)
            .text_size(px(ty.meta))
            .on_click(move |ev, w, cx| on_click(ev, w, cx))
            .child(icon_svg(icon, 18.0, fg))
            .child(tr(loc, label))
    };

    div()
        .w_full()
        .flex()
        .items_center()
        .bg(pal.surface)
        .border_t_1()
        .border_color(pal.divider)
        .child(mk(
            "narrow-projects",
            "icons/folder.svg",
            "nav.projects",
            matches!(app.screen, Screen::Library | Screen::Project),
            Box::new(cx.listener(|this, _, _, cx| {
                this.screen = Screen::Library;
                this.refresh_snapshot(cx);
                cx.notify();
            })),
        ))
        .child(mk(
            "narrow-snippets",
            "icons/snippet.svg",
            "nav.snippets",
            app.screen == Screen::Snippets,
            Box::new(cx.listener(|this, _, _, cx| {
                this.screen = Screen::Snippets;
                this.reload_snippets(cx);
                cx.notify();
            })),
        ))
        .child(mk(
            "narrow-settings",
            "icons/sliders.svg",
            "nav.settings",
            app.screen == Screen::Settings,
            Box::new(cx.listener(|this, _, _, cx| {
                this.screen = Screen::Settings;
                if this.doctor_checks.is_empty() {
                    this.trigger_run_doctor(cx);
                }
                cx.notify();
            })),
        ))
}

/// Persistent bottom Process Dock showing live running runs from `craterund` and isolation boundary note.
pub fn render_process_dock(
    app: &CrateRunApp,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    let loc = app.locale;
    let disclaimer = tr(loc, "disclaimer.sandbox");

    let mut bar = div()
        .w_full()
        .px_4()
        .py_2()
        .bg(pal.surface)
        .border_t_1()
        .border_color(pal.divider)
        .flex()
        .flex_col()
        .gap_2();

    if let Some(run) = app.active_runs.first() {
        let run_id = run.id.clone();
        let project_id = run.project_id.clone();
        let project_name = project_id
            .as_deref()
            .and_then(|pid| app.projects.iter().find(|p| p.id == pid))
            .map(|p| p.name.clone())
            .unwrap_or_else(|| run.id.clone());
        let iso_mode = match run.isolation_level {
            IsolationLevel::Container | IsolationLevel::Microvm => DefaultMode::Sandbox,
            IsolationLevel::HostEnv => DefaultMode::Host,
        };
        let extra_count = app.active_runs.len().saturating_sub(1);

        bar = bar.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .flex_wrap()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .flex_wrap()
                        .child(icon_svg("icons/terminal.svg", 16.0, pal.sandbox))
                        .child(
                            div()
                                .text_size(px(ty.body))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.text_primary)
                                .child(project_name),
                        )
                        .child(isolation_badge(iso_mode, None, loc, pal, ty))
                        .when(extra_count > 0, |el| {
                            el.child(
                                div()
                                    .text_size(px(ty.meta))
                                    .text_color(pal.text_muted)
                                    .child(format!("+{extra_count}")),
                            )
                        })
                        .child(
                            div()
                                .font_family("IBM Plex Mono")
                                .text_size(px(ty.meta))
                                .text_color(pal.text_secondary)
                                .child(format!("$ {}", run.command)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .when_some(project_id, |el, pid| {
                            el.child(secondary_button(
                                "dock-open-log",
                                tr(loc, "dock.open_log"),
                                false,
                                true,
                                pal,
                                ty,
                                cx.listener(move |this, _, _, cx| {
                                    this.open_project(pid.clone(), ProjectTab::Terminal, cx);
                                }),
                            ))
                        })
                        .child(play_stop_button(
                            "dock-stop-btn",
                            true,
                            false,
                            32.0,
                            pal,
                            cx.listener(move |this, _, _, cx| {
                                this.trigger_stop_run(run_id.clone(), cx);
                            }),
                        )),
                ),
        );
    } else {
        bar = bar.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .flex_wrap()
                .text_size(px(ty.meta))
                .text_color(pal.text_muted)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(icon_svg("icons/terminal.svg", 14.0, pal.text_muted))
                        .child(tr(loc, "dock.idle")),
                )
                .child(disclaimer),
        );
    }
    bar
}

pub fn render_toast_stack(
    app: &CrateRunApp,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    let loc = app.locale;
    let mut stack = div()
        .absolute()
        .bottom(px(56.0))
        .right(px(16.0))
        .flex()
        .flex_col()
        .gap_2()
        .w(px(440.0))
        .max_w_full();

    for toast in &app.toasts {
        let tid = toast.id;
        let summary_for_detail = toast.message.clone();
        let detail_opt = toast.detail.clone();
        let (fg, bg, border) = match toast.tone {
            ToastTone::Neutral => (pal.text_primary, pal.surface, pal.border_control),
            ToastTone::Trusted => (pal.trusted, pal.trusted_bg, pal.trusted_border),
            ToastTone::Warning => (pal.warning, pal.warning_bg, pal.warning_border),
            ToastTone::Error => (pal.error, pal.error_bg, pal.error_border),
        };
        stack = stack.child(
            div()
                .w_full()
                .px_3()
                .py_2()
                .rounded(px(8.0))
                .border_1()
                .border_color(border)
                .bg(bg)
                .text_color(fg)
                .text_size(px(ty.meta))
                .flex()
                .items_start()
                .justify_between()
                .gap_2()
                .child(div().flex_1().min_w_0().child(toast.message.clone()))
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_1()
                        .when_some(detail_opt, |el, det| {
                            let sum = summary_for_detail.clone();
                            el.child(
                                div()
                                    .id(("toast-detail", tid as usize))
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .border_1()
                                    .border_color(border)
                                    .bg(pal.bg)
                                    .text_color(fg)
                                    .text_size(px(ty.meta))
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(pal.surface_hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.dismiss_toast(tid, cx);
                                        this.open_error_detail(sum.clone(), det.clone(), cx);
                                    }))
                                    .child(tr(loc, "toast.details")),
                            )
                        })
                        .child(
                            div()
                                .id(("toast-dismiss", tid as usize))
                                .size(px(24.0))
                                .rounded(px(4.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(move |s| s.bg(pal.surface_hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.dismiss_toast(tid, cx);
                                }))
                                .child(icon_svg("icons/close.svg", 14.0, fg)),
                        ),
                ),
        );
    }
    stack
}
