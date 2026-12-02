use gpui::{Div, FontWeight, Rgba, div, prelude::*};

use crate::theme::Palette;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntaxLang {
    Markdown,
    Rust,
    JsTs,
    Python,
    Go,
    Json,
    Toml,
    Yaml,
    Html,
    Css,
    Shell,
    Plain,
}

impl SyntaxLang {
    pub fn label(self) -> &'static str {
        match self {
            Self::Markdown => "Markdown",
            Self::Rust => "Rust",
            Self::JsTs => "JS / TS",
            Self::Python => "Python",
            Self::Go => "Go",
            Self::Json => "JSON",
            Self::Toml => "TOML",
            Self::Yaml => "YAML",
            Self::Html => "HTML",
            Self::Css => "CSS",
            Self::Shell => "Shell",
            Self::Plain => "Text",
        }
    }
}

pub fn detect_language(path_or_lang: &str) -> SyntaxLang {
    let lower = path_or_lang.trim().to_ascii_lowercase();
    let ext = lower
        .rsplit('/')
        .next()
        .unwrap_or(&lower)
        .rsplit('\\')
        .next()
        .unwrap_or(&lower);
    let key = ext.rsplit('.').next().unwrap_or(ext);
    match key {
        "md" | "markdown" | "mdx" => SyntaxLang::Markdown,
        "rs" | "rust" => SyntaxLang::Rust,
        "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" | "javascript" | "typescript" => {
            SyntaxLang::JsTs
        }
        "py" | "pyw" | "python" => SyntaxLang::Python,
        "go" | "golang" => SyntaxLang::Go,
        "json" | "jsonc" => SyntaxLang::Json,
        "toml" => SyntaxLang::Toml,
        "yml" | "yaml" => SyntaxLang::Yaml,
        "html" | "htm" | "xml" | "svg" => SyntaxLang::Html,
        "css" | "scss" | "sass" | "less" => SyntaxLang::Css,
        "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat" | "cmd" => SyntaxLang::Shell,
        _ => SyntaxLang::Plain,
    }
}

#[derive(Debug, Clone)]
pub struct HighlightSpan {
    pub text: String,
    pub color: Rgba,
    pub bold: bool,
}

fn push_span(out: &mut Vec<HighlightSpan>, text: &str, color: Rgba, bold: bool) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut()
        && last.color == color
        && last.bold == bold
    {
        last.text.push_str(text);
        return;
    }
    out.push(HighlightSpan {
        text: text.to_string(),
        color,
        bold,
    });
}

pub fn highlight_line(lang: SyntaxLang, line: &str, pal: Palette) -> Vec<HighlightSpan> {
    if line.is_empty() {
        return vec![HighlightSpan {
            text: " ".to_string(),
            color: pal.text_primary,
            bold: false,
        }];
    }
    match lang {
        SyntaxLang::Markdown => highlight_markdown(line, pal),
        SyntaxLang::Toml => highlight_toml(line, pal),
        SyntaxLang::Json => highlight_json(line, pal),
        SyntaxLang::Yaml => highlight_yaml(line, pal),
        SyntaxLang::Html => highlight_html(line, pal),
        SyntaxLang::Css => highlight_css(line, pal),
        SyntaxLang::Rust => highlight_code(line, pal, RUST_KW, "//", false),
        SyntaxLang::JsTs => highlight_code(line, pal, JSTS_KW, "//", false),
        SyntaxLang::Go => highlight_code(line, pal, GO_KW, "//", false),
        SyntaxLang::Python => highlight_code(line, pal, PY_KW, "#", true),
        SyntaxLang::Shell => highlight_code(line, pal, SH_KW, "#", true),
        SyntaxLang::Plain => vec![HighlightSpan {
            text: line.to_string(),
            color: pal.text_primary,
            bold: false,
        }],
    }
}

pub fn render_highlighted_line(lang: SyntaxLang, line: &str, pal: Palette) -> Div {
    let mut row = div().flex().items_center().flex_shrink_0();
    for span in highlight_line(lang, line, pal) {
        let mut el = div().flex_shrink_0().text_color(span.color);
        if span.bold {
            el = el.font_weight(FontWeight::SEMIBOLD);
        }
        row = row.child(el.child(span.text));
    }
    row
}

