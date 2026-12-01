pub const MAX_LINE: usize = 8192;

fn is_bidi(code: u32) -> bool {
    (0x202A..=0x202E).contains(&code)
        || (0x2066..=0x2069).contains(&code)
        || matches!(code, 0x200E | 0x200F | 0x061C)
}

fn is_valid_sgr_params(params: &str) -> bool {
    params.chars().all(|c| c.is_ascii_digit() || c == ';')
        && params
            .split(';')
            .all(|part| part.is_empty() || part.parse::<u32>().is_ok_and(|n| n <= 255))
}

fn strip_sgr(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\x1b' && i + 1 < chars.len() && chars[i + 1] == '[' {
            let mut j = i + 2;
            while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == ';') {
                j += 1;
            }
            if j < chars.len() && chars[j] == 'm' {
                i = j + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Sanitizer output proses sesuai S-14, ADR-004, dan testdata/vectors/ansi_sanitize.json.
pub fn sanitize_str(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;

    while i < n {
        let c = chars[i];
        let o = c as u32;
        if c == '\x1b' {
            i += 1;
            if i >= n {
                break;
            }
            let k = chars[i];
            if k == '[' {
                let mut j = i + 1;
                while j < n && (0x30..=0x3F).contains(&(chars[j] as u32)) {
                    j += 1;
                }
                while j < n && (0x20..=0x2F).contains(&(chars[j] as u32)) {
                    j += 1;
                }
                if j >= n {
                    i = n;
                    continue;
                }
                let params: String = chars[i + 1..j].iter().collect();
                let final_ch = chars[j];
                if final_ch == 'm' && is_valid_sgr_params(&params) {
                    out.push('\x1b');
                    out.push('[');
                    out.push_str(&params);
                    out.push('m');
                }
                i = j + 1;
            } else if matches!(k, ']' | 'P' | 'X' | '^' | '_') {
                let mut j = i + 1;
                while j < n
                    && chars[j] != '\x07'
                    && !(chars[j] == '\x1b' && j + 1 < n && chars[j + 1] == '\\')
                {
                    j += 1;
                }
                i = if j >= n {
                    n
                } else if chars[j] == '\x07' {
                    j + 1
                } else {
                    j + 2
                };
            } else {
                i += 1;
            }
            continue;
        }
        i += 1;
        if c == '\n' || c == '\t' {
            out.push(c);
        } else if c == '\r' {
            if i < n && chars[i] == '\n' {
                continue;
            }
            out.push('\n');
        } else if o < 0x20 || o == 0x7F || (0x80..=0x9F).contains(&o) {
            continue;
        } else if is_bidi(o) {
            out.push_str(&format!("<U+{o:04X}>"));
        } else {
            out.push(c);
        }
    }

    let mut final_lines = Vec::new();
    for ln in out.split('\n') {
        let vis = strip_sgr(ln);
        if vis.chars().count() > MAX_LINE {
            let truncated: String = vis.chars().take(MAX_LINE).collect();
            final_lines.push(format!("{truncated}\u{2026}[dipotong]"));
        } else {
            final_lines.push(ln.to_string());
        }
    }
    final_lines.join("\n")
}

/// Sanitizer streaming berbasis byte untuk menangani potongan escape atau UTF-8 terbelah (T-010).
#[derive(Default)]
pub struct StreamSanitizer {
    raw_buf: Vec<u8>,
}

impl StreamSanitizer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_bytes(&mut self, chunk: &[u8]) {
        self.raw_buf.extend_from_slice(chunk);
    }

    pub fn finish(self) -> String {
        let text = String::from_utf8_lossy(&self.raw_buf);
        sanitize_str(&text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::path::PathBuf;

    #[test]
    fn all_23_ansi_sanitize_vectors_pass_including_byte_splits() {
        let vec_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/vectors/ansi_sanitize.json");
        let raw = std::fs::read_to_string(&vec_path).expect("baca ansi_sanitize.json");
        let data: Value = serde_json::from_str(&raw).unwrap();
        let cases = data["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 23);

        for case in cases {
            let name = case["name"].as_str().unwrap();
            let input = case["input"].as_str().unwrap();
            let expect = case["expect"].as_str().unwrap();
            assert_eq!(sanitize_str(input), expect, "vektor gagal: {name}");

            // Uji streaming terpecah per byte untuk kasus pendek (T-010).
            if input.len() <= 256 {
                let bytes = input.as_bytes();
                for split in 0..=bytes.len() {
                    let mut st = StreamSanitizer::new();
                    st.push_bytes(&bytes[..split]);
                    st.push_bytes(&bytes[split..]);
                    assert_eq!(st.finish(), expect, "split byte {split} gagal pada: {name}");
                }
            }
        }
    }

    #[test]
    fn invalid_utf8_becomes_replacement_char() {
        let mut st = StreamSanitizer::new();
        st.push_bytes(b"ok\xffend");
        assert_eq!(st.finish(), "ok\u{FFFD}end");
    }
}
