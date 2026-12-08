use craterun_core::{DefaultMode, FindingSeverity, IsolationLevel, Locale, TrustLevel};
use craterun_i18n::tr;
use gpui::{ClipboardItem, Context, Div, FontWeight, SharedString, Stateful, div, prelude::*, px};

use crate::app_state::{ConfirmAction, CrateRunApp, ModalKind, TrustDialogChoice};
use crate::assets::icon_svg;
use crate::components::ui::{
    danger_button, isolation_badge, primary_button, secondary_button, trust_badge,
};
use crate::theme::{Palette, TypeScale};
use crate::validation::preview_repo_input;

pub fn render_modal_overlay(
    app: &CrateRunApp,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Option<Stateful<Div>> {
    let modal = app.modal.as_ref()?;
    let content = match modal {
        ModalKind::ImportRepo => render_import_modal(app, pal, ty, cx),
        ModalKind::TrustDecision { project_id, choice } => {
            render_trust_modal(app, project_id, *choice, pal, ty, cx)
        }
        ModalKind::RunPreview {
            project_id,
            mode,
            loading,
            preview,
            error,
            show_all_findings,
        } => render_preview_modal(
            app,
            project_id,
            mode,
            *loading,
            preview.as_ref(),
            error.as_ref(),
            *show_all_findings,
            pal,
            ty,
            cx,
        ),
        ModalKind::Onboarding { step } => render_onboarding_modal(app, *step, pal, ty, cx),
        ModalKind::CommandPalette { selected_index } => {
            render_palette_modal(app, *selected_index, pal, ty, cx)
        }
        ModalKind::Shortcuts => render_shortcuts_modal(app, pal, ty, cx),
        ModalKind::Confirm(action) => render_confirm_modal(app, action, pal, ty, cx),
        ModalKind::ErrorDetail { summary, detail } => {
            render_error_detail_modal(app, summary, detail, pal, ty, cx)
        }
    };

    Some(
        div()
            .id("modal-backdrop")
            .absolute()
            .inset_0()
            .bg(pal.backdrop)
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .on_click(cx.listener(|this, _, _, cx| {
                if !this.import_in_progress {
                    this.modal = None;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .id("modal-card-stop")
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(content),
            ),
    )
}

fn modal_frame(
    title: String,
    description: Option<String>,
    width_px: f32,
    pal: Palette,
    ty: TypeScale,
    body: Div,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    div()
        .w(px(width_px))
        .max_w_full()
        .max_h(px(720.0))
        .rounded(px(12.0))
        .border_1()
        .border_color(pal.border_control)
        .bg(pal.surface)
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(
            div()
                .px_6()
                .py_4()
                .border_b_1()
                .border_color(pal.divider)
                .flex()
                .items_start()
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
                                .text_size(px(ty.subhead))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.text_primary)
                                .child(title),
                        )
                        .when_some(description, |el, desc| {
                            el.child(
                                div()
                                    .text_size(px(ty.body))
                                    .text_color(pal.text_secondary)
                                    .child(desc),
                            )
                        }),
                )
                .child(
                    div()
                        .id("modal-close-x")
                        .flex_shrink_0()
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
                            if !this.import_in_progress {
                                this.modal = None;
                                cx.notify();
                            }
                        }))
                        .child(icon_svg("icons/close.svg", 16.0, pal.text_secondary)),
                ),
        )
        .child(
            div()
                .id("modal-body-scroll")
                .overflow_y_scroll()
                .p_6()
                .child(body),
        )
}

