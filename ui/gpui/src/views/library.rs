use craterun_core::{DetectionResult, TrustLevel};
use craterun_i18n::tr;
use gpui::{Context, Div, FontWeight, div, prelude::*, px, uniform_list};

use crate::app_state::{CrateRunApp, LibraryFilter, ProjectTab};
use crate::assets::icon_svg;
use crate::components::ui::{
    inset_card, isolation_badge, play_stop_button, primary_button, secondary_button, skeleton_rows,
    surface_card, trust_badge,
};
use crate::theme::{Palette, TypeScale};

pub fn render_library(
    app: &CrateRunApp,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    let loc = app.locale;
    let total_all = app.projects.len();
    let total_trusted = app
        .projects
        .iter()
        .filter(|p| p.trust_level == TrustLevel::Trusted)
        .count();
    let total_untrusted = app
        .projects
        .iter()
        .filter(|p| p.trust_level == TrustLevel::Untrusted)
        .count();
    let total_running = app
        .projects
        .iter()
        .filter(|p| app.is_project_running(&p.id))
        .count();
    let filtered_len = app.filtered_project_indices.len();

    let mut page = div()
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .p_6()
        .gap_5();

    // Header with single primary focal CTA (PRD: 1 primary action per screen)
    page = page.child(
        div()
            .flex()
            .items_end()
            .justify_between()
            .gap_4()
            .flex_wrap()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(ty.title))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.text_primary)
                            .child(tr(loc, "nav.projects")),
                    )
                    .child(
                        div()
                            .text_size(px(ty.body))
                            .text_color(pal.text_secondary)
                            .child(tr(loc, "library.subtitle")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(secondary_button(
                        "lib-refresh-btn",
                        tr(loc, "action.refresh"),
                        false,
                        false,
                        pal,
                        ty,
                        cx.listener(|this, _, _, cx| {
                            this.refresh_snapshot(cx);
                        }),
                    ))
                    .child(primary_button(
                        "lib-import-btn",
                        tr(loc, "library.import_btn"),
                        !app.daemon_connected,
                        pal,
                        ty,
                        cx.listener(|this, _, window, cx| {
                            this.open_import_dialog(window, cx);
                        }),
                    )),
            ),
    );

    // Search input + filter tabs
    page = page.child(
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .flex_wrap()
            .child(
                div()
                    .flex_1()
                    .min_w(px(360.0))
                    .max_w(px(640.0))
                    .child(app.library_search_input.clone()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(secondary_button(
                        "tab-flt-all",
                        format!("{} ({total_all})", tr(loc, "library.tab.all")),
                        app.library_filter == LibraryFilter::All,
                        true,
                        pal,
                        ty,
                        cx.listener(|this, _, _, cx| {
                            this.library_filter = LibraryFilter::All;
                            this.rebuild_project_filter(cx);
                            cx.notify();
                        }),
                    ))
                    .child(secondary_button(
                        "tab-flt-trusted",
                        format!("{} ({total_trusted})", tr(loc, "library.tab.trusted")),
                        app.library_filter == LibraryFilter::Trusted,
                        true,
                        pal,
                        ty,
                        cx.listener(|this, _, _, cx| {
                            this.library_filter = LibraryFilter::Trusted;
                            this.rebuild_project_filter(cx);
                            cx.notify();
                        }),
                    ))
                    .child(secondary_button(
                        "tab-flt-untrusted",
                        format!("{} ({total_untrusted})", tr(loc, "library.tab.untrusted")),
                        app.library_filter == LibraryFilter::Untrusted,
                        true,
                        pal,
                        ty,
                        cx.listener(|this, _, _, cx| {
                            this.library_filter = LibraryFilter::Untrusted;
                            this.rebuild_project_filter(cx);
                            cx.notify();
                        }),
                    ))
                    .child(secondary_button(
                        "tab-flt-running",
                        format!("{} ({total_running})", tr(loc, "library.tab.running")),
                        app.library_filter == LibraryFilter::Running,
                        true,
                        pal,
                        ty,
                        cx.listener(|this, _, _, cx| {
                            this.library_filter = LibraryFilter::Running;
                            this.rebuild_project_filter(cx);
                            cx.notify();
                        }),
                    )),
            ),
    );

    // State 1: Loading skeleton (UX-01)
    if app.loading_library {
        return page.child(skeleton_rows(tr(loc, "library.loading"), 5, pal, ty));
    }

    // State 2: Daemon disconnected error state with expandable technical details (UX-12)
    if !app.daemon_connected {
        let tech_detail = app
            .daemon_error
            .as_ref()
            .map(|e| e.technical_detail.clone())
            .unwrap_or_default();
        return page.child(
            div()
                .p_6()
                .rounded(px(8.0))
                .border_1()
                .border_color(pal.error_border)
                .bg(pal.error_bg)
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(ty.subhead))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.error)
                        .child(icon_svg("icons/blocked.svg", 20.0, pal.error))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(tr(loc, "daemon.disconnected.title")),
                        ),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(ty.body))
                        .text_color(pal.text_primary)
                        .child(tr(loc, "daemon.disconnected.desc")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .pt_1()
                        .child(primary_button(
                            "daemon-reconnect-btn",
                            tr(loc, "daemon.disconnected.retry"),
                            false,
                            pal,
                            ty,
                            cx.listener(|this, _, _, cx| {
                                this.loading_library = true;
                                cx.notify();
                                this.refresh_snapshot(cx);
                            }),
                        ))
                        .child(secondary_button(
                            "daemon-detail-toggle",
                            tr(loc, "daemon.disconnected.details"),
                            app.show_error_detail,
                            false,
                            pal,
                            ty,
                            cx.listener(|this, _, _, cx| {
                                this.show_error_detail = !this.show_error_detail;
                                cx.notify();
                            }),
                        )),
                )
                .when(app.show_error_detail && !tech_detail.is_empty(), |el| {
                    el.child(
                        inset_card(pal)
                            .p_3()
                            .overflow_hidden()
                            .font_family("IBM Plex Mono")
                            .text_size(px(ty.meta))
                            .text_color(pal.text_secondary)
                            .child(tech_detail),
                    )
                }),
        );
    }

    // State 3: Empty workspace
    if app.projects.is_empty() {
        return page.child(
            surface_card(pal)
                .p_8()
                .items_center()
                .gap_3()
                .child(icon_svg("icons/folder.svg", 24.0, pal.text_muted))
                .child(
                    div()
                        .text_size(px(ty.subhead))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_primary)
                        .child(tr(loc, "library.empty.title")),
                )
                .child(
                    div()
                        .max_w(px(460.0))
                        .text_center()
                        .text_size(px(ty.body))
                        .text_color(pal.text_secondary)
                        .child(tr(loc, "library.empty.desc")),
                )
                .child(primary_button(
                    "empty-import-btn",
                    tr(loc, "library.import_btn"),
                    false,
                    pal,
                    ty,
                    cx.listener(|this, _, window, cx| {
                        this.open_import_dialog(window, cx);
                    }),
                )),
        );
    }

    // State 4: Empty search/filter match
    if filtered_len == 0 {
        return page.child(
            surface_card(pal)
                .p_8()
                .items_center()
                .gap_3()
                .child(icon_svg("icons/search.svg", 24.0, pal.text_muted))
                .child(
                    div()
                        .text_size(px(ty.subhead))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_primary)
                        .child(tr(loc, "library.search_empty.title")),
                )
                .child(
                    div()
                        .max_w(px(460.0))
                        .text_center()
                        .text_size(px(ty.body))
                        .text_color(pal.text_secondary)
                        .child(tr(loc, "library.search_empty.desc")),
                )
                .child(secondary_button(
                    "clear-lib-filters",
                    tr(loc, "library.clear_filters"),
                    false,
                    false,
                    pal,
                    ty,
                    cx.listener(|this, _, _, cx| {
                        this.library_filter = LibraryFilter::All;
                        this.library_search_input.update(cx, |i, cx| i.clear(cx));
                        this.rebuild_project_filter(cx);
                        cx.notify();
                    }),
                )),
        );
    }

    // State 5: Dense virtualized row list (supports 10,000+ rows, UX-06)
    page.child(
        surface_card(pal)
            .flex_1()
            .overflow_hidden()
            .child(
                div()
                    .px_4()
                    .py_2()
                    .border_b_1()
                    .border_color(pal.divider)
                    .flex()
                    .items_center()
                    .gap_4()
                    .text_size(px(ty.meta))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(pal.text_muted)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(tr(loc, "library.col.project")),
                    )
                    .child(
                        div()
                            .w(px(120.0))
                            .flex_shrink_0()
                            .child(tr(loc, "library.col.runtime")),
                    )
                    .child(
                        div()
                            .w(px(210.0))
                            .flex_shrink_0()
                            .child(tr(loc, "library.col.trust")),
                    )
                    .child(
                        div()
                            .w(px(170.0))
                            .flex_shrink_0()
                            .child(tr(loc, "library.col.last_run")),
                    )
                    .child(
                        div()
                            .w(px(44.0))
                            .flex_shrink_0()
                            .child(tr(loc, "library.col.action")),
                    ),
            )
            .child(
                div().flex_1().overflow_hidden().child(
                    uniform_list(
                        "library-projects-list",
                        filtered_len,
                        cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                            let mut rows = Vec::with_capacity(range.len());
                            for ix in range {
                                let Some(&orig_idx) = this.filtered_project_indices.get(ix) else {
                                    continue;
                                };
                                let project = this.projects[orig_idx].clone();
                                let pid_open = project.id.clone();
                                let proj_play = project.clone();
                                let is_running = this.is_project_running(&project.id);
                                let is_blocked = project.trust_level == TrustLevel::Blocked;
                                let runtime_label = format_runtime(&project.detected_runtime_json);
                                let last_run = project
                                    .last_run_at
                                    .clone()
                                    .unwrap_or_else(|| tr(loc, "library.never_run").to_string());
                                let origin_sub = project
                                    .origin_url
                                    .clone()
                                    .unwrap_or_else(|| project.root_path.clone());
                                let iso_mode = this.project_isolation_mode(&project);

                                rows.push(
                                    div()
                                        .id(("lib-row", ix))
                                        .h(px(ty.row_height))
                                        .px_4()
                                        .border_b_1()
                                        .border_color(pal.divider)
                                        .flex()
                                        .items_center()
                                        .gap_4()
                                        .hover(move |s| s.bg(pal.surface_hover))
                                        .child(
                                            div()
                                                .id(("lib-open", ix))
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.open_project(
                                                        pid_open.clone(),
                                                        ProjectTab::Terminal,
                                                        cx,
                                                    );
                                                }))
                                                .flex()
                                                .flex_col()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap_2()
                                                        .child(
                                                            div()
                                                                .text_size(px(ty.body))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(pal.text_primary)
                                                                .child(project.name.clone()),
                                                        )
                                                        .when(is_running, |el| {
                                                            el.child(isolation_badge(
                                                                iso_mode, None, loc, pal, ty,
                                                            ))
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .font_family("IBM Plex Mono")
                                                        .text_size(px(ty.meta))
                                                        .text_color(pal.text_muted)
                                                        .child(origin_sub),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .w(px(120.0))
                                                .flex_shrink_0()
                                                .font_family("IBM Plex Mono")
                                                .text_size(px(ty.meta))
                                                .text_color(pal.text_secondary)
                                                .child(runtime_label),
                                        )
                                        .child(div().w(px(210.0)).flex_shrink_0().child(
                                            trust_badge(
                                                project.trust_level,
                                                project.trust_needs_reconfirm,
                                                loc,
                                                pal,
                                                ty,
                                            ),
                                        ))
                                        .child(
                                            div()
                                                .w(px(170.0))
                                                .flex_shrink_0()
                                                .font_family("IBM Plex Mono")
                                                .text_size(px(ty.meta))
                                                .text_color(pal.text_secondary)
                                                .child(last_run),
                                        )
                                        .child(
                                            div()
                                                .w(px(44.0))
                                                .flex_shrink_0()
                                                .flex()
                                                .justify_end()
                                                .child(play_stop_button(
                                                    ("lib-play", ix),
                                                    is_running,
                                                    is_blocked,
                                                    32.0,
                                                    pal,
                                                    cx.listener(move |this, _, _, cx| {
                                                        this.trigger_project_play_stop(
                                                            &proj_play, cx,
                                                        );
                                                    }),
                                                )),
                                        ),
                                );
                            }
                            rows
                        }),
                    )
                    .size_full(),
                ),
            ),
    )
}

fn format_runtime(raw_json: &Option<String>) -> String {
    let Some(raw) = raw_json else {
        return "-".to_string();
    };
    if let Ok(det) = serde_json::from_str::<DetectionResult>(raw) {
        if let Some(rt) = det.runtime {
            return match det.version {
                Some(v) => format!("{} {v}", rt.as_str()),
                None => rt.as_str().to_string(),
            };
        }
    }
    "-".to_string()
}
