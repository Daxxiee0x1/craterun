use craterun_core::{DefaultMode, Locale, LogStream, TrustLevel};
use craterun_i18n::tr;
use gpui::{
    AnyElement, Context, Div, FontWeight, SharedString, Stateful, div, prelude::*, px, uniform_list,
};

use crate::app_state::{ConfirmAction, CrateRunApp, LogFilter, ModalKind, ProjectTab, Screen};
use crate::assets::icon_svg;
use crate::components::ui::{
    compact_icon_button, danger_button, inset_card, isolation_badge, play_stop_button,
    primary_button, secondary_button, skeleton_rows, surface_card, trust_badge,
};
use crate::syntax::{SyntaxLang, detect_language, render_highlighted_line};
use crate::theme::{Palette, TypeScale};

pub fn render_project_view(
    app: &CrateRunApp,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    let loc = app.locale;
    let mut page = div()
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .p_6()
        .gap_4();

    if app.loading_workspace {
        return page.child(skeleton_rows(tr(loc, "library.loading"), 4, pal, ty));
    }

    let Some(ws) = app.workspace.as_ref() else {
        return page.child(
            div()
                .p_6()
                .rounded(px(8.0))
                .border_1()
                .border_color(pal.divider)
                .bg(pal.surface)
                .text_color(pal.text_secondary)
                .child(tr(loc, "err.not_found")),
        );
    };

    let project = ws.project.clone();
    let pid = project.id.clone();
    let is_running = app.is_project_running(&pid);
    let is_blocked = project.trust_level == TrustLevel::Blocked;
    let iso_mode = app.project_isolation_mode(&project);
    let engine_note = app
        .sandbox
        .as_ref()
        .filter(|s| s.available)
        .and_then(|s| s.engine.as_deref());

    // Breadcrumb wayfinding (UX-08)
    page = page.child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(ty.meta))
            .text_color(pal.text_muted)
            .child(
                div()
                    .id("proj-breadcrumb-back")
                    .cursor_pointer()
                    .text_color(pal.text_secondary)
                    .hover(move |s| s.text_color(pal.text_primary))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.screen = Screen::Library;
                        this.refresh_snapshot(cx);
                        cx.notify();
                    }))
                    .child(tr(loc, "project.back")),
            )
            .child("/")
            .child(
                div()
                    .font_family("IBM Plex Mono")
                    .text_color(pal.text_primary)
                    .child(project.name.clone()),
            ),
    );

    // Persistent Project Header with TrustBadge + IsolationBadge + Actions (UX-08)
    let pid_preview = pid.clone();
    let mode_preview = if project.trust_level == TrustLevel::Trusted {
        "host".to_string()
    } else {
        "sandbox".to_string()
    };
    let pid_trust = pid.clone();
    let pid_remove = pid.clone();
    let name_remove = project.name.clone();
    let proj_play = project.clone();

    page = page.child(
        div()
            .pb_4()
            .border_b_1()
            .border_color(pal.divider)
            .flex()
            .items_start()
            .justify_between()
            .gap_4()
            .flex_wrap()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .flex_wrap()
                            .child(
                                div()
                                    .text_size(px(ty.title))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.text_primary)
                                    .child(project.name.clone()),
                            )
                            .when_some(ws.git.clone(), |el, g| {
                                el.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .font_family("IBM Plex Mono")
                                        .text_size(px(ty.meta))
                                        .text_color(pal.text_muted)
                                        .child(icon_svg("icons/branch.svg", 14.0, pal.text_muted))
                                        .child(format!("{} · {}", g.branch, g.head)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_wrap()
                            .child(trust_badge(
                                project.trust_level,
                                project.trust_needs_reconfirm,
                                loc,
                                pal,
                                ty,
                            ))
                            .child(isolation_badge(iso_mode, engine_note, loc, pal, ty)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .when(!is_blocked, |el| {
                        el.child(secondary_button(
                            "proj-preview-btn",
                            tr(loc, "project.preview_run"),
                            false,
                            false,
                            pal,
                            ty,
                            cx.listener(move |this, _, _, cx| {
                                this.open_run_preview(
                                    pid_preview.clone(),
                                    mode_preview.clone(),
                                    cx,
                                );
                            }),
                        ))
                    })
                    .child(secondary_button(
                        "proj-trust-btn",
                        tr(loc, "project.change_trust"),
                        false,
                        false,
                        pal,
                        ty,
                        cx.listener(move |this, _, _, cx| {
                            this.modal = Some(ModalKind::TrustDecision {
                                project_id: pid_trust.clone(),
                                choice: None,
                            });
                            cx.notify();
                        }),
                    ))
                    .child(secondary_button(
                        "proj-editor-btn",
                        tr(loc, "project.open_editor"),
                        false,
                        false,
                        pal,
                        ty,
                        cx.listener(|this, _, _, cx| {
                            this.trigger_open_external_editor(cx);
                        }),
                    ))
                    .child(secondary_button(
                        "proj-pull-btn",
                        tr(loc, "project.git_pull"),
                        false,
                        true,
                        pal,
                        ty,
                        cx.listener(|this, _, _, cx| {
                            this.trigger_git_pull(cx);
                        }),
                    ))
                    .child(danger_button(
                        "proj-remove-btn",
                        tr(loc, "project.remove"),
                        true,
                        pal,
                        ty,
                        cx.listener(move |this, _, _, cx| {
                            this.modal = Some(ModalKind::Confirm(ConfirmAction::RemoveProject {
                                project_id: pid_remove.clone(),
                                name: name_remove.clone(),
                            }));
                            cx.notify();
                        }),
                    ))
                    .child(play_stop_button(
                        "proj-play-stop",
                        is_running,
                        is_blocked,
                        40.0,
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            this.trigger_project_play_stop(&proj_play, cx);
                        }),
                    )),
            ),
    );

    // Project Tabs bar
    let tabs: &[(ProjectTab, &'static str, &'static str)] = &[
        (
            ProjectTab::Terminal,
            "icons/terminal.svg",
            "project.tab.terminal",
        ),
        (
            ProjectTab::Files,
            "icons/file-code.svg",
            "project.tab.files",
        ),
        (
            ProjectTab::Config,
            "icons/sliders.svg",
            "project.tab.config",
        ),
        (ProjectTab::Secrets, "icons/key.svg", "project.tab.secrets"),
        (ProjectTab::Docs, "icons/book.svg", "project.tab.docs"),
    ];
    let mut tab_bar = div()
        .flex()
        .items_center()
        .gap_1()
        .border_b_1()
        .border_color(pal.divider);
    for &(tab_id, icon, key) in tabs {
        let active = app.active_project_tab == tab_id;
        let fg = if active {
            pal.text_primary
        } else {
            pal.text_secondary
        };
        let mut btn = div()
            .id(SharedString::from(key))
            .min_h(px(38.0))
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .text_size(px(ty.body))
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .text_color(fg)
            .hover(move |s| s.text_color(pal.text_primary))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.active_project_tab = tab_id;
                cx.notify();
            }))
            .child(icon_svg(icon, 16.0, fg))
            .child(tr(loc, key));
        if active {
            btn = btn.border_b_2().border_color(pal.text_primary);
        }
        tab_bar = tab_bar.child(btn);
    }
    page = page.child(tab_bar);

    // Active tab panel
    let body: AnyElement = match app.active_project_tab {
        ProjectTab::Terminal => render_terminal_tab(app, iso_mode, pal, ty, cx).into_any_element(),
        ProjectTab::Files => render_files_tab(app, pal, ty, cx).into_any_element(),
        ProjectTab::Config => render_config_tab(app, pal, ty, cx).into_any_element(),
        ProjectTab::Secrets => render_secrets_tab(app, pal, ty, cx).into_any_element(),
        ProjectTab::Docs => render_docs_tab(app, &project.name, pal, ty).into_any_element(),
    };
    page.child(div().flex_1().overflow_hidden().child(body))
}