fn render_import_modal(
    app: &CrateRunApp,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    let loc = app.locale;
    let raw_url = app.import_url_input.read(cx).value().to_string();
    let preview = preview_repo_input(&raw_url);

    let mut checks_col = div()
        .p_3()
        .rounded(px(8.0))
        .border_1()
        .border_color(pal.divider)
        .bg(pal.bg)
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .text_size(px(ty.meta))
                .font_weight(FontWeight::MEDIUM)
                .text_color(pal.text_muted)
                .child(tr(loc, "import.checks_title")),
        );
    for chk in &preview.checks {
        let color = if chk.passed {
            pal.trusted
        } else if raw_url.trim().is_empty() {
            pal.text_muted
        } else {
            pal.error
        };
        checks_col = checks_col.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(ty.meta))
                .text_color(if chk.passed {
                    pal.text_primary
                } else {
                    pal.text_secondary
                })
                .child(div().flex_shrink_0().child(icon_svg(
                    if chk.passed {
                        "icons/check.svg"
                    } else {
                        "icons/info.svg"
                    },
                    14.0,
                    color,
                )))
                .child(div().flex_1().min_w_0().child(tr(loc, chk.key))),
        );
    }

    let body = div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_size(px(ty.body))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.text_primary)
                        .child(tr(loc, "import.url_label")),
                )
                .child(div().w_full().child(app.import_url_input.clone())),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_size(px(ty.body))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.text_primary)
                        .child(tr(loc, "import.name_label")),
                )
                .child(div().w_full().child(app.import_name_input.clone())),
        )
        .child(checks_col)
        .when_some(preview.clone_argv_preview.clone(), |el, cmd| {
            el.child(
                div()
                    .p_3()
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(pal.divider)
                    .bg(pal.bg)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(ty.meta))
                            .text_color(pal.text_muted)
                            .child(tr(loc, "import.command_label")),
                    )
                    .child(
                        div()
                            .font_family("IBM Plex Mono")
                            .text_size(px(ty.meta))
                            .text_color(pal.text_primary)
                            .child(format!("$ {cmd}")),
                    ),
            )
        })
        .when(app.import_in_progress, |el| {
            el.child(
                div()
                    .p_3()
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(pal.sandbox_border)
                    .bg(pal.sandbox_bg)
                    .text_color(pal.sandbox)
                    .text_size(px(ty.meta))
                    .child(tr(loc, "import.progress")),
            )
        })
        .when_some(app.import_error.clone(), |el, err_msg| {
            el.child(
                div()
                    .p_3()
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(pal.error_border)
                    .bg(pal.error_bg)
                    .text_color(pal.error)
                    .text_size(px(ty.meta))
                    .child(err_msg),
            )
        })
        .child(
            div()
                .w_full()
                .p_3()
                .rounded(px(8.0))
                .border_1()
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
                .child(div().flex_1().min_w_0().child(tr(loc, "import.notice"))),
        )
        .child(
            div()
                .pt_2()
                .border_t_1()
                .border_color(pal.divider)
                .flex()
                .items_center()
                .justify_end()
                .gap_4()
                .child(secondary_button(
                    "import-cancel-btn",
                    tr(loc, "action.cancel"),
                    false,
                    false,
                    pal,
                    ty,
                    cx.listener(|this, _, _, cx| {
                        this.import_in_progress = false;
                        this.modal = None;
                        cx.notify();
                    }),
                ))
                .child(primary_button(
                    "import-submit-btn",
                    tr(loc, "import.submit"),
                    !preview.valid || app.import_in_progress,
                    pal,
                    ty,
                    cx.listener(|this, _, _, cx| {
                        this.submit_import_repo(cx);
                    }),
                )),
        );

    modal_frame(
        tr(loc, "import.title").to_string(),
        Some(tr(loc, "import.desc").to_string()),
        620.0,
        pal,
        ty,
        body,
        cx,
    )
}

