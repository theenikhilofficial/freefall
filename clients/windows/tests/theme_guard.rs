//! Guard test: fails if any colour literal (hex, RGB tuple, COLORREF, ARGB)
//! appears in WindowsFall UI/source files outside the single theme module.

use std::fs;
use std::path::{Path, PathBuf};

fn is_hex_digit(b: u8) -> bool {
    b.is_ascii_hexdigit()
}

/// Return `(line_number, matched_text)` for every colour-like literal in `src`.
/// Comments and `#[cfg(test)]` tails are skipped so test assertions and prose
/// do not trigger false positives.
fn find_color_literals(src: &str) -> Vec<(usize, String)> {
    let mut hits = Vec::new();
    for (idx, raw) in src.lines().enumerate() {
        let trimmed = raw.trim();
        if trimmed.starts_with("#[cfg(test)]") || trimmed == "mod tests {" {
            break;
        }
        if trimmed.starts_with("//") {
            continue;
        }
        // Strip trailing line comment before scanning code.
        let code = raw.split("//").next().unwrap_or(raw);
        let bytes = code.as_bytes();
        // 1. `#RRGGBB` / `#AARRGGBB` CSS-style hex literals.
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'#' {
                let mut j = i + 1;
                while j < bytes.len() && is_hex_digit(bytes[j]) {
                    j += 1;
                }
                let len = j - (i + 1);
                if (len == 6 || len == 8) && (j == bytes.len() || !bytes[j].is_ascii_alphanumeric()) {
                    hits.push((idx + 1, code[i..j].to_string()));
                    i = j;
                    continue;
                }
            }
            i += 1;
        }
        // 2. `RGB(` / `COLORREF(` constructors.
        for needle in ["RGB(", "COLORREF("] {
            if code.contains(needle) {
                hits.push((idx + 1, needle.to_string()));
            }
        }
        // 3. `0xAARRGGBB` / `0xRRGGBB` literals (skip explicitly non-colour constants:
        //    Win32 CREATE_NO_WINDOW flag and the IEEE 802.3 CRC-32 polynomial).
        if !code.contains("CREATE_NO_WINDOW") && !code.contains("0x0800_0000") && !code.contains("0xEDB8_8320") {
            let mut k = 0;
            while k + 2 < bytes.len() {
                if bytes[k] == b'0' && (bytes[k + 1] == b'x' || bytes[k + 1] == b'X') {
                    let mut j = k + 2;
                    let mut hex_digits = 0;
                    while j < bytes.len() && (is_hex_digit(bytes[j]) || bytes[j] == b'_') {
                        if is_hex_digit(bytes[j]) {
                            hex_digits += 1;
                        }
                        j += 1;
                    }
                    if hex_digits == 6 || hex_digits == 8 {
                        hits.push((idx + 1, code[k..j].to_string()));
                        k = j;
                        continue;
                    }
                }
                k += 1;
            }
        }
        // 4. `(0xRR, 0xGG, 0xBB)` byte triples.
        if let Some(open) = code.find("(0x")
            && let Some(close_rel) = code[open..].find(')')
        {
            let inner = &code[open + 1..open + close_rel];
            let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
            if (parts.len() == 3 || parts.len() == 4)
                && parts
                    .iter()
                    .all(|p| p.starts_with("0x") && p.len() == 4 && p[2..].bytes().all(is_hex_digit))
            {
                hits.push((idx + 1, format!("({inner})")));
            }
        }
    }
    hits
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("read dir") {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        if path.is_dir() {
            collect_rs(&path, out);
        } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

#[test]
fn guard_detects_deliberate_bad_color_literals() {
    let bad = r##"
        const A: &str = "#FF6233";
        const B: u32 = 0xFF112233;
        let c = RGB(255, 0, 0);
        let d = COLORREF(0x00FF00);
        let e = (0x64, 0x74, 0x8B);
    "##;
    let hits = find_color_literals(bad);
    assert!(hits.len() >= 5, "expected >= 5 hits, got {hits:?}");
}

#[test]
fn no_color_literals_outside_theme_module() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs(&src_dir, &mut files);
    let mut violations = Vec::new();
    for path in files {
        let rel = path
            .strip_prefix(&src_dir)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if rel == "win/theme.rs" {
            continue;
        }
        let text = fs::read_to_string(&path).expect("read rs");
        for (line, found) in find_color_literals(&text) {
            violations.push(format!("{rel}:{line}: {found}"));
        }
    }
    assert!(
        violations.is_empty(),
        "colour literals found outside theme module:\n{}",
        violations.join("\n")
    );
}
