//! JSON Lines output: one record per hit in `hits.jsonl`.
use crate::hit::Hit;
use crate::rules::compiled::Engine;
use anyhow::{Context, Result};
use serde_json::json;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

pub fn write_json(outdir: &Path, eng: &Engine, hits: &[Hit]) -> Result<()> {
    let path = outdir.join("hits.jsonl");
    let f = File::create(&path).with_context(|| format!("creating {path:?}"))?;
    let mut w = BufWriter::new(f);
    for fd in hits {
        let r = &eng.rules[fd.rule_idx];
        let groups: Vec<&str> = [fd.g1.as_str(), fd.g2.as_str(), fd.g3.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        let rec = json!({
            "rule": r.id,
            "kind": r.kind.as_str(),
            "category": r.category,
            "severity": r.severity.as_str(),
            "confidence": r.confidence.as_str(),
            "path": fd.path.as_ref(),
            "line": fd.line,
            "col": fd.col,
            "match": fd.g0,
            "groups": groups,
            "cwe": r.cwe,
            "description": r.description,
            "triage": r.triage,
        });
        serde_json::to_writer(&mut w, &rec)?;
        w.write_all(b"\n")?;
    }
    w.flush()?;
    Ok(())
}
