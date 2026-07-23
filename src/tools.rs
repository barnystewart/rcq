//! Opt-in external tools (`--tools`). Every tool runs via `std::process::Command`
//! as an argv vector — never a shell string — so target/file paths are inert
//! argument values (the original's shell-injection class is eliminated). Output
//! is captured by rcq and written to `tool_<id>.txt`; missing tools are reported.
use crate::config::Config;
use crate::output::write_lines;
use crate::rules::Tool;
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct ToolReport {
    pub ran: Vec<String>,
    pub missing: Vec<String>,
    pub skipped: Vec<String>,
}

fn selected(tool: &Tool, want: &[String]) -> bool {
    if want.iter().any(|w| w == "all") {
        return true;
    }
    let short = tool
        .id
        .trim_start_matches("tool_")
        .trim_start_matches("minor_");
    want.iter()
        .any(|w| w == &tool.id || w == short || w == &tool.program)
}

fn glob_matches(glob: &str, path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if let Some(suffix) = glob.strip_prefix("*.") {
        name.to_ascii_lowercase().ends_with(&format!(".{}", suffix.to_ascii_lowercase()))
    } else {
        name == glob
    }
}

/// Substitute placeholders into an argv vector. `{target}` -> target dir,
/// `{file}` -> a single path, `{files}` -> expands to one arg per path.
fn build_argv(args: &[String], target: &str, files: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for a in args {
        match a.as_str() {
            "{target}" => out.push(target.to_string()),
            "{file}" => {
                if let Some(f) = files.first() {
                    out.push(f.clone());
                }
            }
            "{files}" => out.extend(files.iter().cloned()),
            other => out.push(other.to_string()),
        }
    }
    out
}

fn run_capture(program: &str, argv: &[String], cwd: Option<&Path>) -> Result<(i32, Vec<u8>), std::io::Error> {
    let mut cmd = Command::new(program);
    cmd.args(argv);
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    let out = cmd.output()?;
    let mut buf = out.stdout;
    buf.extend_from_slice(&out.stderr);
    Ok((out.status.code().unwrap_or(-1), buf))
}

pub fn run_in(cfg: &Config, outdir: &Path, tools: &[Tool], files: &[PathBuf]) -> ToolReport {
    let want = cfg.tools.clone().unwrap_or_default();
    let mut report = ToolReport {
        ran: Vec::new(),
        missing: Vec::new(),
        skipped: Vec::new(),
    };
    let target = cfg.target.to_string_lossy().to_string();

    for tool in tools {
        if !selected(tool, &want) {
            continue;
        }
        if cfg.progress {
            eprintln!("[tools] running {}", tool.id);
        }

        let invocations: Vec<(Vec<String>, Option<PathBuf>)> = match tool.scope.as_str() {
            "global" => vec![(build_argv(&tool.args, &target, &[]), None)],
            "per_file" => {
                let glob = tool.glob.clone().unwrap_or_default();
                let matched: Vec<String> = files
                    .iter()
                    .filter(|p| glob_matches(&glob, p))
                    .map(|p| p.to_string_lossy().to_string())
                    .collect();
                if matched.is_empty() {
                    report.skipped.push(format!("{} (no matching files)", tool.id));
                    continue;
                }
                if tool.args.iter().any(|a| a == "{file}") {
                    matched
                        .iter()
                        .map(|f| (build_argv(&tool.args, &target, std::slice::from_ref(f)), None))
                        .collect()
                } else {
                    vec![(build_argv(&tool.args, &target, &matched), None)]
                }
            }
            "per_dir" => {
                let glob = tool.glob.clone().unwrap_or_default();
                let mut dirs: Vec<PathBuf> = files
                    .iter()
                    .filter(|p| glob_matches(&glob, p))
                    .filter_map(|p| p.parent().map(|d| d.to_path_buf()))
                    .collect();
                dirs.sort();
                dirs.dedup();
                if dirs.is_empty() {
                    report.skipped.push(format!("{} (no matching dirs)", tool.id));
                    continue;
                }
                dirs.into_iter()
                    .map(|d| (build_argv(&tool.args, &target, &[]), Some(d)))
                    .collect()
            }
            other => {
                report.skipped.push(format!("{} (unknown scope '{other}')", tool.id));
                continue;
            }
        };

        let mut captured: Vec<String> = Vec::new();
        let mut not_found = false;
        for (argv, cwd) in invocations {
            match run_capture(&tool.program, &argv, cwd.as_deref()) {
                Ok((_code, buf)) => {
                    for line in String::from_utf8_lossy(&buf).lines() {
                        captured.push(line.to_string());
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    not_found = true;
                    break;
                }
                Err(e) => {
                    captured.push(format!("[rcq] error running {}: {e}", tool.program));
                }
            }
        }

        if not_found {
            report.missing.push(format!("{} ('{}' not on PATH)", tool.id, tool.program));
            continue;
        }
        // Prepend the descriptor's notes so captured output is self-documenting.
        let mut out_lines = Vec::new();
        if let Some(d) = &tool.description {
            out_lines.push(format!("# rcq: {d}"));
        }
        if let Some(t) = &tool.triage {
            out_lines.push(format!("# rcq triage: {t}"));
        }
        if !out_lines.is_empty() {
            out_lines.push(String::new());
        }
        out_lines.extend(captured);
        let _ = write_lines(&outdir.join(format!("{}.txt", tool.id)), out_lines);
        report.ran.push(tool.id.clone());
    }

    report
}
