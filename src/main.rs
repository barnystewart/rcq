//! rcq — Rust CQ. Orchestration: resolve config, load+compile the corpus once,
//! then scan one project (default) or many (`--project-depth`) in turn, each
//! parallel internally, writing per-project output and an aggregate index.
use anyhow::{Context, Result};
use rcq::config::{Cli, Config, Format, Kind};
use rcq::rules::compiled::Engine;
use rcq::rules::{FileCheck, Skip, Tool};
use rcq::scan::{CompiledFileCheck, FileOutcome, Scanner};
use rcq::{dataflow, output, report, rules, tools, walk};
use clap::Parser;
use rayon::prelude::*;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn main() {
    if let Err(e) = run() {
        eprintln!("rcq: error: {e:#}");
        std::process::exit(1);
    }
}

/// Read-only context shared across every project in a run.
struct Ctx<'a> {
    cfg: &'a Config,
    eng: &'a Engine,
    file_checks_meta: &'a [FileCheck],
    file_checks: &'a [CompiledFileCheck],
    tools_meta: &'a [Tool],
    all_code_files: &'a [String],
    skip: &'a Skip,
    tier1: usize,
    tier2: usize,
}

/// Per-project headline numbers, collected for the aggregate index.
struct ProjectStats {
    rel: String,
    files_scanned: usize,
    read_errors: usize,
    long_lines_skipped: usize,
    total_hits: usize,
    leads: usize,
    issues: usize,
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let cfg = Config::from_cli(cli).map_err(anyhow::Error::msg)?;

    if !cfg.target.exists() {
        anyhow::bail!("target {:?} does not exist", cfg.target);
    }

    if let Some(n) = cfg.jobs {
        rayon::ThreadPoolBuilder::new()
            .num_threads(n.max(1))
            .build_global()
            .ok();
    }

    let started = Instant::now();

    // Load + compile the corpus ONCE; the engine is shared across all projects.
    let corpus = rules::load(cfg.rules_dir.as_deref()).context("loading rule corpus")?;
    let file_checks_meta = corpus.file_checks.clone();
    let tools_meta = corpus.tools.clone();
    let skip = corpus.skip.clone();
    let all_code_files = corpus.all_code_files.clone();

    let active = rules::apply_filters(corpus.rules, &cfg).context("applying rule filters")?;
    let eng = Engine::build(active).context("compiling rules")?;
    let (tier1, tier2) = eng.tier_counts();
    if cfg.verbose > 0 {
        eprintln!(
            "[rcq] {} rules active ({tier1} tier-1, {tier2} tier-2)",
            eng.rules.len()
        );
    }

    let mut file_checks: Vec<CompiledFileCheck> = Vec::new();
    for (idx, fc) in file_checks_meta.iter().enumerate() {
        let re = regex::Regex::new(&fc.filename_pattern)
            .with_context(|| format!("compiling file_check '{}'", fc.id))?;
        file_checks.push(CompiledFileCheck { idx, re });
    }

    let ctx = Ctx {
        cfg: &cfg,
        eng: &eng,
        file_checks_meta: &file_checks_meta,
        file_checks: &file_checks,
        tools_meta: &tools_meta,
        all_code_files: &all_code_files,
        skip: &skip,
        tier1,
        tier2,
    };

    if cfg.project_depth == 0 {
        // Single project: <TARGET> itself, output straight to -o (legacy behaviour).
        let stats = scan_project(&ctx, &cfg.target, &cfg.out, None)?;
        if !cfg.quiet {
            print_project_line(&stats, &cfg.out, started.elapsed().as_millis());
            warn_skips(&stats, &cfg);
        }
        return Ok(());
    }

    // Batch mode: enumerate project dirs at exactly `project_depth` below target.
    let projects = enumerate_projects(&cfg.target, cfg.project_depth, &cfg.out)
        .context("enumerating project directories")?;
    if projects.is_empty() {
        eprintln!(
            "[rcq] no directories found at depth {} under {} — nothing to scan",
            cfg.project_depth,
            cfg.target.display()
        );
        return Ok(());
    }

