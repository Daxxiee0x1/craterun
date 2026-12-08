#![forbid(unsafe_code)]

mod app_state;
mod assets;
mod components;
mod ipc_client;
mod syntax;
mod theme;
mod validation;
mod views;

use gpui::{
    App, Application, Bounds, Context, SharedString, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, prelude::*, px, size,
};

use crate::app_state::{CrateRunApp, Screen, bind_app_keys};
use crate::assets::CrateRunAssets;
use crate::components::text_input::bind_input_keys;
use crate::theme::{Palette, TypeScale};
use crate::views::dialogs::render_modal_overlay;
use crate::views::library::render_library;
use crate::views::project::render_project_view;
use crate::views::settings::render_settings;
use crate::views::shell::{
    ViewportTier, render_narrow_nav, render_process_dock, render_sidebar, render_toast_stack,
    render_top_utility_bar, viewport_tier,
};
use crate::views::snippets::render_snippets;

impl Render for CrateRunApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = Palette::for_mode(self.theme);
        let ty = TypeScale::for_scale(self.text_scale);

        let tier = viewport_tier(window);
        let content = match self.screen {
            Screen::Library => render_library(self, pal, ty, cx).into_any_element(),
            Screen::Project => render_project_view(self, pal, ty, cx).into_any_element(),
            Screen::Snippets => render_snippets(self, pal, ty, cx).into_any_element(),
            Screen::Settings => render_settings(self, pal, ty, cx).into_any_element(),
        };

        let modal = render_modal_overlay(self, pal, ty, cx);

        div()
            .id("craterun-gpui-root")
            .key_context("CrateRunApp")
            .relative()
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::on_open_palette))
            .on_action(cx.listener(Self::on_open_shortcuts))
            .on_action(cx.listener(Self::on_trigger_preview_run))
            .on_action(cx.listener(Self::on_close_modal))
            .on_action(cx.listener(Self::on_focus_next))
            .on_action(cx.listener(Self::on_focus_prev))
            .on_action(cx.listener(Self::on_copy_selection))
            .on_action(cx.listener(Self::on_save_active))
            .on_action(cx.listener(Self::on_editor_undo))
            .on_action(cx.listener(Self::on_editor_redo))
            .on_key_down(cx.listener(Self::on_root_key_down))
            .size_full()
            .flex()
            .flex_col()
            .bg(pal.bg)
            .text_color(pal.text_primary)
            .font_family("IBM Plex Sans")
            .text_size(px(ty.body))
            .child(render_top_utility_bar(self, pal, ty, cx))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .overflow_hidden()
                    .when(tier != ViewportTier::Narrow, |el| {
                        el.child(render_sidebar(self, tier, pal, ty, cx))
                    })
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(div().flex_1().overflow_hidden().child(content))
                            .child(render_process_dock(self, pal, ty, cx)),
                    ),
            )
            .when(tier == ViewportTier::Narrow, |el| {
                el.child(render_narrow_nav(self, pal, ty, cx))
            })
            .when(!self.toasts.is_empty(), |el| {
                el.child(render_toast_stack(self, pal, ty, cx))
            })
            .when_some(modal, |el, overlay| el.child(overlay))
    }
}

/// Launches the native CrateRun GPUI desktop window.
pub fn run_gpui_app() {
    Application::new()
        .with_assets(CrateRunAssets)
        .run(move |cx: &mut App| {
            bind_app_keys(cx);
            bind_input_keys(cx);

            cx.on_window_closed(|cx| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let bounds = Bounds::centered(None, size(px(1320.0), px(860.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some(SharedString::from("CrateRun: Local Code Workspace")),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                move |window, cx| cx.new(|cx| CrateRunApp::new(window, cx)),
            )
            .expect("failed to open CrateRun GPUI window");
            cx.activate(true);
        });
}
