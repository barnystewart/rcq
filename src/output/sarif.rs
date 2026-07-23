//! SARIF 2.1.0 output (`hits.sarif`): one reportingDescriptor per rule that
//! fired; results carry `level` (from severity) and `kind` (lead -> review,
//! issue -> fail). Loads into GitHub code scanning / the VS Code SARIF viewer.
use crate::hit::Hit;
use crate::rules::compiled::Engine;
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

pub fn write_sarif(outdir: &Path, eng: &Engine, hits: &[Hit]) -> Result<()> {
    // Distinct rules that fired, in first-seen order -> reportingDescriptors.
    let mut rule_order: Vec<usize> = Vec::new();
    let mut rule_pos: HashMap<usize, usize> = HashMap::new();
    for f in hits {
        rule_pos.entry(f.rule_idx).or_insert_with(|| {
            rule_order.push(f.rule_idx);
            rule_order.len() - 1
        });
    }

    let descriptors: Vec<Value> = rule_order
        .iter()
        .map(|&ridx| {
            let r = &eng.rules[ridx];
            let mut d = json!({
                "id": r.id,
                "name": r.id,
                "defaultConfiguration": { "level": r.severity.sarif_level() },
                "properties": props_with_cwe(r),
            });
            // The potential issue and how to follow up.
            if let Some(desc) = &r.description {
                d["fullDescription"] = json!({ "text": desc });
                d["shortDescription"] = json!({ "text": desc });
            }
            if let Some(triage) = &r.triage {
                d["help"] = json!({ "text": triage });
            }
            d
        })
        .collect();

    let results: Vec<Value> = hits
        .iter()
        .map(|f| {
            let r = &eng.rules[f.rule_idx];
            json!({
                "ruleId": r.id,
                "ruleIndex": rule_pos[&f.rule_idx],
                "kind": r.kind.sarif_kind(),
                "level": r.severity.sarif_level(),
                "message": { "text": f.g0 },
                "locations": [{
                    "physicalLocation": {
                        "artifactLocation": { "uri": f.path.as_ref() },
                        "region": { "startLine": f.line, "startColumn": f.col }
                    }
                }]
            })
        })
        .collect();

    let doc = json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": {
                "driver": {
                    "name": "rcq",
                    "informationUri": "https://example.invalid/rcq",
                    "version": env!("CARGO_PKG_VERSION"),
                    "rules": descriptors
                }
            },
            "results": results
        }]
    });

    let path = outdir.join("hits.sarif");
    let f = File::create(&path).with_context(|| format!("creating {path:?}"))?;
    let mut w = BufWriter::new(f);
    serde_json::to_writer_pretty(&mut w, &doc)?;
    w.write_all(b"\n")?;
    w.flush()?;
    Ok(())
}

fn props_with_cwe(r: &crate::rules::Rule) -> Value {
    let mut props = json!({
        "category": r.category,
        "kind": r.kind.as_str(),
        "severity": r.severity.as_str(),
        "confidence": r.confidence.as_str(),
    });
    if !r.cwe.is_empty() {
        props["cwe"] = json!(r.cwe);
    }
    if !r.tags.is_empty() {
        props["tags"] = json!(r.tags);
    }
    props
}
