//! Per-file scanning: binary policy, per-rule extension applicability, the
//! single-pass Tier-1 `RegexSet` prefilter, Tier-2 individual matching,
//! exclusion handling, and filename `FileCheck` matching.
use crate::config::Config;
use crate::hit::Hit;
use crate::rules::compiled::Engine;
use regex::Regex;
use std::path::Path;
use std::sync::Arc;


pub struct CompiledFileCheck {
    pub idx: usize,
    pub re: Regex,
}

pub struct Scanner<'a> {
    pub eng: &'a Engine,
    pub file_checks: &'a [CompiledFileCheck],
    pub cfg: &'a Config,
    pub all_code_files: &'a [String],
}

#[derive(Default)]
pub struct FileOutcome {
    pub hits: Vec<Hit>,
    /// (file_check rules index, path) for filename `record` checks.
    pub file_hits: Vec<(usize, Arc<str>)>,
    pub read_error: bool,
    pub skipped_binary: bool,
    pub long_lines_skipped: usize,
}

impl<'a> Scanner<'a> {
    fn rule_applies(&self, rule_exts: &[String], lower_path: &str) -> bool {
        if self.cfg.scan_all_files {
            return true;
        }
        let exts = if self.cfg.scan_all_code {
            self.all_code_files
        } else {
            rule_exts
        };
        if exts.is_empty() {
            return true;
        }
        exts.iter().any(|e| lower_path.ends_with(e.as_str()))
    }

    pub fn scan(&self, path: &Path) -> FileOutcome {
        let mut out = FileOutcome::default();
        let path_str: Arc<str> = Arc::from(path.to_string_lossy().as_ref());
        let lower_path = path_str.to_lowercase();

        // Filename FILE_CHECKS (run regardless of file contents).
        for fc in self.file_checks {
            if fc.re.is_match(&path_str) {
                out.file_hits.push((fc.idx, Arc::clone(&path_str)));
            }
        }

        // Precompute per-rule applicability for this file.
        let applicable: Vec<bool> = self
            .eng
            .rules
            .iter()
            .map(|r| self.rule_applies(&r.extensions, &lower_path))
            .collect();
        let any_line_rule = applicable.iter().any(|&b| b);
        if !any_line_rule {
            return out;
        }
        // Which Tier-1 chunks contain at least one applicable rule for this file.
        let chunk_active: Vec<bool> = self
            .eng
            .chunks
            .iter()
            .map(|c| c.idxs.iter().any(|&i| applicable[i]))
            .collect();

        let buf = match std::fs::read(path) {
            Ok(b) => b,
            Err(_) => {
                out.read_error = true;
                return out;
            }
        };

        // Binary policy: skip files containing NUL unless --all.
        if !self.cfg.scan_binaries {
            let probe = &buf[..buf.len().min(8192)];
            if memchr::memchr(0, probe).is_some() {
                out.skipped_binary = true;
                return out;
            }
        }

        // Lines are matched WITHOUT their terminator (CRLF and LF alike):
        // `^`/`$` are exactly start/end of line, and boundary intent lives in
        // the patterns (`\b`, `(?:\W|$)`), so no delimiter character needs to
        // exist at column 0, end of line, or end of file.
        let content: &[u8] = &buf;
        let mut line_num: u64 = 0;
        let mut start = 0usize;
        while start < content.len() {
            let (end, terminated) = match memchr::memchr(b'\n', &content[start..]) {
                Some(off) => (start + off, true),
                None => (content.len(), false),
            };
            line_num += 1;
            let body = &content[start..end];
            let next = if terminated { end + 1 } else { end };
            let has_cr = body.last() == Some(&b'\r');
            let body = &body[..body.len() - usize::from(has_cr)];
            start = next;
            // Bound worst-case matching on pathological megabyte-long lines.
            if self.cfg.max_line_bytes != 0 && body.len() > self.cfg.max_line_bytes {
                out.long_lines_skipped += 1;
                continue;
            }
            if body.is_empty() {
                // Blank line: only rules matching the empty string (none in
                // the stock corpus) can fire; skip the tier machinery.
                for &ridx in &self.eng.blank_matchers {
                    if applicable[ridx] {
                        self.emit(ridx, "", &path_str, line_num, &mut out);
                    }
                }
                continue;
            }
            let line = String::from_utf8_lossy(body);
            let s: &str = &line;

            // Tier 1: one automaton pass per (active) chunk.
            for (ci, chunk) in self.eng.chunks.iter().enumerate() {
                if !chunk_active[ci] {
                    continue;
                }
                for set_pos in chunk.set.matches(s).iter() {
                    let ridx = chunk.idxs[set_pos];
                    if !applicable[ridx] {
                        continue;
                    }
                    self.emit(ridx, s, &path_str, line_num, &mut out);
                }
            }
            // Tier 2: backref/look-around rules, run individually.
            for &ridx in &self.eng.tier2 {
                if !applicable[ridx] {
                    continue;
                }
                self.emit(ridx, s, &path_str, line_num, &mut out);
            }
        }

        out
    }

    fn emit(&self, ridx: usize, line: &str, path: &Arc<str>, line_num: u64, out: &mut FileOutcome) {
        let cr = &self.eng.compiled[ridx];
        let Some(caps) = cr.cap.captures(line) else {
            return;
        };
        // Exclusion: suppress if any exclusion regex also matches the line.
        if cr.excludes.iter().any(|ex| ex.is_match(line)) {
            return;
        }
        out.hits.push(Hit {
            rule_idx: ridx,
            path: Arc::clone(path),
            line: line_num,
            col: caps.col,
            g0: caps.g0,
            g1: caps.g1,
            g2: caps.g2,
            g3: caps.g3,
        });
    }
}