fn render_terminal_tab(
    app: &CrateRunApp,
    iso_mode: DefaultMode,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    let loc = app.locale;
    let filtered_len = app.filtered_log_indices.len();
    let total_len = app.log_lines.len();
    let show_ts = app.log_show_timestamps;
    let ws = app.workspace.as_ref();
    let latest_log_path = ws
        .and_then(|w| w.runs.first())
        .map(|r| r.log_path.clone())
        .unwrap_or_else(|| "-".to_string());

    let console_panel = surface_card(pal)
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        // Console toolbar (Screen #6)
        .child(
            div()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(pal.divider)
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .flex_wrap()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(secondary_button(
                            "log-flt-all",
                            tr(loc, "console.filter.all"),
                            app.log_filter == LogFilter::All,
                            true,
                            pal,
                            ty,
                            cx.listener(|this, _, _, cx| {
                                this.log_filter = LogFilter::All;
                                this.rebuild_log_filter(cx);
                                cx.notify();
                            }),
                        ))
                        .child(secondary_button(
                            "log-flt-stdout",
                            tr(loc, "console.filter.stdout"),
                            app.log_filter == LogFilter::Stdout,
                            true,
                            pal,
                            ty,
                            cx.listener(|this, _, _, cx| {
                                this.log_filter = LogFilter::Stdout;
                                this.rebuild_log_filter(cx);
                                cx.notify();
                            }),
                        ))
                        .child(secondary_button(
                            "log-flt-stderr",
                            tr(loc, "console.filter.stderr"),
                            app.log_filter == LogFilter::Stderr,
                            true,
                            pal,
                            ty,
                            cx.listener(|this, _, _, cx| {
                                this.log_filter = LogFilter::Stderr;
                                this.rebuild_log_filter(cx);
                                cx.notify();
                            }),
                        ))
                        .child(secondary_button(
                            "log-flt-app",
                            tr(loc, "console.filter.app"),
                            app.log_filter == LogFilter::App,
                            true,
                            pal,
                            ty,
                            cx.listener(|this, _, _, cx| {
                                this.log_filter = LogFilter::App;
                                this.rebuild_log_filter(cx);
                                cx.notify();
                            }),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .flex_wrap()
                        .child(div().w(px(260.0)).child(app.log_search_input.clone()))
                        .child(secondary_button(
                            "log-ts-btn",
                            tr(loc, "console.timestamps"),
                            app.log_show_timestamps,
                            true,
                            pal,
                            ty,
                            cx.listener(|this, _, _, cx| {
                                this.log_show_timestamps = !this.log_show_timestamps;
                                cx.notify();
                            }),
                        ))
                        .child(secondary_button(
                            "log-pause-btn",
                            if app.log_paused {
                                tr(loc, "console.resume")
                            } else {
                                tr(loc, "console.pause")
                            },
                            app.log_paused,
                            true,
                            pal,
                            ty,
                            cx.listener(|this, _, _, cx| {
                                this.log_paused = !this.log_paused;
                                cx.notify();
                            }),
                        ))
                        .child(secondary_button(
                            "log-copy-btn",
                            tr(loc, "action.copy"),
                            false,
                            true,
                            pal,
                            ty,
                            cx.listener(|this, _, _, cx| {
                                this.copy_filtered_logs(cx);
                            }),
                        ))
                        .child(secondary_button(
                            "log-clear-btn",
                            tr(loc, "action.clear"),
                            false,
                            true,
                            pal,
                            ty,
                            cx.listener(|this, _, _, cx| {
                                this.log_lines.clear();
                                this.filtered_log_indices.clear();
                                cx.notify();
                            }),
                        ))
                        .child(secondary_button(
                            "log-width-btn",
                            if app.log_full_width {
                                tr(loc, "console.show_panel")
                            } else {
                                tr(loc, "console.full_width")
                            },
                            app.log_full_width,
                            true,
                            pal,
                            ty,
                            cx.listener(|this, _, _, cx| {
                                this.log_full_width = !this.log_full_width;
                                cx.notify();
                            }),
                        )),
                ),
        )
        // Sensitive data warning when user copies logs (FR-24)
        .when(app.log_copy_warning, |el| {
            el.child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(pal.warning_border)
                    .bg(pal.warning_bg)
                    .text_color(pal.warning)
                    .text_size(px(ty.meta))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(tr(loc, "console.sensitive_warning")),
                    )
                    .child(div().flex_shrink_0().child(secondary_button(
                        "log-copy-warn-ok",
                        "OK",
                        false,
                        true,
                        pal,
                        ty,
                        cx.listener(|this, _, _, cx| {
                            this.log_copy_warning = false;
                            cx.notify();
                        }),
                    ))),
            )
        })
        // Daemon stderr diagnosis guidance (if present)
        .when(!app.log_guidance.is_empty(), |el| {
            let g = &app.log_guidance[0];
            let mut box_el = div()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(pal.sandbox_border)
                .bg(pal.sandbox_bg)
                .text_size(px(ty.meta))
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .min_w_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.sandbox)
                        .child(format!(
                            "{}: {}",
                            tr(loc, "console.guidance_title"),
                            g.title
                        )),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_color(pal.text_primary)
                        .child(g.cause.clone()),
                );
            for step in &g.steps {
                box_el = box_el.child(
                    div()
                        .min_w_0()
                        .text_color(pal.text_secondary)
                        .child(format!("- {step}")),
                );
            }
            if let Some(cmd) = &g.suggested_command {
                box_el = box_el.child(
                    inset_card(pal)
                        .mt_1()
                        .px_2()
                        .py_1()
                        .font_family("IBM Plex Mono")
                        .text_size(px(ty.meta))
                        .text_color(pal.text_primary)
                        .child(format!("$ {}", cmd.join(" "))),
                );
            }
            el.child(box_el)
        })
        // Virtualized plain-text log output (never HTML, ADR-004)
        .child(
            div()
                .flex_1()
                .overflow_hidden()
                .bg(pal.bg)
                .when(filtered_len == 0, |el| {
                    el.p_6()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(ty.body))
                        .text_color(pal.text_muted)
                        .child(tr(loc, "console.empty"))
                })
                .when(filtered_len > 0, |el| {
                    el.child(
                        uniform_list(
                            "project-console-list",
                            filtered_len,
                            cx.processor(move |this, range: std::ops::Range<usize>, _w, _cx| {
                                let mut out = Vec::with_capacity(range.len());
                                for ix in range {
                                    let Some(&orig_idx) = this.filtered_log_indices.get(ix) else {
                                        continue;
                                    };
                                    let line = &this.log_lines[orig_idx];
                                    let (stream_tag, color) = match line.stream {
                                        LogStream::Stderr => ("stderr", pal.error),
                                        LogStream::App => ("app", pal.sandbox),
                                        LogStream::Stdout => ("stdout", pal.text_primary),
                                    };
                                    out.push(
                                        div()
                                            .id(("clog", ix))
                                            .h(px(ty.line_height))
                                            .px_3()
                                            .flex()
                                            .items_center()
                                            .gap_3()
                                            .font_family("IBM Plex Mono")
                                            .text_size(px(ty.meta))
                                            .child(
                                                div()
                                                    .w(px(42.0))
                                                    .text_color(pal.text_muted)
                                                    .child(format!("{:>5}", line.seq)),
                                            )
                                            .when(show_ts, |r| {
                                                r.child(
                                                    div()
                                                        .w(px(74.0))
                                                        .text_color(pal.text_muted)
                                                        .child(short_ts(&line.ts)),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .w(px(48.0))
                                                    .text_color(color)
                                                    .child(stream_tag),
                                            )
                                            .child(
                                                div().text_color(color).child(line.text.clone()),
                                            ),
                                    );
                                }
                                out
                            }),
                        )
                        .track_scroll(app.console_scroll.clone())
                        .size_full(),
                    )
                }),
        )
        // Console status footer
        .child(
            div()
                .px_3()
                .py_2()
                .border_t_1()
                .border_color(pal.divider)
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .flex_wrap()
                .text_size(px(ty.meta))
                .text_color(pal.text_muted)
                .child(format!(
                    "{filtered_len} / {total_len} {} · {}",
                    tr(loc, "console.buffer_label"),
                    tr(loc, "console.sanitized_note")
                ))
                .child(div().font_family("IBM Plex Mono").child(latest_log_path)),
        );

    let mut layout = div().size_full().flex().gap_4().child(console_panel);
    if !app.log_full_width {
        layout = layout.child(render_right_inspector(app, iso_mode, pal, ty));
    }
    layout
}

