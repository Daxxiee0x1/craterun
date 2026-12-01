use std::borrow::Cow;

use gpui::{AssetSource, Result, Rgba, SharedString, Styled, Svg, px, svg};

/// Embedded CrateRun 24px grid SVG icons and fixed-shape status pictograms (PRD UX-09).
pub struct CrateRunAssets;

impl AssetSource for CrateRunAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let bytes = match path {
            "icons/trusted.svg" => Some(ICON_TRUSTED),
            "icons/sandbox.svg" => Some(ICON_SANDBOX),
            "icons/untrusted.svg" => Some(ICON_UNTRUSTED),
            "icons/blocked.svg" => Some(ICON_BLOCKED),
            "icons/info.svg" => Some(ICON_INFO),
            "icons/play.svg" => Some(ICON_PLAY),
            "icons/stop.svg" => Some(ICON_STOP),
            "icons/folder.svg" => Some(ICON_FOLDER),
            "icons/file-code.svg" => Some(ICON_FILE_CODE),
            "icons/terminal.svg" => Some(ICON_TERMINAL),
            "icons/snippet.svg" => Some(ICON_SNIPPET),
            "icons/sliders.svg" => Some(ICON_SLIDERS),
            "icons/compass.svg" => Some(ICON_COMPASS),
            "icons/search.svg" => Some(ICON_SEARCH),
            "icons/plus.svg" => Some(ICON_PLUS),
            "icons/close.svg" => Some(ICON_CLOSE),
            "icons/branch.svg" => Some(ICON_BRANCH),
            "icons/copy.svg" => Some(ICON_COPY),
            "icons/sun.svg" => Some(ICON_SUN),
            "icons/moon.svg" => Some(ICON_MOON),
            "icons/sidebar-toggle.svg" => Some(ICON_SIDEBAR_TOGGLE),
            "icons/refresh.svg" => Some(ICON_REFRESH),
            "icons/external.svg" => Some(ICON_EXTERNAL),
            "icons/book.svg" => Some(ICON_BOOK),
            "icons/check.svg" => Some(ICON_CHECK),
            "icons/key.svg" => Some(ICON_KEY),
            "icons/trash.svg" => Some(ICON_TRASH),
            _ => None,
        };
        Ok(bytes.map(|b| Cow::Borrowed(b.as_bytes())))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

pub fn icon_svg(path: &'static str, size_px: f32, color: Rgba) -> Svg {
    svg()
        .path(path)
        .size(px(size_px))
        .flex_shrink_0()
        .text_color(color)
}

const ICON_TRUSTED: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><circle cx="12" cy="12" r="9"/><path d="M8.5 12.2L10.9 14.6L15.8 9.5"/></svg>"#;

const ICON_SANDBOX: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><rect x="3" y="3" width="18" height="18" rx="4"/><path d="M12 6.8L16.5 8.6V12.1C16.5 14.8 14.5 16.8 12 17.6C9.5 16.8 7.5 14.8 7.5 12.1V8.6L12 6.8Z"/></svg>"#;

const ICON_UNTRUSTED: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><path d="M12 3.5L21 19.5H3L12 3.5Z"/><path d="M12 9.5V13.8"/><circle cx="12" cy="16.8" r="1" fill="currentColor" stroke="none"/></svg>"#;

const ICON_BLOCKED: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><circle cx="12" cy="12" r="9"/><path d="M5.7 5.7L18.3 18.3"/></svg>"#;

const ICON_INFO: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><circle cx="12" cy="12" r="9"/><path d="M12 11V16.5"/><circle cx="12" cy="7.8" r="1" fill="currentColor" stroke="none"/></svg>"#;

const ICON_PLAY: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M7.5 5.2L19.2 12L7.5 18.8V5.2Z"/></svg>"#;

const ICON_STOP: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><rect x="6.5" y="6.5" width="11" height="11" rx="1.5"/></svg>"#;

const ICON_FOLDER: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><path d="M3 6.5H9.5L11.5 8.5H21V18.5H3V6.5Z"/></svg>"#;

