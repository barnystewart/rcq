//! A `Hit` is the atomic record this tool emits: one rule match on one line,
//! classified by its rule as a **lead** (review this) or an **issue** (the
//! matched construct is itself a defect). Hits are NOT "findings" — a finding is
//! a report-level aggregation of one or more issues and is out of scope here.
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Hit {
    /// Index into the active `Engine.rules` vector (carries the lead/issue kind).
    pub rule_idx: usize,
    /// Path as produced by the walker (relative to / including the scanned target).
    pub path: Arc<str>,
    /// 1-based line number.
    pub line: u64,
    /// 1-based byte column of the match start.
    pub col: usize,
    /// Full match (group 0) — the text the original wrote after `path:line:`.
    pub g0: String,
    /// Capture groups 1..3 ("" when absent), available to custom `format` templates.
    pub g1: String,
    pub g2: String,
    pub g3: String,
}

/// Substitute `{path} {line} {g0} {g1} {g2} {g3}` into a format template.
/// Mirrors the original `str.format` behaviour for exactly these keys.
pub fn render(template: &str, path: &str, line: u64, g0: &str, g1: &str, g2: &str, g3: &str) -> String {
    let mut out = String::with_capacity(template.len() + path.len() + g0.len() + 8);
    let bytes = template.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            if let Some(end) = template[i..].find('}') {
                let key = &template[i + 1..i + end];
                match key {
                    "path" => out.push_str(path),
                    "line" => out.push_str(&line.to_string()),
                    "g0" => out.push_str(g0),
                    "g1" => out.push_str(g1),
                    "g2" => out.push_str(g2),
                    "g3" => out.push_str(g3),
                    other => {
                        out.push('{');
                        out.push_str(other);
                        out.push('}');
                    }
                }
                i += end + 1;
                continue;
            }
        }
        let ch = template[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}