/// Pure in-UI formatter invoked only on explicit user click (never executes external tools).
pub fn try_format_lines(lang: SyntaxLang, lines: &[String]) -> Vec<String> {
    if lang == SyntaxLang::Json {
        let joined = lines.join("\n");
        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&joined)
            && let Ok(pretty) = serde_json::to_string_pretty(&parsed)
        {
            return pretty.lines().map(ToString::to_string).collect();
        }
    }
    lines
        .iter()
        .map(|l| l.trim_end_matches([' ', '\t']).to_string())
        .collect()
}

fn highlight_markdown(line: &str, pal: Palette) -> Vec<HighlightSpan> {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        return vec![HighlightSpan {
            text: line.to_string(),
            color: pal.syn_type,
            bold: true,
        }];
    }
    if trimmed.starts_with("```") {
        return vec![HighlightSpan {
            text: line.to_string(),
            color: pal.syn_comment,
            bold: false,
        }];
    }
    if trimmed.starts_with('>') {
        return vec![HighlightSpan {
            text: line.to_string(),
            color: pal.syn_comment,
            bold: false,
        }];
    }

    let mut out = Vec::new();
    let indent_len = line.len() - trimmed.len();
    let mut rest = trimmed;
    if indent_len > 0 {
        push_span(&mut out, &line[..indent_len], pal.text_primary, false);
    }
    if let Some(after) = rest
        .strip_prefix("- ")
        .or_else(|| rest.strip_prefix("* "))
        .or_else(|| rest.strip_prefix("+ "))
    {
        push_span(&mut out, &rest[..2], pal.syn_keyword, true);
        rest = after;
    }

    let bytes = rest.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if rest[i..].starts_with("**")
            && let Some(end_rel) = rest[i + 2..].find("**")
        {
            let end = i + 2 + end_rel + 2;
            push_span(&mut out, &rest[i..end], pal.syn_number, true);
            i = end;
            continue;
        }
        if bytes[i] == b'`'
            && let Some(end_rel) = rest[i + 1..].find('`')
        {
            let end = i + 1 + end_rel + 1;
            push_span(&mut out, &rest[i..end], pal.syn_string, false);
            i = end;
            continue;
        }
        if rest[i..].starts_with("http://") || rest[i..].starts_with("https://") {
            let start = i;
            while i < bytes.len() && !matches!(bytes[i], b' ' | b')' | b']' | b'>' | b'"') {
                i += 1;
            }
            push_span(&mut out, &rest[start..i], pal.syn_property, false);
            continue;
        }
        let ch = rest[i..].chars().next().unwrap_or(' ');
        let next = i + ch.len_utf8();
        push_span(&mut out, &rest[i..next], pal.text_primary, false);
        i = next;
    }
    out
}

fn highlight_toml(line: &str, pal: Palette) -> Vec<HighlightSpan> {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        return vec![HighlightSpan {
            text: line.to_string(),
            color: pal.syn_comment,
            bold: false,
        }];
    }
    if trimmed.starts_with('[') {
        let mut out = Vec::new();
        if let Some(idx) = line.find('#') {
            push_span(&mut out, &line[..idx], pal.syn_type, true);
            push_span(&mut out, &line[idx..], pal.syn_comment, false);
        } else {
            push_span(&mut out, line, pal.syn_type, true);
        }
        return out;
    }
    if let Some(eq_pos) = line.find('=') {
        let mut out = Vec::new();
        push_span(&mut out, &line[..eq_pos], pal.syn_property, false);
        push_span(&mut out, "=", pal.syn_punct, false);
        let val_spans = highlight_code(&line[eq_pos + 1..], pal, &["true", "false"], "#", true);
        out.extend(val_spans);
        return out;
    }
    highlight_code(line, pal, &["true", "false"], "#", true)
}