const ICON_FILE_CODE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><path d="M5 3H14.5L19 7.5V21H5V3Z"/><path d="M14 3V8H19"/><path d="M9.5 12.5L7.5 14.5L9.5 16.5"/><path d="M14.5 12.5L16.5 14.5L14.5 16.5"/></svg>"#;

const ICON_TERMINAL: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><rect x="3" y="4" width="18" height="16" rx="2"/><path d="M7.5 9.5L10.5 12L7.5 14.5"/><path d="M12.5 14.5H16.5"/></svg>"#;

const ICON_SNIPPET: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><path d="M8 7L3 12L8 17"/><path d="M16 7L21 12L16 17"/><path d="M13.5 5.5L10.5 18.5"/></svg>"#;

const ICON_SLIDERS: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><path d="M4 7H20"/><path d="M4 12H20"/><path d="M4 17H20"/><rect x="8" y="5" width="3.5" height="4" fill="currentColor" stroke="none"/><rect x="14" y="10" width="3.5" height="4" fill="currentColor" stroke="none"/><rect x="7" y="15" width="3.5" height="4" fill="currentColor" stroke="none"/></svg>"#;

const ICON_COMPASS: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><circle cx="12" cy="12" r="9"/><path d="M15.5 8.5L13.5 13.5L8.5 15.5L10.5 10.5L15.5 8.5Z"/></svg>"#;

const ICON_SEARCH: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5L20 20"/></svg>"#;

const ICON_PLUS: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><path d="M12 5V19"/><path d="M5 12H19"/></svg>"#;

const ICON_CLOSE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><path d="M6 6L18 18"/><path d="M18 6L6 18"/></svg>"#;

const ICON_BRANCH: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><circle cx="7" cy="6" r="2.2"/><circle cx="7" cy="18" r="2.2"/><circle cx="17" cy="9" r="2.2"/><path d="M7 8.2V15.8"/><path d="M17 11.2V13C17 14.5 15.8 15.5 14 15.5H7"/></svg>"#;

const ICON_COPY: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><rect x="8" y="8" width="12" height="12"/><path d="M16 8V4H4V16H8"/></svg>"#;

const ICON_SUN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><circle cx="12" cy="12" r="4"/><path d="M12 3V5.5M12 18.5V21M3 12H5.5M18.5 12H21M5.6 5.6L7.4 7.4M16.6 16.6L18.4 18.4M18.4 5.6L16.6 7.4M7.4 16.6L5.6 18.4"/></svg>"#;

const ICON_MOON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><path d="M19.5 14.5A7.5 7.5 0 1 1 9.5 4.5A6 6 0 0 0 19.5 14.5Z"/></svg>"#;

const ICON_SIDEBAR_TOGGLE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><rect x="3" y="4" width="18" height="16" rx="2"/><path d="M9 4V20"/></svg>"#;

const ICON_REFRESH: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><path d="M19 8A7.5 7.5 0 1 0 19.5 14"/><path d="M19 3.5V8.5H14"/></svg>"#;

const ICON_EXTERNAL: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><path d="M14 4H20V10"/><path d="M20 4L11 13"/><path d="M18 14V19.5H4.5V6H10"/></svg>"#;

const ICON_BOOK: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><path d="M4 5.5C6.5 4.5 9.5 4.5 12 6C14.5 4.5 17.5 4.5 20 5.5V18.5C17.5 17.5 14.5 17.5 12 19C9.5 17.5 6.5 17.5 4 18.5V5.5Z"/><path d="M12 6V19"/></svg>"#;

const ICON_CHECK: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><path d="M5 12.5L9.8 17.2L19 7.5"/></svg>"#;

const ICON_KEY: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><circle cx="8" cy="14" r="4.5"/><path d="M11.5 11L19.5 3"/><path d="M16.5 6L19 8.5"/><path d="M14 8.5L16.5 11"/></svg>"#;

const ICON_TRASH: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"><path d="M4 7H20"/><path d="M9 4H15V7H9V4Z"/><path d="M6.5 7L7.5 20H16.5L17.5 7"/></svg>"#;
