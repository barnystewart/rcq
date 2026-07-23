//! Non-hit artifacts: filename `record` checks, the native inventory
//! (extension histogram / .git dirs / dotfiles) and the run `_summary.txt`.
use crate::config::Kind;
use crate::hit::Hit;
use crate::output::write_lines;
use crate::rules::compiled::Engine;
use crate::rules::FileCheck;
use crate::walk::Walked;
use anyhow::Result;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

/// One `<file_check_id>.txt` listing matching paths (sorted, unique).
pub fn write_file_checks(outdir: &Path, file_checks: &[FileCheck], hits: &[(usize, Arc<str>)]) -> Result<()> {
    let mut by_check: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for (idx, path) in hits {
        by_check.entry(*idx).or_default().push(path.to_string());
    }
    for (idx, mut paths) in by_check {
        paths.sort();
        paths.dedup();
        let path = outdir.join(format!("{}.txt", file_checks[idx].id));
        write_lines(&path, paths)?;
    }
    Ok(())
}

/// The native inventory one-liners, computed from the walk (no subprocess).
/// Each file gets a header note matching its `[[inventory]]` descriptor.
pub fn write_inventory(outdir: &Path, walked: &Walked) -> Result<()> {
    fn note(desc: &str, triage: &str) -> Vec<String> {
        vec![format!("# rcq: {desc}"), format!("# rcq triage: {triage}"), String::new()]
    }
    let mut ext = note(
        "File-extension histogram (count of files per extension), computed natively from the walk.",
        "Use to spot unexpected file types (binaries, archives, secret-looking names) worth a closer look; informational.",
    );
    ext.extend(walked.ext_histogram.iter().map(|(e, n)| format!("{n:>7} {e}")));
    write_lines(&outdir.join("inventory_extensions.txt"), ext)?;

    let mut git = note(
        "Paths of nested .git directories — may indicate vendored repos or submodules with their own history/secrets.",
        "Check nested repos for committed secrets and whether they should be present; informational.",
    );
    git.extend(walked.git_dirs.iter().cloned());
    write_lines(&outdir.join("inventory_git_repos.txt"), git)?;

    let mut dot = note(
        "Paths of dotfiles (names beginning with '.') — config that often holds credentials or sensitive settings (.env, .npmrc, .git-credentials).",
        "Review dotfiles for committed secrets and sensitive config; refute benign ones (.gitignore, .editorconfig).",
    );
    dot.extend(walked.dot_files.iter().cloned());
    write_lines(&outdir.join("inventory_dotfiles.txt"), dot)?;
    Ok(())
}

/// `_notes.md`: for each rule that fired, its kind + what the match may indicate
/// and how to confirm/refute it. Gives text-mode users the triage guidance that
/// JSON/SARIF carry, without polluting the grep-clean `<id>.txt` files.
pub fn write_notes(
    outdir: &Path,
    eng: &Engine,
    hits: &[Hit],
    file_checks: &[FileCheck],
    file_hits: &[(usize, Arc<str>)],
) -> Result<()> {
    let mut counts: BTreeMap<usize, usize> = BTreeMap::new();
    for h in hits {
        *counts.entry(h.rule_idx).or_insert(0) += 1;
    }
    let mut fc_counts: BTreeMap<usize, usize> = BTreeMap::new();
    for (idx, _) in file_hits {
        *fc_counts.entry(*idx).or_insert(0) += 1;
    }
    if counts.is_empty() && fc_counts.is_empty() {
        return Ok(());
    }
    let mut lines = vec![
        "# rcq triage notes".to_string(),
        String::new(),
        "One section per rule that produced hits. **lead** = review this (context decides); \
         **issue** = the construct is itself a policy violation."
            .to_string(),
        String::new(),
    ];
    // Order by id for stable output.
    let mut by_id: Vec<(&str, usize, usize)> = counts
        .iter()
        .map(|(&ridx, &n)| (eng.rules[ridx].id.as_str(), ridx, n))
        .collect();
    by_id.sort_by(|a, b| a.0.cmp(b.0));
    for (id, ridx, n) in by_id {
        let r = &eng.rules[ridx];
        lines.push(format!("## {id}  ({}, {n} hit(s))", r.kind.as_str()));
        if !r.cwe.is_empty() {
            lines.push(format!("- {}", r.cwe.join(", ")));
        }
        lines.push(format!(
            "- **Potential issue:** {}",
            r.description.as_deref().unwrap_or("(no description yet)")
        ));
        lines.push(format!(
            "- **Follow-up:** {}",
            r.triage.as_deref().unwrap_or("(no triage note yet)")
        ));
        lines.push(String::new());
    }

    if !fc_counts.is_empty() {
        lines.push("# file checks".to_string());
        lines.push(String::new());
        let mut fcs: Vec<(&str, usize, usize)> = fc_counts
            .iter()
            .map(|(&idx, &n)| (file_checks[idx].id.as_str(), idx, n))
            .collect();
        fcs.sort_by(|a, b| a.0.cmp(b.0));
        for (id, idx, n) in fcs {
            let fc = &file_checks[idx];
            lines.push(format!("## {id}  ({n} file(s))"));
            lines.push(format!(
                "- **Potential issue:** {}",
                fc.description.as_deref().unwrap_or("(no description yet)")
            ));
            lines.push(format!(
                "- **Follow-up:** {}",
                fc.triage.as_deref().unwrap_or("(no triage note yet)")
            ));
            lines.push(String::new());
        }
    }

    write_lines(&outdir.join("_notes.md"), lines)
}