fn highlight_json(line: &str, pal: Palette) -> Vec<HighlightSpan> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            let after = line[i..].trim_start();
            let col = if after.starts_with(':') {
                pal.syn_property
            } else {
                pal.syn_string
            };
            push_span(&mut out, &line[start..i], col, false);
            continue;
        }
        if bytes[i].is_ascii_digit()
            || (bytes[i] == b'-' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit())
        {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_digit()
                    || matches!(bytes[i], b'.' | b'e' | b'E' | b'+' | b'-'))
            {
                i += 1;
            }
            push_span(&mut out, &line[start..i], pal.syn_number, false);
            continue;
        }
        if bytes[i].is_ascii_alphabetic() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_alphanumeric() {
                i += 1;
            }
            let word = &line[start..i];
            let col = if matches!(word, "true" | "false" | "null") {
                pal.syn_keyword
            } else {
                pal.text_primary
            };
            push_span(&mut out, word, col, false);
            continue;
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        let next = i + ch.len_utf8();
        let col = if matches!(ch, '{' | '}' | '[' | ']' | ':' | ',') {
            pal.syn_punct
        } else {
            pal.text_primary
        };
        push_span(&mut out, &line[i..next], col, false);
        i = next;
    }
    out
}

fn highlight_yaml(line: &str, pal: Palette) -> Vec<HighlightSpan> {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        return vec![HighlightSpan {
            text: line.to_string(),
            color: pal.syn_comment,
            bold: false,
        }];
    }
    if let Some(colon) = line.find(':')
        && !line[..colon].contains('"')
    {
        let mut out = Vec::new();
        push_span(&mut out, &line[..colon], pal.syn_property, false);
        push_span(&mut out, ":", pal.syn_punct, false);
        out.extend(highlight_code(
            &line[colon + 1..],
            pal,
            &["true", "false", "null", "yes", "no"],
            "#",
            true,
        ));
        return out;
    }
    highlight_code(line, pal, &["true", "false", "null"], "#", true)
}

fn highlight_html(line: &str, pal: Palette) -> Vec<HighlightSpan> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if line[i..].starts_with("<!--") {
            let end = line[i..]
                .find("-->")
                .map(|p| i + p + 3)
                .unwrap_or(bytes.len());
            push_span(&mut out, &line[i..end], pal.syn_comment, false);
            i = end;
            continue;
        }
        if bytes[i] == b'<' {
            let start = i;
            i += 1;
            if i < bytes.len() && bytes[i] == b'/' {
                i += 1;
            }
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'!' | b':'))
            {
                i += 1;
            }
            push_span(&mut out, &line[start..i], pal.syn_type, false);
            continue;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            if i < bytes.len() {
                i += 1;
            }
            push_span(&mut out, &line[start..i], pal.syn_string, false);
            continue;
        }
        if bytes[i] == b'>' || (bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'>') {
            let end = if bytes[i] == b'/' { i + 2 } else { i + 1 };
            push_span(&mut out, &line[i..end], pal.syn_type, false);
            i = end;
            continue;
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        let next = i + ch.len_utf8();
        push_span(&mut out, &line[i..next], pal.text_primary, false);
        i = next;
    }
    out
}

fn highlight_css(line: &str, pal: Palette) -> Vec<HighlightSpan> {
    let trimmed = line.trim_start();
    if trimmed.starts_with("/*") || trimmed.starts_with('*') || trimmed.starts_with("//") {
        return vec![HighlightSpan {
            text: line.to_string(),
            color: pal.syn_comment,
            bold: false,
        }];
    }
    if trimmed.starts_with('@') {
        return vec![HighlightSpan {
            text: line.to_string(),
            color: pal.syn_keyword,
            bold: false,
        }];
    }
    if let Some(colon) = line.find(':')
        && !trimmed.starts_with('.')
        && !trimmed.starts_with('#')
        && !line.contains('{')
    {
        let mut out = Vec::new();
        push_span(&mut out, &line[..colon], pal.syn_property, false);
        push_span(&mut out, ":", pal.syn_punct, false);
        out.extend(highlight_code(&line[colon + 1..], pal, &[], "//", false));
        return out;
    }
    highlight_code(line, pal, &[], "//", false)
}