fn render_right_inspector(
    app: &CrateRunApp,
    iso_mode: DefaultMode,
    pal: Palette,
    ty: TypeScale,
) -> Stateful<Div> {
    let loc = app.locale;
    let sb_mech = match iso_mode {
        DefaultMode::Sandbox => app
            .sandbox
            .as_ref()
            .map(|s| {
                format!(
                    "{} {}",
                    s.engine.as_deref().unwrap_or("container"),
                    s.version.as_deref().unwrap_or("")
                )
                .trim()
                .to_string()
            })
            .unwrap_or_else(|| tr(loc, "sandbox.status.unavailable").to_string()),
        DefaultMode::Host => tr(loc, "isolation.host").to_string(),
        DefaultMode::ReadOnly => tr(loc, "isolation.readonly").to_string(),
    };
    let net_label = match iso_mode {
        DefaultMode::Host => tr(loc, "isolation.network_host"),
        _ => tr(loc, "isolation.network_off"),
    };
    let files_label = match iso_mode {
        DefaultMode::Host => tr(loc, "panel.files_host"),
        _ => tr(loc, "panel.files_sandbox"),
    };
    let secrets_label = match iso_mode {
        DefaultMode::Host => tr(loc, "panel.secrets_allowed"),
        _ => tr(loc, "panel.secrets_blocked"),
    };
    let honest_note = match iso_mode {
        DefaultMode::Sandbox => tr(loc, "disclaimer.sandbox"),
        DefaultMode::Host => tr(loc, "panel.host_note"),
        DefaultMode::ReadOnly => tr(loc, "panel.readonly_note"),
    };

    let cfg = app.workspace.as_ref().and_then(|w| w.config.as_ref());
    let rt_text = cfg
        .and_then(|c| {
            c.detection.runtime.map(|r| match &c.detection.version {
                Some(v) => format!("{} {v}", r.as_str()),
                None => r.as_str().to_string(),
            })
        })
        .unwrap_or_else(|| "-".to_string());
    let cmd_text = cfg
        .and_then(|c| c.config.as_ref())
        .map(|rc| format!("$ {}", rc.run.command.join(" ")))
        .unwrap_or_else(|| "-".to_string());
    let install_text = cfg
        .and_then(|c| c.config.as_ref())
        .and_then(|rc| rc.run.install.as_ref())
        .map(|argv| format!("$ {}", argv.join(" ")));
    let workdir_text = cfg
        .and_then(|c| c.config.as_ref())
        .map(|rc| rc.run.workdir.clone())
        .unwrap_or_else(|| ".".to_string());

    let kv_row = |k: &'static str, v: String| {
        div()
            .flex()
            .items_start()
            .justify_between()
            .gap_2()
            .text_size(px(ty.meta))
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(pal.text_muted)
                    .child(tr(loc, k)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_right()
                    .font_family("IBM Plex Mono")
                    .text_color(pal.text_primary)
                    .child(v),
            )
    };

    div()
        .id("inspector-scroll")
        .w(px(320.0))
        .flex_shrink_0()
        .h_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            surface_card(pal)
                .p_4()
                .gap_3()
                .child(
                    div()
                        .text_size(px(ty.meta))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_muted)
                        .child(tr(loc, "panel.isolation")),
                )
                .child(kv_row("panel.mechanism", sb_mech))
                .child(kv_row("panel.network", net_label.to_string()))
                .child(kv_row("panel.files", files_label.to_string()))
                .child(kv_row("panel.secrets", secrets_label.to_string()))
                .child(kv_row(
                    "panel.limits",
                    "2 CPU · 2048 MB · 256 PIDs".to_string(),
                ))
                .child(
                    div()
                        .pt_2()
                        .border_t_1()
                        .border_color(pal.divider)
                        .text_size(px(ty.meta))
                        .text_color(pal.text_muted)
                        .child(honest_note),
                ),
        )
        .child(
            surface_card(pal)
                .p_4()
                .gap_3()
                .child(
                    div()
                        .text_size(px(ty.meta))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_muted)
                        .child(tr(loc, "panel.run_config")),
                )
                .child(kv_row("panel.runtime", rt_text))
                .child(kv_row("panel.workdir", workdir_text))
                .when_some(install_text, |el, ins| {
                    el.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(ty.meta))
                                    .text_color(pal.text_muted)
                                    .child(tr(loc, "panel.install")),
                            )
                            .child(
                                inset_card(pal)
                                    .p_2()
                                    .overflow_hidden()
                                    .font_family("IBM Plex Mono")
                                    .text_size(px(ty.meta))
                                    .text_color(pal.text_primary)
                                    .child(ins),
                            ),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(ty.meta))
                                .text_color(pal.text_muted)
                                .child(tr(loc, "panel.command")),
                        )
                        .child(
                            inset_card(pal)
                                .p_2()
                                .overflow_hidden()
                                .font_family("IBM Plex Mono")
                                .text_size(px(ty.meta))
                                .text_color(pal.text_primary)
                                .child(cmd_text),
                        ),
                ),
        )
}

