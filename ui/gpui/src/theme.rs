use gpui::{Rgba, rgb, rgba};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextScale {
    Normal,
    Large,
    Double,
}

impl TextScale {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Large => "large",
            Self::Double => "double",
        }
    }

    pub fn from_str_or_default(s: &str) -> Self {
        match s {
            "large" => Self::Large,
            "double" => Self::Double,
            _ => Self::Normal,
        }
    }

    pub fn factor(self) -> f32 {
        match self {
            Self::Normal => 1.0,
            Self::Large => 1.15,
            Self::Double => 1.7,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TypeScale {
    pub meta: f32,
    pub body: f32,
    pub subhead: f32,
    pub title: f32,
    pub row_height: f32,
    pub line_height: f32,
}

impl TypeScale {
    pub fn for_scale(scale: TextScale) -> Self {
        let f = scale.factor();
        Self {
            meta: (12.0 * f).max(12.0),
            body: (13.0 * f).max(13.0),
            subhead: 15.0 * f,
            title: 20.0 * f,
            row_height: (52.0 * f).round(),
            line_height: (22.0 * f).round(),
        }
    }
}

/// WCAG AA verified color tokens from docs/01-PRD-v8.md.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg: Rgba,
    pub surface: Rgba,
    pub surface_hover: Rgba,
    pub divider: Rgba,
    pub border_control: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub btn_primary_bg: Rgba,
    pub btn_primary_text: Rgba,
    pub trusted: Rgba,
    pub trusted_bg: Rgba,
    pub trusted_border: Rgba,
    pub warning: Rgba,
    pub warning_bg: Rgba,
    pub warning_border: Rgba,
    pub sandbox: Rgba,
    pub sandbox_bg: Rgba,
    pub sandbox_border: Rgba,
    pub error: Rgba,
    pub error_bg: Rgba,
    pub error_border: Rgba,
    pub focus_ring: Rgba,
    pub backdrop: Rgba,
    pub syn_keyword: Rgba,
    pub syn_string: Rgba,
    pub syn_comment: Rgba,
    pub syn_number: Rgba,
    pub syn_type: Rgba,
    pub syn_property: Rgba,
    pub syn_punct: Rgba,
}

impl Palette {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                bg: rgb(0x0A0A0C),
                surface: rgb(0x101013),
                surface_hover: rgb(0x18181D),
                divider: rgb(0x222229),
                border_control: rgb(0x70707B),
                text_primary: rgb(0xEDEDF0),
                text_secondary: rgb(0xA4A4AE),
                text_muted: rgb(0x878792),
                btn_primary_bg: rgb(0xEDEDF0),
                btn_primary_text: rgb(0x0A0A0C),
                trusted: rgb(0x62D394),
                trusted_bg: rgb(0x1B2B25),
                trusted_border: rgb(0x2D5A43),
                warning: rgb(0xE8B04A),
                warning_bg: rgb(0x2E261B),
                warning_border: rgb(0x6B5023),
                sandbox: rgb(0x6CC4FF),
                sandbox_bg: rgb(0x1D2934),
                sandbox_border: rgb(0x2B5473),
                error: rgb(0xF0716A),
                error_bg: rgb(0x2F1E1F),
                error_border: rgb(0x6F3331),
                focus_ring: rgb(0x6CC4FF),
                backdrop: rgba(0x000000B8),
                syn_keyword: rgb(0xC490FF),
                syn_string: rgb(0x62D394),
                syn_comment: rgb(0x8A8A98),
                syn_number: rgb(0xF0B254),
                syn_type: rgb(0x6CC4FF),
                syn_property: rgb(0x5BD9E6),
                syn_punct: rgb(0xA4A4AE),
            },
            ThemeMode::Light => Self {
                bg: rgb(0xF6F6F8),
                surface: rgb(0xFFFFFF),
                surface_hover: rgb(0xEAEAEF),
                divider: rgb(0xDDDDE4),
                border_control: rgb(0x74747F),
                text_primary: rgb(0x17171A),
                text_secondary: rgb(0x50505A),
                text_muted: rgb(0x62626C),
                btn_primary_bg: rgb(0x17171A),
                btn_primary_text: rgb(0xFFFFFF),
                trusted: rgb(0x17703F),
                trusted_bg: rgb(0xE8F1EC),
                trusted_border: rgb(0x9BC4AC),
                warning: rgb(0x8A5200),
                warning_bg: rgb(0xF3EEE6),
                warning_border: rgb(0xC9A775),
                sandbox: rgb(0x0A5C99),
                sandbox_bg: rgb(0xE6EFF5),
                sandbox_border: rgb(0x8FB8D6),
                error: rgb(0xB3261E),
                error_bg: rgb(0xF7E9E8),
                error_border: rgb(0xD99895),
                focus_ring: rgb(0x0A5C99),
                backdrop: rgba(0x17171A88),
                syn_keyword: rgb(0x7B21C8),
                syn_string: rgb(0x176E3D),
                syn_comment: rgb(0x5D5D6B),
                syn_number: rgb(0x8F4900),
                syn_type: rgb(0x0A5C99),
                syn_property: rgb(0x0D6273),
                syn_punct: rgb(0x50505A),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lin(c: f32) -> f64 {
        let v = c as f64;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    }

    fn contrast_ratio(fg: Rgba, bg: Rgba) -> f64 {
        let l1 = 0.2126 * lin(fg.r) + 0.7152 * lin(fg.g) + 0.0722 * lin(fg.b);
        let l2 = 0.2126 * lin(bg.r) + 0.7152 * lin(bg.g) + 0.0722 * lin(bg.b);
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn dark_and_light_palettes_meet_wcag_aa() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let p = Palette::for_mode(mode);
            assert!(contrast_ratio(p.text_primary, p.bg) >= 4.5);
            assert!(contrast_ratio(p.text_primary, p.surface) >= 4.5);
            assert!(contrast_ratio(p.text_secondary, p.surface) >= 4.5);
            assert!(contrast_ratio(p.text_muted, p.surface) >= 4.5);
            assert!(contrast_ratio(p.text_muted, p.surface_hover) >= 4.5);
            assert!(contrast_ratio(p.border_control, p.surface) >= 3.0);
            assert!(contrast_ratio(p.btn_primary_text, p.btn_primary_bg) >= 4.5);
            assert!(contrast_ratio(p.trusted, p.trusted_bg) >= 4.5);
            assert!(contrast_ratio(p.warning, p.warning_bg) >= 4.5);
            assert!(contrast_ratio(p.sandbox, p.sandbox_bg) >= 4.5);
            assert!(contrast_ratio(p.text_primary, p.sandbox_border) >= 4.5);
            assert!(contrast_ratio(p.error, p.error_bg) >= 4.5);
            for syn in [
                p.syn_keyword,
                p.syn_string,
                p.syn_comment,
                p.syn_number,
                p.syn_type,
                p.syn_property,
                p.syn_punct,
            ] {
                assert!(contrast_ratio(syn, p.bg) >= 4.5);
                assert!(contrast_ratio(syn, p.surface_hover) >= 4.5);
            }
        }
    }
}
