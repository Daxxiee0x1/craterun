use craterun_i18n::tr;
use gpui::{Context, Div, FontWeight, div, prelude::*, px};

use crate::app_state::CrateRunApp;
use crate::assets::icon_svg;
use crate::components::ui::{
    inset_card, primary_button, secondary_button, surface_card, trust_badge,
};
use crate::syntax::{detect_language, render_highlighted_line};
use crate::theme::{Palette, TypeScale};

pub fn render_snippets(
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
        .gap_5();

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
                            .child(tr(loc, "snippets.title")),
                    )
                    .child(
                        div()
                            .text_size(px(ty.body))
                            .text_color(pal.text_secondary)
                            .child(tr(loc, "snippets.subtitle")),
                    ),
            )
            .child(primary_button(
                "snippet-new-toggle",
                if app.snippet_creating {
                    tr(loc, "action.cancel")
                } else {
                    tr(loc, "snippets.new_btn")
                },
                !app.daemon_connected,
                pal,
                ty,
                cx.listener(|this, _, _, cx| {
                    this.snippet_creating = !this.snippet_creating;
                    cx.notify();
                }),
            )),
    );

    // Optional create-snippet form (always starts Untrusted, FR-12)
    if app.snippet_creating {
        page = page.child(
            surface_card(pal)
                .p_4()
                .gap_3()
                .child(
                    div()
                        .text_size(px(ty.meta))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_primary)
                        .child(tr(loc, "snippets.new_btn")),
                )
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_3()
                        .flex_wrap()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(180.0))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(ty.meta))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(pal.text_secondary)
                                        .child(tr(loc, "snippets.field_name")),
                                )
                                .child(app.snippet_name_input.clone()),
                        )
                        .child(
                            div()
                                .w(px(160.0))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(ty.meta))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(pal.text_secondary)
                                        .child(tr(loc, "snippets.field_lang")),
                                )
                                .child(app.snippet_lang_input.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(200.0))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(ty.meta))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(pal.text_secondary)
                                        .child(tr(loc, "snippets.field_desc")),
                                )
                                .child(app.snippet_desc_input.clone()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(ty.meta))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(pal.text_secondary)
                                .child(tr(loc, "snippets.field_body")),
                        )
                        .child(app.snippet_body_input.clone()),
                )
                .child(
                    div()
                        .pt_2()
                        .border_t_1()
                        .border_color(pal.divider)
                        .flex()
                        .justify_end()
                        .gap_3()
                        .child(secondary_button(
                            "snip-cancel-btn",
                            tr(loc, "action.cancel"),
                            false,
                            false,
                            pal,
                            ty,
                            cx.listener(|this, _, _, cx| {
                                this.snippet_creating = false;
                                cx.notify();
                            }),
                        ))
                        .child(primary_button(
                            "snip-submit-btn",
                            tr(loc, "action.create"),
                            false,
                            pal,
                            ty,
                            cx.listener(|this, _, _, cx| {
                                this.submit_create_snippet(cx);
                            }),
                        )),
                ),
        );
    }

    page = page.child(
        div()
            .min_w(px(320.0))
            .max_w(px(640.0))
            .child(app.snippet_search_input.clone()),
    );

    if app.snippets.is_empty() {
        return page.child(
            surface_card(pal)
                .p_8()
                .items_center()
                .gap_3()
                .child(icon_svg("icons/snippet.svg", 24.0, pal.text_muted))
                .child(
                    div()
                        .text_size(px(ty.subhead))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_primary)
                        .child(tr(loc, "snippets.empty_title")),
                )
                .child(
                    div()
                        .max_w(px(460.0))
                        .text_center()
                        .text_size(px(ty.body))
                        .text_color(pal.text_secondary)
                        .child(tr(loc, "snippets.empty_desc")),
                ),
        );
    }

    let mut list_pane = div()
        .id("snippets-list-scroll")
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_y_scroll()
        .rounded(px(8.0))
        .border_1()
        .border_color(pal.divider)
        .bg(pal.surface)
        .flex()
        .flex_col();

    for (ix, snip) in app.snippets.iter().enumerate() {
        let sid = snip.id.clone();
        let selected = app
            .selected_snippet
            .as_ref()
            .is_some_and(|d| d.snippet.id == snip.id);
        let mut row = div()
            .id(("snip-row", ix))
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(pal.divider)
            .bg(if selected {
                pal.surface_hover
            } else {
                pal.surface
            })
            .cursor_pointer()
            .hover(move |s| s.bg(pal.surface_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.load_snippet_detail(sid.clone(), cx);
            }))
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .font_family("IBM Plex Mono")
                            .text_size(px(ty.body))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.text_primary)
                            .child(snip.name.clone()),
                    )
                    .child(div().flex_shrink_0().child(trust_badge(
                        snip.trust_level,
                        false,
                        loc,
                        pal,
                        ty,
                    ))),
            )
            .when(!snip.description.is_empty(), |el| {
                el.child(
                    div()
                        .min_w_0()
                        .text_size(px(ty.meta))
                        .text_color(pal.text_secondary)
                        .child(snip.description.clone()),
                )
            })
            .child(
                div()
                    .min_w_0()
                    .font_family("IBM Plex Mono")
                    .text_size(px(ty.meta))
                    .text_color(pal.text_muted)
                    .child(format!("{} · {}", snip.language, snip.file_path)),
            );
        if selected {
            row = row.border_l_2().border_color(pal.text_primary);
        }
        list_pane = list_pane.child(row);
    }

    let detail_pane = if let Some(detail) = app.selected_snippet.as_ref() {
        let copy_body = detail.body.clone();
        surface_card(pal)
            .flex_1()
            .min_w_0()
            .h_full()
            .p_5()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_start()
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
                                    .font_family("IBM Plex Mono")
                                    .text_size(px(ty.subhead))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.text_primary)
                                    .child(detail.snippet.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(ty.body))
                                    .text_color(pal.text_secondary)
                                    .child(detail.snippet.description.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(secondary_button(
                                "snip-copy-btn",
                                tr(loc, "snippets.copy_btn"),
                                false,
                                true,
                                pal,
                                ty,
                                cx.listener(move |this, _, _, cx| {
                                    this.copy_text_with_toast(
                                        copy_body.clone(),
                                        "snippets.copied",
                                        cx,
                                    );
                                }),
                            ))
                            .child(trust_badge(detail.snippet.trust_level, false, loc, pal, ty)),
                    ),
            )
            .child({
                let lang = detect_language(&detail.snippet.language);
                let mut code_box = inset_card(pal)
                    .id("snippet-body-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_4()
                    .font_family("IBM Plex Mono")
                    .text_size(px(ty.meta))
                    .gap(px(2.0));
                for (ln_ix, ln) in detail.body.lines().enumerate() {
                    code_box = code_box.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .w(px(32.0))
                                    .flex_shrink_0()
                                    .text_color(pal.text_muted)
                                    .child(format!("{:>3}", ln_ix + 1)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .child(render_highlighted_line(lang, ln, pal)),
                            ),
                    );
                }
                code_box
            })
    } else {
        surface_card(pal)
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .justify_center()
            .gap_2()
            .p_6()
            .child(icon_svg("icons/snippet.svg", 24.0, pal.text_muted))
            .child(
                div()
                    .max_w(px(360.0))
                    .text_center()
                    .text_size(px(ty.body))
                    .text_color(pal.text_muted)
                    .child(tr(loc, "files.empty_selection")),
            )
    };

    page.child(
        div()
            .flex_1()
            .overflow_hidden()
            .flex()
            .gap_4()
            .child(list_pane)
            .child(detail_pane),
    )
}