fn render_files_tab(
    app: &CrateRunApp,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    let loc = app.locale;
    let pid = app.active_project_id.clone().unwrap_or_default();
    let project_trust = app
        .workspace
        .as_ref()
        .map(|w| w.project.trust_level)
        .unwrap_or(TrustLevel::Untrusted);
    let project_blocked = project_trust == TrustLevel::Blocked;
    let git_changes_count = app
        .workspace
        .as_ref()
        .and_then(|w| w.git.as_ref())
        .map(|g| g.changes.len())
        .unwrap_or(0);
    let preflight_notices = collect_root_preflight_notices(app);

    // Left sidebar: File tree + search + create file/folder
    let mut tree_list = div()
        .id("files-tree-scroll")
        .flex_1()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_1();

    if !app.fs_current_dir.is_empty() {
        let parent = app
            .fs_current_dir
            .rsplit_once('/')
            .map(|(p, _)| p.to_string())
            .unwrap_or_default();
        tree_list = tree_list.child(
            div()
                .id("fs-parent-dir")
                .min_h(px(32.0))
                .px_2()
                .rounded(px(6.0))
                .flex()
                .items_center()
                .cursor_pointer()
                .font_family("IBM Plex Mono")
                .text_size(px(ty.meta))
                .text_color(pal.text_secondary)
                .hover(move |s| s.bg(pal.surface_hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.navigate_fs_dir(parent.clone(), cx);
                }))
                .child(tr(loc, "files.parent_dir")),
        );
    }

    for (ix, entry) in app.fs_entries.iter().enumerate() {
        let is_dir = entry.kind == "dir";
        let selected = app
            .fs_selected_file
            .as_ref()
            .is_some_and(|f| f.path == entry.path);
        let target_path = entry.path.clone();
        let mut row = div()
            .id(("fs-entry", ix))
            .min_h(px(32.0))
            .px_2()
            .rounded(px(6.0))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .cursor_pointer()
            .bg(if selected {
                pal.surface_hover
            } else {
                pal.surface
            })
            .hover(move |s| s.bg(pal.surface_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                if is_dir {
                    this.navigate_fs_dir(target_path.clone(), cx);
                } else {
                    this.open_fs_file(target_path.clone(), cx);
                }
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .font_family("IBM Plex Mono")
                    .text_size(px(ty.meta))
                    .text_color(if selected {
                        pal.text_primary
                    } else {
                        pal.text_secondary
                    })
                    .child(icon_svg(
                        if is_dir {
                            "icons/folder.svg"
                        } else {
                            "icons/file-code.svg"
                        },
                        14.0,
                        if is_dir { pal.sandbox } else { pal.text_muted },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .child(entry.name.clone()),
                    ),
            )
            .when(entry.affects_execution, |el| {
                el.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(ty.meta))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.warning)
                        .child("!"),
                )
            });
        if selected {
            row = row.border_l_2().border_color(pal.sandbox);
        }
        tree_list = tree_list.child(row);
    }

    let current_dir_label = if app.fs_current_dir.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", app.fs_current_dir)
    };
    let pid_node = pid.clone();
    let mode_node = if project_trust == TrustLevel::Trusted {
        "host".to_string()
    } else {
        "sandbox".to_string()
    };

    let left_pane = surface_card(pal)
        .w(px(304.0))
        .flex_shrink_0()
        .h_full()
        .p_3()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .text_size(px(ty.meta))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.text_muted)
                .child(div().flex_shrink_0().child(tr(loc, "files.tree_title")))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .font_family("IBM Plex Mono")
                        .text_color(pal.text_secondary)
                        .child(current_dir_label.clone()),
                ),
        )
        .child(app.fs_search_input.clone())
        .when(!app.fs_search_results.is_empty(), |el| {
            let mut res_box = inset_card(pal)
                .max_h(px(120.0))
                .id("fs-search-res")
                .overflow_y_scroll()
                .p_1()
                .gap_1();
            for (idx, m) in app.fs_search_results.iter().take(20).enumerate() {
                let mp = m.path.clone();
                res_box = res_box.child(
                    div()
                        .id(("fs-match", idx))
                        .px_2()
                        .py_1()
                        .rounded(px(4.0))
                        .min_w_0()
                        .overflow_hidden()
                        .cursor_pointer()
                        .hover(move |s| s.bg(pal.surface_hover))
                        .font_family("IBM Plex Mono")
                        .text_size(px(ty.meta))
                        .text_color(pal.sandbox)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_fs_file(mp.clone(), cx);
                        }))
                        .child(format!("{}:{}  {}", m.path, m.line, m.text.trim())),
                );
            }
            el.child(res_box)
        })
        .when(!preflight_notices.is_empty(), |mut el| {
            for (idx, notice) in preflight_notices.iter().enumerate() {
                let missing_str = notice.missing.join(", ");
                let pid_btn = pid_node.clone();
                let mode_btn = mode_node.clone();
                el = el.child(
                    div()
                        .p_3()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(pal.warning_border)
                        .bg(pal.warning_bg)
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap_2()
                                .child(div().flex_shrink_0().pt(px(2.0)).child(icon_svg(
                                    "icons/untrusted.svg",
                                    15.0,
                                    pal.warning,
                                )))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_size(px(ty.meta))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(pal.warning)
                                                .child(tr(loc, notice.title_key)),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(ty.meta))
                                                .text_color(pal.warning)
                                                .child(format!(
                                                    "{} {missing_str}. {}",
                                                    tr(loc, "files.preflight_missing_desc"),
                                                    tr(loc, notice.hint_key)
                                                )),
                                        ),
                                ),
                        )
                        .when(!project_blocked, |card| {
                            card.child(secondary_button(
                                ("fs-preflight-preview-btn", idx),
                                tr(loc, "project.preview_run"),
                                false,
                                true,
                                pal,
                                ty,
                                cx.listener(move |this, _, _, cx| {
                                    this.open_run_preview(pid_btn.clone(), mode_btn.clone(), cx);
                                }),
                            ))
                        }),
                );
            }
            el
        })
        .child(tree_list)
        // Create new file / folder card (FR-41)
        .child(
            inset_card(pal)
                .p_3()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(ty.meta))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.text_primary)
                                .child(tr(loc, "files.new_entry_title")),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .font_family("IBM Plex Mono")
                                .text_size(px(ty.meta))
                                .text_color(pal.text_muted)
                                .child(current_dir_label),
                        ),
                )
                .child(app.fs_new_entry_input.clone())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().min_w_0().flex().flex_col().child(
                            compact_icon_button(
                                "fs-new-file",
                                "icons/file-code.svg",
                                tr(loc, "files.new_file_btn"),
                                pal,
                                ty,
                                cx.listener(|this, _, _, cx| {
                                    this.create_new_fs_entry("file", cx);
                                }),
                            ),
                        ))
                        .child(div().flex_1().min_w_0().flex().flex_col().child(
                            compact_icon_button(
                                "fs-new-dir",
                                "icons/folder.svg",
                                tr(loc, "files.new_dir_btn"),
                                pal,
                                ty,
                                cx.listener(|this, _, _, cx| {
                                    this.create_new_fs_entry("dir", cx);
                                }),
                            ),
                        )),
                ),
        );

    // Right pane: File viewer & lightweight editor + Git commit bar
    let right_pane = if let Some(file) = app.fs_selected_file.as_ref() {
        let file_path = file.path.clone();
        let affects_exec = app
            .fs_entries
            .iter()
            .find(|e| e.path == file.path)
            .is_some_and(|e| e.affects_execution);
        let line_count = app.fs_editor_lines.len();
        let is_editing = app.fs_editing;
        let del_path = file_path.clone();
        let del_pid = pid.clone();

        surface_card(pal)
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            // File header bar
            .child(
                div()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(pal.divider)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .font_family("IBM Plex Mono")
                                    .text_size(px(ty.body))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.text_primary)
                                    .child(format!("{} ({} B)", file.path, file.size)),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(if is_editing {
                                        pal.sandbox_border
                                    } else {
                                        pal.divider
                                    })
                                    .bg(if is_editing { pal.sandbox_bg } else { pal.bg })
                                    .text_size(px(ty.meta))
                                    .text_color(if is_editing {
                                        pal.sandbox
                                    } else {
                                        pal.text_secondary
                                    })
                                    .child(if is_editing {
                                        tr(loc, "files.mode_edit")
                                    } else {
                                        tr(loc, "files.mode_read")
                                    }),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(pal.divider)
                                    .bg(pal.bg)
                                    .font_family("IBM Plex Mono")
                                    .text_size(px(ty.meta))
                                    .text_color(pal.text_muted)
                                    .child(format!(
                                        "{} · Ln {}/{}",
                                        detect_language(&file.path).label(),
                                        (app.fs_editor_selected_line + 1).min(line_count.max(1)),
                                        line_count
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when(!is_editing && !file.is_binary, |el| {
                                el.child(secondary_button(
                                    "fs-edit-btn",
                                    tr(loc, "action.edit"),
                                    false,
                                    true,
                                    pal,
                                    ty,
                                    cx.listener(|this, _, window, cx| {
                                        this.enter_fs_edit_mode(window, cx);
                                    }),
                                ))
                                .child(danger_button(
                                    "fs-delete-btn",
                                    tr(loc, "action.delete"),
                                    true,
                                    pal,
                                    ty,
                                    cx.listener(move |this, _, _, cx| {
                                        this.modal =
                                            Some(ModalKind::Confirm(ConfirmAction::DeleteFile {
                                                project_id: del_pid.clone(),
                                                path: del_path.clone(),
                                            }));
                                        cx.notify();
                                    }),
                                ))
                            })
                            .when(is_editing, |el| {
                                el.child(secondary_button(
                                    "fs-format-btn",
                                    tr(loc, "files.format_btn"),
                                    false,
                                    true,
                                    pal,
                                    ty,
                                    cx.listener(|this, _, _, cx| {
                                        this.format_active_file(cx);
                                    }),
                                ))
                                .child(secondary_button(
                                    "fs-add-line",
                                    tr(loc, "files.add_line"),
                                    false,
                                    true,
                                    pal,
                                    ty,
                                    cx.listener(|this, _, window, cx| {
                                        let next_idx = (this.fs_editor_selected_line + 1)
                                            .min(this.fs_editor_lines.len());
                                        this.fs_editor_lines.insert(next_idx, String::new());
                                        this.select_fs_editor_line_focus(next_idx, window, cx);
                                    }),
                                ))
                                .child(secondary_button(
                                    "fs-del-line",
                                    tr(loc, "files.remove_line"),
                                    false,
                                    true,
                                    pal,
                                    ty,
                                    cx.listener(|this, _, _, cx| {
                                        if this.fs_editor_lines.len() > 1 {
                                            this.fs_editor_lines
                                                .remove(this.fs_editor_selected_line);
                                            let next = this
                                                .fs_editor_selected_line
                                                .min(this.fs_editor_lines.len() - 1);
                                            this.select_fs_editor_line(next, cx);
                                        }
                                    }),
                                ))
                                .child(secondary_button(
                                    "fs-cancel-edit",
                                    tr(loc, "action.cancel"),
                                    false,
                                    true,
                                    pal,
                                    ty,
                                    cx.listener(|this, _, _, cx| {
                                        this.fs_editing = false;
                                        this.fs_confirm_exec_save = false;
                                        cx.notify();
                                    }),
                                ))
                                .child(primary_button(
                                    "fs-save-edit",
                                    if app.fs_confirm_exec_save {
                                        tr(loc, "files.exec_confirm_save")
                                    } else {
                                        tr(loc, "action.save")
                                    },
                                    false,
                                    pal,
                                    ty,
                                    cx.listener(|this, _, _, cx| {
                                        this.save_active_file(cx);
                                    }),
                                ))
                            }),
                    ),
            )
            // Execution-affecting file warning banner
            .when(affects_exec, |el| {
                el.child(
                    div()
                        .w_full()
                        .px_4()
                        .py_2()
                        .border_b_1()
                        .border_color(pal.warning_border)
                        .bg(pal.warning_bg)
                        .text_color(pal.warning)
                        .text_size(px(ty.meta))
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(div().flex_shrink_0().pt(px(2.0)).child(icon_svg(
                            "icons/untrusted.svg",
                            16.0,
                            pal.warning,
                        )))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(tr(loc, "files.exec_banner.title")),
                                )
                                .child(tr(loc, "files.exec_banner.desc")),
                        ),
                )
            })
            // Compact inline editing hint bar
            .when(is_editing && !file.is_binary, |el| {
                el.child(
                    div()
                        .w_full()
                        .px_4()
                        .py_2()
                        .border_b_1()
                        .border_color(pal.divider)
                        .bg(pal.surface)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(ty.meta))
                                .text_color(pal.text_secondary)
                                .child(tr(loc, "files.inline_hint")),
                        )
                        .child(
                            div()
                                .text_size(px(ty.meta))
                                .text_color(pal.text_muted)
                                .child(tr(loc, "files.untrusted_note")),
                        ),
                )
            })
            // File body: binary guard or virtualized VS Code-style syntax-highlighted inline editor
            .child(if file.is_binary {
                div()
                    .flex_1()
                    .p_8()
                    .bg(pal.bg)
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(ty.subhead))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.text_primary)
                            .child(tr(loc, "files.binary_title")),
                    )
                    .child(
                        div()
                            .text_size(px(ty.body))
                            .text_color(pal.text_secondary)
                            .child(tr(loc, "files.binary_desc")),
                    )
            } else {
                let file_lang = detect_language(&file.path);
                let editor_row_h = (ty.line_height + 6.0).max(28.0);
                div().flex_1().overflow_hidden().bg(pal.bg).child(
                    uniform_list(
                        "project-file-lines",
                        line_count,
                        cx.processor(move |this, range: std::ops::Range<usize>, _w, cx| {
                            let mut items = Vec::with_capacity(range.len());
                            for ix in range {
                                let text =
                                    this.fs_editor_lines.get(ix).cloned().unwrap_or_default();
                                let active_line =
                                    this.fs_editing && ix == this.fs_editor_selected_line;
                                let mut row = div()
                                    .id(("fline", ix))
                                    .w_full()
                                    .h(px(editor_row_h))
                                    .px_3()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .font_family("IBM Plex Mono")
                                    .text_size(px(ty.meta))
                                    .bg(if active_line {
                                        pal.surface_hover
                                    } else {
                                        pal.bg
                                    })
                                    .hover(move |s| s.bg(pal.surface_hover))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.select_fs_editor_line_focus(ix, window, cx);
                                    }))
                                    .child(
                                        div()
                                            .w(px(44.0))
                                            .flex_shrink_0()
                                            .text_color(if active_line {
                                                pal.sandbox
                                            } else {
                                                pal.text_muted
                                            })
                                            .child(format!("{:>5}", ix + 1)),
                                    );
                                if active_line {
                                    row = row.child(
                                        div().flex_1().min_w_0().child(this.fs_line_input.clone()),
                                    );
                                } else {
                                    row =
                                        row.child(
                                            div().flex_1().min_w_0().overflow_hidden().child(
                                                render_highlighted_line(file_lang, &text, pal),
                                            ),
                                        );
                                }
                                items.push(row);
                            }
                            items
                        }),
                    )
                    .size_full(),
                )
            })
            // Truncation notice + Git commit footer (FR-11)
            .child(
                div()
                    .px_4()
                    .py_2()
                    .border_t_1()
                    .border_color(pal.divider)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .flex_wrap()
                    .child(
                        div()
                            .text_size(px(ty.meta))
                            .text_color(if git_changes_count > 0 {
                                pal.warning
                            } else {
                                pal.text_muted
                            })
                            .child(if file.truncated {
                                tr(loc, "files.truncated_note").to_string()
                            } else if git_changes_count > 0 {
                                format!("git: {git_changes_count} changed")
                            } else {
                                tr(loc, "files.git_clean").to_string()
                            }),
                    )
                    .when(git_changes_count > 0, |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().w(px(240.0)).child(app.git_commit_input.clone()))
                                .child(secondary_button(
                                    "git-commit-btn",
                                    tr(loc, "files.git_commit_btn"),
                                    false,
                                    true,
                                    pal,
                                    ty,
                                    cx.listener(|this, _, _, cx| {
                                        this.trigger_git_commit(cx);
                                    }),
                                )),
                        )
                    }),
            )
    } else {
        surface_card(pal)
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .justify_center()
            .gap_2()
            .p_6()
            .child(icon_svg("icons/file-code.svg", 24.0, pal.text_muted))
            .child(
                div()
                    .text_size(px(ty.subhead))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.text_primary)
                    .child(tr(loc, "files.empty_selection_title")),
            )
            .child(
                div()
                    .max_w(px(360.0))
                    .text_center()
                    .text_size(px(ty.body))
                    .text_color(pal.text_secondary)
                    .child(tr(loc, "files.empty_selection")),
            )
    };

    div()
        .size_full()
        .flex()
        .gap_4()
        .child(left_pane)
        .child(right_pane)
}