fn highlight_code(
    line: &str,
    pal: Palette,
    keywords: &[&str],
    comment_prefix: &str,
    hash_comment: bool,
) -> Vec<HighlightSpan> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !comment_prefix.is_empty() && line[i..].starts_with(comment_prefix) {
            push_span(&mut out, &line[i..], pal.syn_comment, false);
            break;
        }
        if !hash_comment && line[i..].starts_with("/*") {
            let end = line[i..]
                .find("*/")
                .map(|p| i + p + 2)
                .unwrap_or(bytes.len());
            push_span(&mut out, &line[i..end], pal.syn_comment, false);
            i = end;
            continue;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' || bytes[i] == b'`' {
            let quote = bytes[i];
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            push_span(&mut out, &line[start..i], pal.syn_string, false);
            continue;
        }
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'.' | b'_'))
            {
                i += 1;
            }
            push_span(&mut out, &line[start..i], pal.syn_number, false);
            continue;
        }
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &line[start..i];
            let is_macro = i < bytes.len() && bytes[i] == b'!';
            let is_call = i < bytes.len() && bytes[i] == b'(';
            let is_type = word.chars().next().is_some_and(|c| c.is_ascii_uppercase());
            if keywords.contains(&word) {
                push_span(&mut out, word, pal.syn_keyword, false);
            } else if is_macro {
                i += 1;
                push_span(&mut out, &line[start..i], pal.syn_type, false);
            } else if is_call {
                push_span(&mut out, word, pal.syn_property, false);
            } else if is_type {
                push_span(&mut out, word, pal.syn_type, false);
            } else {
                push_span(&mut out, word, pal.text_primary, false);
            }
            continue;
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        let next = i + ch.len_utf8();
        let col = if matches!(
            ch,
            '(' | ')'
                | '{'
                | '}'
                | '['
                | ']'
                | ';'
                | ','
                | '.'
                | ':'
                | '='
                | '+'
                | '-'
                | '*'
                | '/'
                | '<'
                | '>'
                | '&'
                | '|'
                | '!'
        ) {
            pal.syn_punct
        } else {
            pal.text_primary
        };
        push_span(&mut out, &line[i..next], col, false);
        i = next;
    }
    out
}

const RUST_KW: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while",
];

const JSTS_KW: &[&str] = &[
    "as",
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "from",
    "function",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "interface",
    "let",
    "new",
    "null",
    "of",
    "private",
    "protected",
    "public",
    "readonly",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "type",
    "typeof",
    "undefined",
    "var",
    "void",
    "while",
    "yield",
];

const PY_KW: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif",
    "else", "except", "False", "finally", "for", "from", "global", "if", "import", "in", "is",
    "lambda", "None", "nonlocal", "not", "or", "pass", "raise", "return", "True", "try", "while",
    "with", "yield",
];

const GO_KW: &[&str] = &[
    "break",
    "case",
    "chan",
    "const",
    "continue",
    "default",
    "defer",
    "else",
    "fallthrough",
    "false",
    "for",
    "func",
    "go",
    "goto",
    "if",
    "import",
    "interface",
    "map",
    "nil",
    "package",
    "range",
    "return",
    "select",
    "struct",
    "switch",
    "true",
    "type",
    "var",
];

const SH_KW: &[&str] = &[
    "case", "do", "done", "elif", "else", "esac", "export", "fi", "for", "function", "if", "in",
    "local", "return", "set", "then", "until", "while",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeMode;

    #[test]
    fn detects_languages_and_highlights_markdown_and_rust() {
        let pal = Palette::for_mode(ThemeMode::Dark);
        assert_eq!(detect_language("README.md"), SyntaxLang::Markdown);
        assert_eq!(detect_language("src/main.rs"), SyntaxLang::Rust);
        assert_eq!(detect_language(".craterun.toml"), SyntaxLang::Toml);
        assert_eq!(detect_language("package.json"), SyntaxLang::Json);

        let md = highlight_line(SyntaxLang::Markdown, "# Judul", pal);
        assert_eq!(md[0].color, pal.syn_type);
        assert!(md[0].bold);

        let rs = highlight_line(SyntaxLang::Rust, "pub fn main() {}", pal);
        assert!(
            rs.iter()
                .any(|s| s.text == "pub" && s.color == pal.syn_keyword)
        );
        assert!(
            rs.iter()
                .any(|s| s.text == "main" && s.color == pal.syn_property)
        );
    }

    #[test]
    fn format_lines_pretty_prints_json() {
        let out = try_format_lines(SyntaxLang::Json, &[r#"{"a":1,"b":true}"#.to_string()]);
        assert!(out.len() >= 4);
        assert!(out[1].contains("\"a\": 1"));
    }
}