    // Confirmation stage: list the projects (largest first) with sizes + file
    // counts, then ask before committing to a potentially large scan.
    if !confirm_projects(&cfg, &projects)? {
        eprintln!("[rcq] aborted — nothing scanned.");
        return Ok(());
    }

    let mut all_stats = Vec::new();
    for (root, rel) in &projects {
        let outdir = cfg.out.join(rel);
        if cfg.progress || cfg.verbose > 0 {
            eprintln!("[rcq] scanning project {rel}");
        }
        match scan_project(&ctx, root, &outdir, Some(rel)) {
            Ok(stats) => {
                if !cfg.quiet {
                    print_project_line(&stats, &outdir, 0);
                    warn_skips(&stats, &cfg);
                }
                all_stats.push(stats);
            }
            Err(e) => eprintln!("[rcq] project {rel} failed: {e:#}"),
        }
    }

    write_index(&cfg.out, &all_stats, started.elapsed().as_millis(), &cfg.target)?;
    if !cfg.quiet {
        let hits: usize = all_stats.iter().map(|s| s.total_hits).sum();
        let leads: usize = all_stats.iter().map(|s| s.leads).sum();
        let issues: usize = all_stats.iter().map(|s| s.issues).sum();
        eprintln!(
            "[rcq] done: {} projects, {hits} hits ({leads} leads, {issues} issues) in {} ms -> {}",
            all_stats.len(),
            started.elapsed().as_millis(),
            cfg.out.display()
        );
    }
    Ok(())
}

/// Scan one project rooted at `root`, writing all artifacts under `outdir`.
fn scan_project(ctx: &Ctx, root: &Path, outdir: &Path, rel: Option<&str>) -> Result<ProjectStats> {
    let started_wall = wall_clock();
    let started = Instant::now();

    let walked = walk::walk(ctx.cfg, root, ctx.skip)
        .with_context(|| format!("walking {}", root.display()))?;

    let scanner = Scanner {
        eng: ctx.eng,
        file_checks: ctx.file_checks,
        cfg: ctx.cfg,
        all_code_files: ctx.all_code_files,
    };

    let outcomes: Vec<FileOutcome> = walked.files.par_iter().map(|p| scanner.scan(p)).collect();

    let mut hits = Vec::new();
    let mut file_hits = Vec::new();
    let mut read_errors = 0usize;
    let mut binaries_skipped = 0usize;
    let mut files_scanned = 0usize;
    let mut long_lines_skipped = 0usize;
    for mut o in outcomes {
        if o.read_error {
            read_errors += 1;
        } else if o.skipped_binary {
            binaries_skipped += 1;
        } else {
            files_scanned += 1;
        }
        long_lines_skipped += o.long_lines_skipped;
        hits.append(&mut o.hits);
        file_hits.append(&mut o.file_hits);
    }

    hits.sort_by(|a, b| {
        a.rule_idx
            .cmp(&b.rule_idx)
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.col.cmp(&b.col))
    });

    std::fs::create_dir_all(outdir).with_context(|| format!("creating outdir {outdir:?}"))?;

    for fmt in &ctx.cfg.formats {
        match fmt {
            Format::Text => output::text::write_text(outdir, ctx.eng, &hits)?,
            Format::Json => output::json::write_json(outdir, ctx.eng, &hits)?,
            Format::Sarif => output::sarif::write_sarif(outdir, ctx.eng, &hits)?,
        }
    }

    report::write_file_checks(outdir, ctx.file_checks_meta, &file_hits)?;
    report::write_inventory(outdir, &walked)?;
    report::write_notes(outdir, ctx.eng, &hits, ctx.file_checks_meta, &file_hits)?;
    let df_leads = dataflow::run(outdir, ctx.eng, &hits, ctx.cfg)?;

    let tool_report = if ctx.cfg.tools.is_some() {
        tools::run_in(ctx.cfg, outdir, ctx.tools_meta, &walked.files)
    } else {
        tools::ToolReport {
            ran: Vec::new(),
            missing: Vec::new(),
            skipped: Vec::new(),
        }
    };
    for m in &tool_report.missing {
        eprintln!("[rcq] tool missing: {m}");
    }

    let issues = hits
        .iter()
        .filter(|h| ctx.eng.rules[h.rule_idx].kind == Kind::Issue)
        .count();
    let leads = hits.len() - issues;

    let summary = report::Summary {
        target: root.to_string_lossy().to_string(),
        started: started_wall,
        ended: wall_clock(),
        elapsed_ms: started.elapsed().as_millis(),
        files_scanned,
        binaries_skipped,
        read_errors,
        long_lines_skipped,
        df_leads,
        tier1: ctx.tier1,
        tier2: ctx.tier2,
        eng: ctx.eng,
        hits: &hits,
        tools_ran: &tool_report.ran,
        tools_missing: &tool_report.missing,
    };
    report::write_summary(outdir, &summary)?;

    Ok(ProjectStats {
        rel: rel.unwrap_or("").to_string(),
        files_scanned,
        read_errors,
        long_lines_skipped,
        total_hits: hits.len(),
        leads,
        issues,
    })
}