fn render_config_tab(
    app: &CrateRunApp,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    let loc = app.locale;
    let line_count = app.config_lines.len();

    surface_card(pal)
        .size_full()
        .p_5()
        .gap_4()
        .child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap_3()
                .flex_wrap()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(ty.subhead))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.text_primary)
                                .child(tr(loc, "config.title")),
                        )
                        .child(
                            div()
                                .text_size(px(ty.body))
                                .text_color(pal.text_secondary)
                                .child(tr(loc, "config.subtitle")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(secondary_button(
                            "cfg-add-line",
                            tr(loc, "files.add_line"),
                            false,
                            false,
                            pal,
                            ty,
                            cx.listener(|this, _, _, cx| {
                                let next =
                                    (this.config_selected_line + 1).min(this.config_lines.len());
                                this.config_lines.insert(next, String::new());
                                this.config_selected_line = next;
                                this.config_line_input.update(cx, |i, cx| i.clear(cx));
                                cx.notify();
                            }),
                        ))
                        .child(secondary_button(
                            "cfg-validate-btn",
                            tr(loc, "config.validate_btn"),
                            false,
                            false,
                            pal,
                            ty,
                            cx.listener(|this, _, _, cx| {
                                this.trigger_validate_toml(cx);
                            }),
                        ))
                        .child(primary_button(
                            "cfg-save-btn",
                            tr(loc, "config.save_btn"),
                            false,
                            pal,
                            ty,
                            cx.listener(|this, _, _, cx| {
                                this.trigger_save_toml(cx);
                            }),
                        )),
                ),
        )
        .child({
            let cfg_row_h = (ty.line_height + 6.0).max(28.0);
            inset_card(pal).flex_1().overflow_hidden().child(
                uniform_list(
                    "config-toml-lines",
                    line_count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _w, cx| {
                        let mut out = Vec::with_capacity(range.len());
                        for ix in range {
                            let text = this.config_lines.get(ix).cloned().unwrap_or_default();
                            let active = ix == this.config_selected_line;
                            let mut row = div()
                                .id(("cfgline", ix))
                                .w_full()
                                .h(px(cfg_row_h))
                                .px_3()
                                .flex()
                                .items_center()
                                .gap_3()
                                .font_family("IBM Plex Mono")
                                .text_size(px(ty.meta))
                                .bg(if active { pal.surface_hover } else { pal.bg })
                                .hover(move |s| s.bg(pal.surface_hover))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.select_config_line_focus(ix, window, cx);
                                }))
                                .child(
                                    div()
                                        .w(px(36.0))
                                        .flex_shrink_0()
                                        .text_color(if active {
                                            pal.sandbox
                                        } else {
                                            pal.text_muted
                                        })
                                        .child(format!("{:>3}", ix + 1)),
                                );
                            if active {
                                row = row.child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(this.config_line_input.clone()),
                                );
                            } else {
                                row =
                                    row.child(div().flex_1().min_w_0().overflow_hidden().child(
                                        render_highlighted_line(SyntaxLang::Toml, &text, pal),
                                    ));
                            }
                            out.push(row);
                        }
                        out
                    }),
                )
                .size_full(),
            )
        })
        .when_some(app.config_validation.as_ref(), |el, val| {
            if val.valid {
                el.child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(pal.trusted_border)
                        .bg(pal.trusted_bg)
                        .text_color(pal.trusted)
                        .text_size(px(ty.body))
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(icon_svg("icons/check.svg", 16.0, pal.trusted))
                        .child(div().flex_1().min_w_0().child(tr(loc, "config.valid"))),
                )
            } else {
                let mut box_el = div()
                    .p_3()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(pal.error_border)
                    .bg(pal.error_bg)
                    .text_color(pal.error)
                    .text_size(px(ty.meta))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr(loc, "config.invalid_prefix")),
                    );
                for e in &val.errors {
                    box_el = box_el.child(
                        div()
                            .min_w_0()
                            .child(format!("[{}] {}: {}", e.code, e.path, e.message)),
                    );
                }
                el.child(box_el)
            }
        })
}