fn render_trust_modal(
    app: &CrateRunApp,
    project_id: &str,
    choice: Option<TrustDialogChoice>,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    let loc = app.locale;
    let proj = app.projects.iter().find(|p| p.id == project_id);
    let proj_name = proj.map(|p| p.name.as_str()).unwrap_or(project_id);
    let current_trust = proj.map(|p| p.trust_level).unwrap_or(TrustLevel::Untrusted);
    let sb_available = app.sandbox.as_ref().is_some_and(|s| s.available);

    let option_card = |id: &'static str,
                       opt: TrustDialogChoice,
                       icon: &'static str,
                       title_key: &'static str,
                       desc_key: &'static str,
                       accent: gpui::Rgba,
                       accent_bg: gpui::Rgba,
                       disabled: bool,
                       cx: &mut Context<CrateRunApp>| {
        let selected = choice == Some(opt);
        let mut card = div()
            .id(SharedString::from(id))
            .p_4()
            .rounded(px(8.0))
            .border_1()
            .border_color(if selected { accent } else { pal.border_control })
            .bg(if selected { accent_bg } else { pal.bg })
            .w_full()
            .flex()
            .items_start()
            .gap_3()
            .child(
                div()
                    .flex_shrink_0()
                    .pt(px(2.0))
                    .child(icon_svg(icon, 18.0, accent)),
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
                            .text_size(px(ty.body))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.text_primary)
                            .child(tr(loc, title_key)),
                    )
                    .child(
                        div()
                            .text_size(px(ty.meta))
                            .text_color(pal.text_secondary)
                            .child(tr(loc, desc_key)),
                    ),
            );
        if disabled {
            card = card.opacity(0.45);
        } else {
            card = card
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(ModalKind::TrustDecision { choice: ch, .. }) = &mut this.modal {
                        *ch = Some(opt);
                        cx.notify();
                    }
                }));
        }
        card
    };

    let confirm_label = match choice {
        Some(TrustDialogChoice::Sandbox) => tr(loc, "trust_dialog.confirm_sandbox"),
        Some(TrustDialogChoice::ReadOnly) => tr(loc, "trust_dialog.confirm_readonly"),
        Some(TrustDialogChoice::Host) => tr(loc, "trust_dialog.confirm_host"),
        Some(TrustDialogChoice::Block) => tr(loc, "trust_dialog.confirm_block"),
        Some(TrustDialogChoice::Untrust) => tr(loc, "trust_dialog.confirm_untrust"),
        None => tr(loc, "trust_dialog.select_first"),
    };

    let body = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .w_full()
                .p_3()
                .rounded(px(8.0))
                .border_1()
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
                .child(div().flex_1().min_w_0().child(if sb_available {
                    tr(loc, "trust_dialog.warning")
                } else {
                    tr(loc, "sandbox.status.readonly_only")
                })),
        )
        .child(option_card(
            "trust-opt-sandbox",
            TrustDialogChoice::Sandbox,
            "icons/sandbox.svg",
            "trust_dialog.opt_sandbox.title",
            "trust_dialog.opt_sandbox.desc",
            pal.sandbox,
            pal.sandbox_bg,
            !sb_available,
            cx,
        ))
        .child(option_card(
            "trust-opt-readonly",
            TrustDialogChoice::ReadOnly,
            "icons/info.svg",
            "trust_dialog.opt_readonly.title",
            "trust_dialog.opt_readonly.desc",
            pal.text_primary,
            pal.surface_hover,
            false,
            cx,
        ))
        // Visually separated elevation / destructive choices (UX-04)
        .child(
            div()
                .pt_2()
                .border_t_1()
                .border_color(pal.divider)
                .flex()
                .flex_col()
                .gap_2()
                .when(current_trust != TrustLevel::Blocked, |el| {
                    el.child(option_card(
                        "trust-opt-host",
                        TrustDialogChoice::Host,
                        "icons/trusted.svg",
                        "trust_dialog.opt_host.title",
                        "trust_dialog.opt_host.desc",
                        pal.warning,
                        pal.warning_bg,
                        false,
                        cx,
                    ))
                })
                .when(current_trust == TrustLevel::Trusted, |el| {
                    el.child(option_card(
                        "trust-opt-untrust",
                        TrustDialogChoice::Untrust,
                        "icons/untrusted.svg",
                        "trust_dialog.opt_untrust.title",
                        "trust_dialog.opt_untrust.desc",
                        pal.warning,
                        pal.warning_bg,
                        false,
                        cx,
                    ))
                })
                .child(option_card(
                    "trust-opt-block",
                    TrustDialogChoice::Block,
                    "icons/blocked.svg",
                    "trust_dialog.opt_block.title",
                    "trust_dialog.opt_block.desc",
                    pal.error,
                    pal.error_bg,
                    false,
                    cx,
                )),
        )
        .child(
            div()
                .pt_3()
                .border_t_1()
                .border_color(pal.divider)
                .flex()
                .items_center()
                .justify_between()
                .gap_4()
                .child(secondary_button(
                    "trust-cancel-btn",
                    tr(loc, "action.cancel"),
                    false,
                    false,
                    pal,
                    ty,
                    cx.listener(|this, _, _, cx| {
                        this.modal = None;
                        cx.notify();
                    }),
                ))
                .child(primary_button(
                    "trust-confirm-btn",
                    confirm_label,
                    choice.is_none(),
                    pal,
                    ty,
                    cx.listener(|this, _, _, cx| {
                        this.confirm_trust_decision(cx);
                    }),
                )),
        );

    modal_frame(
        format!("{}: {proj_name}", tr(loc, "trust_dialog.title")),
        None,
        620.0,
        pal,
        ty,
        body,
        cx,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_preview_modal(
    app: &CrateRunApp,
    project_id: &str,
    mode: &str,
    loading: bool,
    preview: Option<&crate::ipc_client::RunPreviewPayload>,
    error: Option<&crate::ipc_client::IpcCallError>,
    show_all_findings: bool,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    let loc = app.locale;
    let proj = app.projects.iter().find(|p| p.id == project_id);
    let proj_name = proj.map(|p| p.name.as_str()).unwrap_or(project_id);
    let trust = proj.map(|p| p.trust_level).unwrap_or(TrustLevel::Untrusted);
    let iso_mode = if let Some(pv) = preview {
        match pv.isolation_level {
            IsolationLevel::HostEnv => DefaultMode::Host,
            IsolationLevel::Container | IsolationLevel::Microvm => DefaultMode::Sandbox,
        }
    } else if mode == "host" {
        DefaultMode::Host
    } else {
        DefaultMode::Sandbox
    };

    let mut body = div().flex().flex_col().gap_4().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(trust_badge(trust, false, loc, pal, ty))
            .child(isolation_badge(iso_mode, None, loc, pal, ty)),
    );

    if loading {
        body = body.child(
            div()
                .p_4()
                .rounded(px(8.0))
                .border_1()
                .border_color(pal.divider)
                .bg(pal.bg)
                .text_size(px(ty.body))
                .text_color(pal.text_secondary)
                .child(tr(loc, "preview.loading")),
        );
    } else if let Some(err) = error {
        body = body.child(
            div()
                .p_4()
                .rounded(px(8.0))
                .border_1()
                .border_color(pal.error_border)
                .bg(pal.error_bg)
                .text_color(pal.error)
                .text_size(px(ty.body))
                .flex()
                .flex_col()
                .gap_2()
                .child(err.summary.clone())
                .child(
                    div()
                        .font_family("IBM Plex Mono")
                        .text_size(px(ty.meta))
                        .child(err.technical_detail.clone()),
                ),
        );
    } else if let Some(pv) = preview {
        let mut steps_box = div()
            .rounded(px(8.0))
            .border_1()
            .border_color(pal.divider)
            .bg(pal.bg)
            .flex()
            .flex_col();
        for (idx, step) in pv.steps.iter().enumerate() {
            steps_box = steps_box.child(
                div()
                    .p_3()
                    .when(idx > 0, |el| el.border_t_1().border_color(pal.divider))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(ty.meta))
                            .text_color(pal.text_muted)
                            .child(format!("{}. {}", idx + 1, step.phase.as_str())),
                    )
                    .child(
                        div()
                            .font_family("IBM Plex Mono")
                            .text_size(px(ty.body))
                            .text_color(pal.text_primary)
                            .child(format!("$ {}", step.command.join(" "))),
                    )
                    .when_some(step.note.clone(), |el, note| {
                        el.child(
                            div()
                                .text_size(px(ty.meta))
                                .text_color(pal.warning)
                                .child(note),
                        )
                    }),
            );
        }

        let total_findings = pv.findings.len();
        let shown_limit = if show_all_findings { total_findings } else { 5 };

        let mut findings_section = div().flex().flex_col().gap_2().child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(ty.meta))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_muted)
                        .child(format!(
                            "{} ({total_findings})",
                            tr(loc, "preview.findings_title")
                        )),
                )
                .when(total_findings > 5, |el| {
                    el.child(secondary_button(
                        "pv-toggle-findings",
                        if show_all_findings {
                            tr(loc, "preview.collapse").to_string()
                        } else {
                            format!("{} ({total_findings})", tr(loc, "preview.show_all"))
                        },
                        false,
                        true,
                        pal,
                        ty,
                        cx.listener(|this, _, _, cx| {
                            if let Some(ModalKind::RunPreview {
                                show_all_findings: flag,
                                ..
                            }) = &mut this.modal
                            {
                                *flag = !*flag;
                                cx.notify();
                            }
                        }),
                    ))
                }),
        );

        if total_findings == 0 {
            findings_section = findings_section.child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(pal.divider)
                    .bg(pal.bg)
                    .flex()
                    .items_start()
                    .gap_2()
                    .text_size(px(ty.body))
                    .text_color(pal.text_secondary)
                    .child(div().flex_shrink_0().pt(px(2.0)).child(icon_svg(
                        "icons/info.svg",
                        16.0,
                        pal.sandbox,
                    )))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(tr(loc, "preview.zero_findings")),
                    ),
            );
        } else {
            let mut list = div()
                .rounded(px(8.0))
                .border_1()
                .border_color(pal.divider)
                .bg(pal.bg)
                .flex()
                .flex_col();
            for (idx, f) in pv.findings.iter().take(shown_limit).enumerate() {
                let col = match f.severity {
                    FindingSeverity::High => pal.error,
                    FindingSeverity::Medium | FindingSeverity::Low => pal.warning,
                    FindingSeverity::Info => pal.sandbox,
                };
                let loc_str = match (&f.file_path, f.line) {
                    (Some(p), Some(ln)) => format!("{p}:{ln}"),
                    (Some(p), None) => p.clone(),
                    _ => "-".to_string(),
                };
                list = list.child(
                    div()
                        .p_3()
                        .when(idx > 0, |el| el.border_t_1().border_color(pal.divider))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .font_family("IBM Plex Mono")
                                .text_size(px(ty.meta))
                                .child(div().text_color(col).child(f.rule_id.clone()))
                                .child(div().text_color(pal.text_muted).child(loc_str)),
                        )
                        .child(
                            div()
                                .text_size(px(ty.meta))
                                .text_color(pal.text_primary)
                                .child(f.message.clone()),
                        ),
                );
            }
            findings_section = findings_section.child(list);
        }
        findings_section = findings_section.child(
            div()
                .text_size(px(ty.meta))
                .text_color(pal.text_muted)
                .child(tr(loc, "disclaimer.scan")),
        );

        body = body
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(ty.meta))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.text_muted)
                            .child(tr(loc, "preview.steps_title")),
                    )
                    .child(steps_box),
            )
            .child(findings_section);
    }

    let start_label = if mode == "host" {
        tr(loc, "preview.start_host")
    } else {
        tr(loc, "preview.start_sandbox")
    };
    body = body.child(
        div()
            .pt_3()
            .border_t_1()
            .border_color(pal.divider)
            .flex()
            .items_center()
            .justify_end()
            .gap_4()
            .child(secondary_button(
                "pv-cancel-btn",
                tr(loc, "action.cancel"),
                false,
                false,
                pal,
                ty,
                cx.listener(|this, _, _, cx| {
                    this.modal = None;
                    cx.notify();
                }),
            ))
            .child(primary_button(
                "pv-start-btn",
                start_label,
                preview.is_none() || loading,
                pal,
                ty,
                cx.listener(|this, _, _, cx| {
                    this.confirm_start_run(cx);
                }),
            )),
    );

    modal_frame(
        format!("{}: {proj_name}", tr(loc, "preview.title")),
        Some(tr(loc, "preview.desc").to_string()),
        680.0,
        pal,
        ty,
        body,
        cx,
    )
}

