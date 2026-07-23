//! Corrected dataflow proximity pass. Groups `df_*` source/sink hits by
//! (group, file), sorts by **numeric** line, and for each source emits the
//! nearest following sink within `--df-window` lines, scored by line distance.
//! This is an intra-file proximity heuristic, NOT taint analysis (and it fixes
//! the original's whole-string comparison merge bug).
use crate::config::Config;
use crate::hit::Hit;
use crate::output::write_lines;
use crate::rules::compiled::Engine;
use crate::rules::DfKind;
use anyhow::Result;
use std::collections::BTreeMap;
use std::path::Path;

pub fn run(outdir: &Path, eng: &Engine, hits: &[Hit], cfg: &Config) -> Result<usize> {
    // group -> file -> (sources: Vec<line>, sinks: Vec<line>)
    type PerFile = BTreeMap<String, (Vec<u64>, Vec<u64>)>;
    let mut groups: BTreeMap<String, PerFile> = BTreeMap::new();

    for f in hits {
        let Some((group, kind)) = &eng.rules[f.rule_idx].df else {
            continue;
        };
        let per_file = groups.entry(group.clone()).or_default();
        let entry = per_file.entry(f.path.to_string()).or_default();
        match kind {
            DfKind::Source => entry.0.push(f.line),
            DfKind::Sink => entry.1.push(f.line),
        }
    }

    let mut total_leads = 0;
    for (group, per_file) in &groups {
        let mut lines = Vec::new();
        for (file, (sources, sinks)) in per_file {
            let mut srcs = sources.clone();
            let mut snks = sinks.clone();
            srcs.sort_unstable();
            snks.sort_unstable();
            srcs.dedup();
            snks.dedup();

            for &src in &srcs {
                // Nearest following sink: first sink with line >= src.
                let pos = snks.partition_point(|&s| s < src);
                if pos < snks.len() {
                    let sink = snks[pos];
                    let diff = sink - src;
                    if diff <= cfg.df_window {
                        lines.push(format!("{file}:{src}:SCORE:{diff:05}"));
                        total_leads += 1;
                    }
                }
            }
        }
        if !lines.is_empty() {
            // Proximity pairs are the lowest-confidence output: leads, not issues.
            let path = outdir.join(format!("{group}_leads.txt"));
            write_lines(&path, lines)?;
        }
    }

    Ok(total_leads)
}