fn render_secrets_tab(
    app: &CrateRunApp,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    let loc = app.locale;
    let names = app
        .workspace
        .as_ref()
        .map(|w| w.secrets.clone())
        .unwrap_or_default();

    let mut list = div()
        .id("secrets-list-scroll")
        .flex_1()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_2();
    if names.is_empty() {
        list = list.child(
            inset_card(pal)
                .p_4()
                .text_size(px(ty.body))
                .text_color(pal.text_muted)
                .child(tr(loc, "secrets.empty")),
        );
    } else {
        for name in names {
            list = list.child(
                div()
                    .px_3()
                    .py_2()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(pal.divider)
                    .bg(pal.bg)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .font_family("IBM Plex Mono")
                            .text_size(px(ty.body))
                            .text_color(pal.text_primary)
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_family("IBM Plex Mono")
                            .text_size(px(ty.meta))
                            .text_color(pal.text_muted)
                            .child("******** (keychain)"),
                    ),
            );
        }
    }

    surface_card(pal)
        .size_full()
        .p_5()
        .gap_4()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(ty.subhead))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_primary)
                        .child(tr(loc, "secrets.title")),
                )
                .child(
                    div()
                        .text_size(px(ty.body))
                        .text_color(pal.text_secondary)
                        .child(tr(loc, "secrets.subtitle")),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .flex_wrap()
                .child(div().w(px(260.0)).child(app.secret_name_input.clone()))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(240.0))
                        .child(app.secret_value_input.clone()),
                )
                .child(primary_button(
                    "secret-save-btn",
                    tr(loc, "secrets.save_btn"),
                    false,
                    pal,
                    ty,
                    cx.listener(|this, _, _, cx| {
                        this.trigger_save_secret(cx);
                    }),
                )),
        )
        .child(list)
}