pub struct Summary<'a> {
    pub target: String,
    pub started: String,
    pub ended: String,
    pub elapsed_ms: u128,
    pub files_scanned: usize,
    pub binaries_skipped: usize,
    pub read_errors: usize,
    pub long_lines_skipped: usize,
    pub df_leads: usize,
    pub tier1: usize,
    pub tier2: usize,
    pub eng: &'a Engine,
    pub hits: &'a [Hit],
    pub tools_ran: &'a [String],
    pub tools_missing: &'a [String],
}

pub fn write_summary(outdir: &Path, s: &Summary) -> Result<()> {
    let mut per_rule: BTreeMap<&str, usize> = BTreeMap::new();
    let mut per_cat: BTreeMap<&str, usize> = BTreeMap::new();
    let mut leads = 0usize;
    let mut issues = 0usize;
    for f in s.hits {
        let r = &s.eng.rules[f.rule_idx];
        match r.kind {
            Kind::Lead => leads += 1,
            Kind::Issue => issues += 1,
        }
        *per_rule.entry(r.id.as_str()).or_insert(0) += 1;
        *per_cat.entry(r.category.as_str()).or_insert(0) += 1;
    }

    let mut lines = Vec::new();
    lines.push("# rcq scan summary".to_string());
    lines.push(format!("target           {}", s.target));
    lines.push(format!("started          {}", s.started));
    lines.push(format!("ended            {}", s.ended));
    lines.push(format!("elapsed_ms       {}", s.elapsed_ms));
    lines.push(format!("files_scanned    {}", s.files_scanned));
    lines.push(format!("binaries_skipped {}", s.binaries_skipped));
    lines.push(format!("read_errors      {}", s.read_errors));
    lines.push(format!("long_lines_skip  {}", s.long_lines_skipped));
    lines.push(format!("rules_active     {}", s.eng.rules.len()));
    lines.push(format!("rules_tier1      {}", s.tier1));
    lines.push(format!("rules_tier2      {}", s.tier2));
    lines.push(format!("total_hits       {}", s.hits.len()));
    lines.push(format!("  leads          {leads}"));
    lines.push(format!("  issues         {issues}"));
    lines.push(format!("dataflow_leads   {}", s.df_leads));
    if !s.tools_ran.is_empty() {
        lines.push(format!("tools_ran        {}", s.tools_ran.join(", ")));
    }
    if !s.tools_missing.is_empty() {
        lines.push(format!("tools_missing    {}", s.tools_missing.join(", ")));
    }
    lines.push(String::new());
    lines.push("## hits by category".to_string());
    let mut cats: Vec<(&&str, &usize)> = per_cat.iter().collect();
    cats.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    for (cat, n) in cats {
        lines.push(format!("{n:>7} {cat}"));
    }
    lines.push(String::new());
    lines.push("## hits by rule".to_string());
    let mut rules: Vec<(&&str, &usize)> = per_rule.iter().collect();
    rules.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    for (rule, n) in rules {
        lines.push(format!("{n:>7} {rule}"));
    }

    write_lines(&outdir.join("_summary.txt"), lines)
}