/// Collect directories exactly `depth` levels below `target`, returning each as
/// (absolute-ish path, relative path string with '/' separators). Dotdirs
/// (.git, …) and the output dir are skipped.
fn enumerate_projects(target: &Path, depth: usize, out: &Path) -> Result<Vec<(PathBuf, String)>> {
    let out_canon = std::fs::canonicalize(out).ok();
    let mut found = Vec::new();
    recurse_depth(target, target, depth, out_canon.as_deref(), &mut found)?;
    found.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(found)
}

fn recurse_depth(
    dir: &Path,
    base: &Path,
    remaining: usize,
    out_canon: Option<&Path>,
    found: &mut Vec<(PathBuf, String)>,
) -> Result<()> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(_) => return Ok(()),
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        // Skip dotdirs (so .git etc. are never treated as a project).
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        // Skip the output directory if it lives inside the target tree.
        if let Some(oc) = out_canon {
            if std::fs::canonicalize(&path).map(|c| c.starts_with(oc)).unwrap_or(false) {
                continue;
            }
        }
        if remaining == 1 {
            let rel = path
                .strip_prefix(base)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            found.push((path, rel));
        } else {
            recurse_depth(&path, base, remaining - 1, out_canon, found)?;
        }
    }
    Ok(())
}

/// Show the discovered projects (count, names, sizes, file counts) and ask the
/// user to proceed. Returns true to continue. Bypassed by `--yes`; when stdin is
/// not a terminal it proceeds automatically (with a note) so CI doesn't hang.
fn confirm_projects(cfg: &Config, projects: &[(PathBuf, String)]) -> Result<bool> {
    // Size each project (metadata-only walk, parallel) — much cheaper than scanning.
    let sized: Vec<(&str, u64, usize)> = projects
        .par_iter()
        .map(|(path, rel)| {
            let (bytes, files) = dir_size(path);
            (rel.as_str(), bytes, files)
        })
        .collect();
    let mut display = sized.clone();
    display.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0))); // largest first

    let total_bytes: u64 = sized.iter().map(|s| s.1).sum();
    let total_files: usize = sized.iter().map(|s| s.2).sum();

    eprintln!(
        "[rcq] --project-depth {} found {} project(s) under {}:",
        cfg.project_depth,
        projects.len(),
        cfg.target.display()
    );
    eprintln!("      {:>10}  {:>8}  project", "size", "files");
    for (rel, bytes, files) in &display {
        eprintln!("      {:>10}  {:>8}  {}", human_bytes(*bytes), files, rel);
    }
    eprintln!(
        "      {:>10}  {:>8}  TOTAL",
        human_bytes(total_bytes),
        total_files
    );

    if cfg.assume_yes {
        return Ok(true);
    }

    // Show the prompt only on a real terminal (cosmetic), but always read the
    // answer from stdin so a piped `y`/`n` works too.
    if std::io::stdin().is_terminal() {
        eprint!("[rcq] Scan these {} project(s)? [y/N] ", projects.len());
        std::io::stderr().flush().ok();
    }
    let mut answer = String::new();
    let n = std::io::stdin().read_line(&mut answer)?;
    if n == 0 {
        // EOF with no answer (e.g. stdin from /dev/null) — don't guess; require --yes.
        eprintln!("[rcq] no confirmation received; aborting. Pass --yes to run unattended.");
        return Ok(false);
    }
    Ok(matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes"))
}