fn render_docs_tab(
    app: &CrateRunApp,
    project_name: &str,
    pal: Palette,
    ty: TypeScale,
) -> impl IntoElement {
    let loc = app.locale;
    let cli_ref = format!(
        "craterun list\ncraterun status {project_name}\ncraterun run {project_name}\ncraterun logs -f {project_name}\ncraterun trust {project_name}\ncraterun doctor"
    );
    let trusted_desc = match loc {
        Locale::Id => {
            "Disetujui secara sadar melalui konfirmasi di aplikasi. Berjalan di environment mise pada perangkat ini."
        }
        Locale::En => {
            "Approved explicitly through confirmation in the app. Runs in the host mise environment."
        }
    };
    let untrusted_desc = match loc {
        Locale::Id => "Status bawaan semua repo impor. Tidak pernah dieksekusi di host.",
        Locale::En => "Default status for all imported repos. Never executed on host.",
    };

    div()
        .size_full()
        .id("project-docs-scroll")
        .overflow_y_scroll()
        .rounded(px(8.0))
        .border_1()
        .border_color(pal.divider)
        .bg(pal.surface)
        .p_5()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(ty.subhead))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_primary)
                        .child(tr(loc, "docs.title")),
                )
                .child(
                    div()
                        .text_size(px(ty.body))
                        .text_color(pal.text_secondary)
                        .child(tr(loc, "docs.subtitle")),
                ),
        )
        .child(
            inset_card(pal)
                .p_4()
                .gap_2()
                .child(
                    div()
                        .text_size(px(ty.body))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_primary)
                        .child(tr(loc, "docs.glossary_title")),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(ty.meta))
                        .text_color(pal.trusted)
                        .child(format!("{}: {trusted_desc}", tr(loc, "trust.trusted"))),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(ty.meta))
                        .text_color(pal.warning)
                        .child(format!("{}: {untrusted_desc}", tr(loc, "trust.untrusted"))),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(ty.meta))
                        .text_color(pal.sandbox)
                        .child(format!(
                            "{}: {}",
                            tr(loc, "isolation.sandbox"),
                            tr(loc, "disclaimer.sandbox")
                        )),
                ),
        )
        .child(
            inset_card(pal)
                .p_4()
                .gap_2()
                .child(
                    div()
                        .text_size(px(ty.body))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_primary)
                        .child(tr(loc, "docs.cli_title")),
                )
                .child(
                    div()
                        .min_w_0()
                        .font_family("IBM Plex Mono")
                        .text_size(px(ty.meta))
                        .text_color(pal.text_secondary)
                        .child(cli_ref),
                ),
        )
        .child(
            div()
                .p_4()
                .rounded(px(6.0))
                .border_1()
                .border_color(pal.divider)
                .bg(pal.bg)
                .flex()
                .items_start()
                .gap_2()
                .child(div().flex_shrink_0().pt(px(2.0)).child(icon_svg(
                    "icons/info.svg",
                    16.0,
                    pal.sandbox,
                )))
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
                                .child(tr(loc, "docs.undesigned_title")),
                        )
                        .child(
                            div()
                                .text_size(px(ty.meta))
                                .text_color(pal.text_secondary)
                                .child(tr(loc, "docs.undesigned_desc")),
                        ),
                ),
        )
}

