//! Fuzz the line scanner on random/binary/garbage input: it must never panic,
//! regardless of bytes. Uses a deterministic LCG so failures reproduce.
use rcq::config::Config;
use rcq::rules::{self, compiled::Engine};
use rcq::scan::Scanner;
use std::path::PathBuf;

fn test_config(target: PathBuf, out: PathBuf) -> Config {
    Config {
        target,
        out,
        formats: vec![rcq::config::Format::Text],
        checks: None,
        categories: None,
        min_severity: None,
        min_confidence: None,
        scan_all_files: true, // make every rule applicable to maximise coverage
        scan_all_code: false,
        no_skip: true,
        scan_binaries: true, // force the scanner to chew on binary bytes
        gitignore: false,
        rules_dir: None,
        tools: None,
        jobs: Some(1),
        progress: false,
        quiet: true,
        verbose: 0,
        df_window: 1000,
        max_line_bytes: 65536,
        project_depth: 0,
        assume_yes: true,
    }
}

#[test]
fn scanner_never_panics_on_garbage() {
    let corpus = rules::load(None).unwrap();
    let all_code = corpus.all_code_files.clone();
    let eng = Engine::build(corpus.rules).unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let cfg = test_config(tmp.path().to_path_buf(), tmp.path().join("out"));
    let scanner = Scanner {
        eng: &eng,
        file_checks: &[],
        cfg: &cfg,
        all_code_files: &all_code,
    };

    let mut state: u64 = 0x9E3779B97F4A7C15;
    let mut next = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 33) as u32
    };

    // Kept modest: `cargo test` builds in debug, where the regex engine is far
    // slower than release. This is enough to exercise the byte/line paths.
    for iter in 0..60 {
        let len = (next() % 2048) as usize;
        let mut bytes = Vec::with_capacity(len);
        for _ in 0..len {
            bytes.push((next() & 0xFF) as u8);
        }
        // Sprinkle newlines and known trigger tokens to exercise match paths.
        if iter % 3 == 0 {
            bytes.extend_from_slice(b"\n system(\xff\x00) strcpy(a,b)\n");
        }
        let f = tmp.path().join(format!("fuzz_{iter}.bin"));
        std::fs::write(&f, &bytes).unwrap();
        let _ = scanner.scan(&f); // must not panic
    }
}

#[test]
fn scanner_handles_pathological_lines() {
    let corpus = rules::load(None).unwrap();
    let all_code = corpus.all_code_files.clone();
    let eng = Engine::build(corpus.rules).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let cfg = test_config(tmp.path().to_path_buf(), tmp.path().join("out"));
    let scanner = Scanner {
        eng: &eng,
        file_checks: &[],
        cfg: &cfg,
        all_code_files: &all_code,
    };

    // No trailing newline, CRLF, very long line, lone CR, invalid UTF-8.
    let cases: Vec<Vec<u8>> = vec![
        b"system(x)".to_vec(),
        b"a\r\nsystem(x)\r\n".to_vec(),
        {
            let mut v = vec![b'a'; 1_000_000];
            v.extend_from_slice(b" system(x)");
            v
        },
        b"\r\r\rsystem(x)\r".to_vec(),
        vec![0xC3, 0x28, 0xFF, 0xFE, b'\n', b's', b'y'],
    ];
    for (i, bytes) in cases.iter().enumerate() {
        let f = tmp.path().join(format!("path_{i}.txt"));
        std::fs::write(&f, bytes).unwrap();
        let _ = scanner.scan(&f);
    }
}