/// Recursively sum regular-file sizes under `dir` (bytes, file count). Iterative
/// to avoid deep recursion; symlinks are not followed (DirEntry file_type).
fn dir_size(dir: &Path) -> (u64, usize) {
    let mut bytes = 0u64;
    let mut files = 0usize;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            match e.file_type() {
                Ok(ft) if ft.is_dir() => stack.push(e.path()),
                Ok(ft) if ft.is_file() => {
                    if let Ok(m) = e.metadata() {
                        bytes += m.len();
                        files += 1;
                    }
                }
                _ => {} // skip symlinks/other
            }
        }
    }
    (bytes, files)
}

/// Human-readable byte size (1 decimal place above KB).
fn human_bytes(b: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{b} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

/// `_index.txt`: one row per project with headline counts, plus totals.
fn write_index(out: &Path, stats: &[ProjectStats], elapsed_ms: u128, target: &Path) -> Result<()> {
    std::fs::create_dir_all(out).with_context(|| format!("creating outdir {out:?}"))?;
    let mut lines = vec![
        "# rcq batch index".to_string(),
        format!("target      {}", target.display()),
        format!("projects    {}", stats.len()),
        format!("elapsed_ms  {elapsed_ms}"),
        String::new(),
        format!(
            "{:>8} {:>8} {:>8} {:>8}  project",
            "hits", "leads", "issues", "files"
        ),
    ];
    for s in stats {
        lines.push(format!(
            "{:>8} {:>8} {:>8} {:>8}  {}",
            s.total_hits, s.leads, s.issues, s.files_scanned, s.rel
        ));
    }
    let (h, l, i, f) = stats.iter().fold((0, 0, 0, 0), |(h, l, i, f), s| {
        (h + s.total_hits, l + s.leads, i + s.issues, f + s.files_scanned)
    });
    lines.push(String::new());
    lines.push(format!("{h:>8} {l:>8} {i:>8} {f:>8}  TOTAL"));
    output::write_lines(&out.join("_index.txt"), lines)
}

fn print_project_line(s: &ProjectStats, outdir: &Path, elapsed_ms: u128) {
    if elapsed_ms > 0 {
        eprintln!(
            "[rcq] {} hits ({} leads, {} issues) across {} files in {} ms -> {}",
            s.total_hits, s.leads, s.issues, s.files_scanned, elapsed_ms, outdir.display()
        );
    } else {
        eprintln!(
            "[rcq]   {} hits ({} leads, {} issues), {} files -> {}",
            s.total_hits, s.leads, s.issues, s.files_scanned, outdir.display()
        );
    }
}

fn warn_skips(s: &ProjectStats, cfg: &Config) {
    if s.read_errors > 0 {
        eprintln!("[rcq] {} files could not be read", s.read_errors);
    }
    if s.long_lines_skipped > 0 {
        eprintln!(
            "[rcq] warning: {} line(s) exceeded --max-line-bytes ({}) and were NOT scanned (possible missed leads/issues)",
            s.long_lines_skipped, cfg.max_line_bytes
        );
    }
}

/// "YYYY-MM-DD HH:MM:SS UTC" from the system clock (no chrono dependency).
fn wall_clock() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (y, mo, d, h, mi, s) = civil_from_unix(secs as i64);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02} UTC")
}

/// Convert Unix seconds to civil UTC (Howard Hinnant's days_from_civil inverse).
fn civil_from_unix(secs: i64) -> (i64, i64, i64, i64, i64, i64) {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (h, mi, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d, h, mi, s)
}
