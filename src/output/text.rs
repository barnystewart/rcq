//! Text output: one `<rule_id>.txt` per rule that fired, lines `path:line:match`.
//! Buffered per-rule, written once (replaces the original's per-match append).
use crate::hit::{render, Hit};
use crate::rules::compiled::Engine;
use anyhow::Result;
use std::path::Path;

const DEFAULT_FMT: &str = "{path}:{line}:{g0}";

/// `hits` must be sorted by rule_idx (then path/line) for grouping.
pub fn write_text(outdir: &Path, eng: &Engine, hits: &[Hit]) -> Result<()> {
    let mut i = 0;
    while i < hits.len() {
        let ridx = hits[i].rule_idx;
        let mut j = i;
        let mut lines = Vec::new();
        while j < hits.len() && hits[j].rule_idx == ridx {
            let f = &hits[j];
            let tmpl = eng.rules[ridx].format.as_deref().unwrap_or(DEFAULT_FMT);
            lines.push(render(tmpl, &f.path, f.line, &f.g0, &f.g1, &f.g2, &f.g3));
            j += 1;
        }
        let path = outdir.join(format!("{}.txt", eng.rules[ridx].id));
        super::write_lines(&path, lines)?;
        i = j;
    }
    Ok(())
}