fn render_onboarding_modal(
    app: &CrateRunApp,
    step: u8,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    let loc = app.locale;
    let (title_key, desc_key, skip_key) = match step {
        1 => (
            "onboarding.s1.title",
            "onboarding.s1.desc",
            "onboarding.s1.skip_note",
        ),
        2 => (
            "onboarding.s2.title",
            "onboarding.s2.desc",
            "onboarding.s2.skip_note",
        ),
        _ => (
            "onboarding.s3.title",
            "onboarding.s3.desc",
            "onboarding.s3.skip_note",
        ),
    };

    let mut body = div().flex().flex_col().gap_4().child(
        div()
            .flex()
            .gap_2()
            .child(div().flex_1().h(px(6.0)).rounded(px(4.0)).bg(if step >= 1 {
                pal.text_primary
            } else {
                pal.divider
            }))
            .child(div().flex_1().h(px(6.0)).rounded(px(4.0)).bg(if step >= 2 {
                pal.text_primary
            } else {
                pal.divider
            }))
            .child(div().flex_1().h(px(6.0)).rounded(px(4.0)).bg(if step >= 3 {
                pal.text_primary
            } else {
                pal.divider
            })),
    );

    if step == 1 {
        body = body.child(
            div()
                .flex()
                .gap_3()
                .child(secondary_button(
                    "onb-lang-id",
                    "Bahasa Indonesia",
                    loc == Locale::Id,
                    false,
                    pal,
                    ty,
                    cx.listener(|this, _, _, cx| {
                        this.set_locale(Locale::Id, cx);
                    }),
                ))
                .child(secondary_button(
                    "onb-lang-en",
                    "English",
                    loc == Locale::En,
                    false,
                    pal,
                    ty,
                    cx.listener(|this, _, _, cx| {
                        this.set_locale(Locale::En, cx);
                    }),
                )),
        );
    } else if step == 2 {
        let sb_line = match &app.sandbox {
            Some(sb) if sb.available => format!(
                "{} {} ({})",
                sb.engine.as_deref().unwrap_or("container"),
                sb.version.as_deref().unwrap_or(""),
                sb.isolation_level
            ),
            Some(sb) => sb
                .reason
                .clone()
                .unwrap_or_else(|| tr(loc, "sandbox.status.unavailable").to_string()),
            None => tr(loc, "sandbox.status.checking").to_string(),
        };
        body = body.child(
            div()
                .p_4()
                .rounded(px(8.0))
                .border_1()
                .border_color(pal.divider)
                .bg(pal.bg)
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .font_family("IBM Plex Mono")
                        .text_size(px(ty.body))
                        .text_color(pal.sandbox)
                        .child(sb_line),
                )
                .child(
                    div()
                        .text_size(px(ty.meta))
                        .text_color(pal.text_muted)
                        .child(tr(loc, "disclaimer.sandbox")),
                ),
        );
    } else {
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(trust_badge(TrustLevel::Trusted, false, loc, pal, ty))
                .child(isolation_badge(DefaultMode::Sandbox, None, loc, pal, ty))
                .child(trust_badge(TrustLevel::Untrusted, false, loc, pal, ty))
                .child(trust_badge(TrustLevel::Blocked, false, loc, pal, ty)),
        );
    }

    body = body
        .child(
            div()
                .text_size(px(ty.meta))
                .text_color(pal.text_muted)
                .child(tr(loc, skip_key)),
        )
        .child(
            div()
                .pt_3()
                .border_t_1()
                .border_color(pal.divider)
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(secondary_button(
                    "onb-skip-btn",
                    tr(loc, "onboarding.skip"),
                    false,
                    false,
                    pal,
                    ty,
                    cx.listener(|this, _, _, cx| {
                        this.persist_setting("ui.onboarding_done", serde_json::json!(true), cx);
                        this.modal = None;
                        cx.notify();
                    }),
                ))
                .child(
                    div()
                        .flex()
                        .gap_3()
                        .when(step > 1, |el| {
                            el.child(secondary_button(
                                "onb-back-btn",
                                tr(loc, "onboarding.back"),
                                false,
                                false,
                                pal,
                                ty,
                                cx.listener(move |this, _, _, cx| {
                                    this.modal = Some(ModalKind::Onboarding {
                                        step: step.saturating_sub(1).max(1),
                                    });
                                    cx.notify();
                                }),
                            ))
                        })
                        .child(primary_button(
                            "onb-next-btn",
                            if step < 3 {
                                tr(loc, "onboarding.next")
                            } else {
                                tr(loc, "onboarding.finish")
                            },
                            false,
                            pal,
                            ty,
                            cx.listener(move |this, _, _, cx| {
                                if step < 3 {
                                    this.modal = Some(ModalKind::Onboarding { step: step + 1 });
                                } else {
                                    this.persist_setting(
                                        "ui.onboarding_done",
                                        serde_json::json!(true),
                                        cx,
                                    );
                                    this.modal = None;
                                }
                                cx.notify();
                            }),
                        )),
                ),
        );

    modal_frame(
        format!(
            "{} {step} {} 3: {}",
            tr(loc, "onboarding.step_of"),
            tr(loc, "onboarding.of"),
            tr(loc, title_key)
        ),
        Some(tr(loc, desc_key).to_string()),
        580.0,
        pal,
        ty,
        body,
        cx,
    )
}