fn short_ts(ts: &str) -> String {
    if let Some((_, time)) = ts.split_once('T') {
        time.trim_end_matches('Z').chars().take(8).collect()
    } else {
        ts.chars().take(8).collect()
    }
}

struct RootPreflightNotice {
    title_key: &'static str,
    hint_key: &'static str,
    missing: Vec<&'static str>,
}

fn collect_root_preflight_notices(app: &CrateRunApp) -> Vec<RootPreflightNotice> {
    if !app.fs_current_dir.is_empty() {
        return Vec::new();
    }
    let has_file = |name: &str| {
        app.fs_entries
            .iter()
            .any(|e| e.kind == "file" && e.name == name)
    };
    let has_dir = |name: &str| {
        app.fs_entries
            .iter()
            .any(|e| e.kind == "dir" && e.name == name)
    };

    let mut notices = Vec::new();

    if has_file("package.json") {
        let mut missing = Vec::new();
        if !has_dir("node_modules") {
            missing.push("node_modules");
        }
        if !has_dir("dist") {
            missing.push("dist");
        }
        if !missing.is_empty() {
            notices.push(RootPreflightNotice {
                title_key: "files.node_preflight_title",
                hint_key: "files.node_preflight_hint",
                missing,
            });
        }
    }

    if has_file("Cargo.toml") {
        let install_is_cargo_build = app
            .workspace
            .as_ref()
            .and_then(|w| w.config.as_ref())
            .and_then(|c| c.config.as_ref())
            .and_then(|rc| rc.run.install.as_deref())
            .is_some_and(|args| args.len() >= 2 && args[0] == "cargo" && args[1] == "build");
        if !has_dir("target") || install_is_cargo_build {
            notices.push(RootPreflightNotice {
                title_key: "files.rust_preflight_title",
                hint_key: "files.rust_preflight_hint",
                missing: vec!["target/release"],
            });
        }
    }

    if has_file("go.mod") {
        let has_output = has_dir("bin") || has_dir("dist") || has_dir("build");
        let install_is_go_tidy = app
            .workspace
            .as_ref()
            .and_then(|w| w.config.as_ref())
            .and_then(|c| c.config.as_ref())
            .and_then(|rc| rc.run.install.as_deref())
            .is_some_and(|args| {
                args.len() >= 3 && args[0] == "go" && args[1] == "mod" && args[2] == "tidy"
            });
        let mut missing = Vec::new();
        if !has_dir("vendor") && !has_output {
            missing.push("vendor/bin");
        }
        if !has_dir("vendor") && install_is_go_tidy && !has_file("go.sum") {
            missing.push("go.sum");
        }
        if !missing.is_empty() {
            notices.push(RootPreflightNotice {
                title_key: "files.go_preflight_title",
                hint_key: "files.go_preflight_hint",
                missing,
            });
        }
    }

    if (has_file("requirements.txt") || has_file("pyproject.toml"))
        && !has_dir(".venv")
        && !has_dir("venv")
    {
        notices.push(RootPreflightNotice {
            title_key: "files.python_preflight_title",
            hint_key: "files.python_preflight_hint",
            missing: vec![".venv"],
        });
    }

    notices
}
