//! Directory walking via the `ignore` crate: gitignore-aware, with the
//! `[skip]` dir/ext regexes applied as a filter, plus the inventory data
//! (extension histogram, .git dirs, dotfiles) collected natively.
use crate::config::Config;
use crate::rules::Skip;
use anyhow::{Context, Result};
use ignore::WalkBuilder;
use regex::RegexSet;
use std::path::PathBuf;

pub struct Walked {
    pub files: Vec<PathBuf>,
    /// Native inventory (replaces the original's find|sed shell one-liners).
    pub ext_histogram: Vec<(String, usize)>,
    pub git_dirs: Vec<String>,
    pub dot_files: Vec<String>,
}

pub fn walk(cfg: &Config, root: &std::path::Path, skip: &Skip) -> Result<Walked> {
    let skip_dirs = RegexSet::new(&skip.dirs).context("compiling skip.dirs")?;
    let skip_exts = RegexSet::new(&skip.exts).context("compiling skip.exts")?;
    let apply_skip = !cfg.no_skip;
    // Never scan our own output directory (it may sit inside the target).
    let out_canon = std::fs::canonicalize(&cfg.out).ok();

    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(false) // we want dotfiles; gitignore still applies unless disabled
        .git_ignore(cfg.gitignore)
        .git_global(cfg.gitignore)
        .git_exclude(cfg.gitignore)
        .ignore(cfg.gitignore)
        .parents(cfg.gitignore)
        .follow_links(false);

    let mut files = Vec::new();
    let mut git_dirs = Vec::new();
    let mut dot_files = Vec::new();
    let mut ext_counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();

    for result in builder.build() {
        let entry = match result {
            Ok(e) => e,
            Err(_) => continue,
        };
        let path = entry.path();
        let path_str = path.to_string_lossy();

        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);

        // Skip the output directory subtree if it lives under the scan root.
        if let Some(oc) = &out_canon {
            if std::fs::canonicalize(path).map(|c| c.starts_with(oc)).unwrap_or(false) {
                continue;
            }
        }

        // Record .git directories for the inventory regardless of skip policy.
        if is_dir && path.file_name().map(|n| n == ".git").unwrap_or(false) {
            git_dirs.push(path_str.to_string());
        }

        if apply_skip && skip_dirs.is_match(&path_str) {
            continue;
        }
        if is_dir {
            continue;
        }
        if apply_skip && skip_exts.is_match(&path_str) {
            continue;
        }

        // Inventory: dotfiles (basename starts with '.').
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if name.starts_with('.') {
                dot_files.push(path_str.to_string());
            }
        }
        // Inventory: extension histogram.
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            *ext_counts.entry(format!(".{ext}")).or_insert(0) += 1;
        }

        files.push(path.to_path_buf());
    }

    let mut ext_histogram: Vec<(String, usize)> = ext_counts.into_iter().collect();
    ext_histogram.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));

    Ok(Walked {
        files,
        ext_histogram,
        git_dirs,
        dot_files,
    })
}