fn render_palette_modal(
    app: &CrateRunApp,
    selected_index: usize,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    let loc = app.locale;
    let items = app.palette_items(cx);
    let mut list = div()
        .rounded(px(8.0))
        .border_1()
        .border_color(pal.divider)
        .bg(pal.bg)
        .flex()
        .flex_col();

    if items.is_empty() {
        list = list.child(
            div()
                .p_4()
                .text_size(px(ty.body))
                .text_color(pal.text_muted)
                .child(tr(loc, "palette.empty")),
        );
    } else {
        for (idx, (id, label, hint)) in items.into_iter().enumerate() {
            let active = idx == selected_index;
            let act_id = id.clone();
            list = list.child(
                div()
                    .id(("pal-item", idx))
                    .min_h(px(40.0))
                    .px_3()
                    .py_2()
                    .when(idx > 0, |el| el.border_t_1().border_color(pal.divider))
                    .bg(if active { pal.surface_hover } else { pal.bg })
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.surface_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.run_palette_action(&act_id, Some(window), cx);
                    }))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(ty.body))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.text_primary)
                            .child(label),
                    )
                    .child(
                        div()
                            .font_family("IBM Plex Mono")
                            .text_size(px(ty.meta))
                            .text_color(pal.text_muted)
                            .child(hint),
                    ),
            );
        }
    }

    let body = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(div().w_full().child(app.palette_input.clone()))
        .child(list);

    modal_frame(
        tr(loc, "palette.title").to_string(),
        None,
        540.0,
        pal,
        ty,
        body,
        cx,
    )
}

fn render_shortcuts_modal(
    app: &CrateRunApp,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    let loc = app.locale;
    let keys = [
        ("Ctrl K", "shortcuts.palette"),
        ("Ctrl /", "shortcuts.help"),
        ("Ctrl Enter", "shortcuts.preview"),
        ("Esc", "shortcuts.escape"),
        ("Tab / Shift+Tab", "shortcuts.tab"),
    ];
    let mut body = div().flex().flex_col().gap_2();
    for (combo, key) in keys {
        body = body.child(
            div()
                .py_2()
                .border_b_1()
                .border_color(pal.divider)
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .text_size(px(ty.body))
                        .text_color(pal.text_secondary)
                        .child(tr(loc, key)),
                )
                .child(
                    div()
                        .px_2()
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(pal.border_control)
                        .bg(pal.bg)
                        .font_family("IBM Plex Mono")
                        .text_size(px(ty.meta))
                        .text_color(pal.text_primary)
                        .child(combo),
                ),
        );
    }
    modal_frame(
        tr(loc, "shortcuts.title").to_string(),
        None,
        480.0,
        pal,
        ty,
        body,
        cx,
    )
}

fn render_confirm_modal(
    app: &CrateRunApp,
    action: &ConfirmAction,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    let loc = app.locale;
    let (title, message, verb) = match action {
        ConfirmAction::RemoveProject { name, .. } => (
            format!("{}: {name}", tr(loc, "project.remove")),
            tr(loc, "project.remove.confirm").to_string(),
            tr(loc, "project.remove"),
        ),
        ConfirmAction::DeleteFile { path, .. } => (
            format!("{}: {path}", tr(loc, "action.delete")),
            tr(loc, "files.delete_confirm").to_string(),
            tr(loc, "action.delete"),
        ),
        ConfirmAction::ShutdownDaemon => (
            tr(loc, "daemon.shutdown").to_string(),
            tr(loc, "daemon.shutdown.confirm").to_string(),
            tr(loc, "daemon.shutdown"),
        ),
    };

    let body = div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .text_size(px(ty.body))
                .text_color(pal.text_primary)
                .child(message),
        )
        .child(
            div()
                .pt_3()
                .border_t_1()
                .border_color(pal.divider)
                .flex()
                .items_center()
                .justify_between()
                .gap_4()
                .child(secondary_button(
                    "confirm-cancel-btn",
                    tr(loc, "action.cancel"),
                    false,
                    false,
                    pal,
                    ty,
                    cx.listener(|this, _, _, cx| {
                        this.modal = None;
                        cx.notify();
                    }),
                ))
                .child(danger_button(
                    "confirm-danger-btn",
                    verb,
                    false,
                    pal,
                    ty,
                    cx.listener(|this, _, _, cx| {
                        this.execute_confirmed_action(cx);
                    }),
                )),
        );

    modal_frame(title, None, 480.0, pal, ty, body, cx)
}

fn render_error_detail_modal(
    app: &CrateRunApp,
    summary: &str,
    detail: &str,
    pal: Palette,
    ty: TypeScale,
    cx: &mut Context<CrateRunApp>,
) -> Div {
    let loc = app.locale;
    let copy_payload = format!(
        "{summary}

{detail}"
    );

    let body = div()
        .w_full()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .w_full()
                .p_3()
                .rounded(px(8.0))
                .border_1()
                .border_color(pal.error_border)
                .bg(pal.error_bg)
                .flex()
                .items_start()
                .gap_2()
                .child(div().flex_shrink_0().pt(px(2.0)).child(icon_svg(
                    "icons/blocked.svg",
                    16.0,
                    pal.error,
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
                                .text_color(pal.error)
                                .child(tr(loc, "error_detail.summary_label")),
                        )
                        .child(
                            div()
                                .text_size(px(ty.body))
                                .text_color(pal.text_primary)
                                .child(summary.to_string()),
                        ),
                ),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(ty.meta))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_muted)
                        .child(tr(loc, "error_detail.detail_label")),
                )
                .child(
                    div()
                        .id("error-detail-scroll")
                        .w_full()
                        .max_h(px(260.0))
                        .overflow_y_scroll()
                        .p_3()
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(pal.divider)
                        .bg(pal.bg)
                        .font_family("IBM Plex Mono")
                        .text_size(px(ty.meta))
                        .text_color(pal.text_primary)
                        .child(detail.to_string()),
                ),
        )
        .child(
            div()
                .pt_3()
                .border_t_1()
                .border_color(pal.divider)
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(secondary_button(
                    "err-detail-copy-btn",
                    tr(loc, "error_detail.copy_btn"),
                    false,
                    false,
                    pal,
                    ty,
                    cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy_payload.clone()));
                        this.push_toast(
                            tr(this.locale, "error_detail.copied"),
                            crate::components::ui::ToastTone::Neutral,
                            cx,
                        );
                    }),
                ))
                .child(primary_button(
                    "err-detail-close-btn",
                    tr(loc, "action.close"),
                    false,
                    pal,
                    ty,
                    cx.listener(|this, _, _, cx| {
                        this.modal = None;
                        cx.notify();
                    }),
                )),
        );

    modal_frame(
        tr(loc, "error_detail.title").to_string(),
        None,
        620.0,
        pal,
        ty,
        body,
        cx,
    )
}
