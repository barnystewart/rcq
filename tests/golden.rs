//! End-to-end golden test: run the real `rcq` binary over a planted fixture
//! tree and assert the behaviour-compatible text output contains the expected
//! `path:line:match` findings (and that a binary file is skipped by default).
use std::fs;
use std::process::Command;

fn rcq() -> Command {
    Command::new(env!("CARGO_BIN_EXE_rcq"))
}

#[test]
fn planted_findings_fire() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let src = root.join("src");
    fs::create_dir_all(&src).unwrap();

    fs::write(
        src.join("vuln.c"),
        "#include <stdio.h>\nint main(int argc, char**argv){\n    char b[8];\n    strcpy(b, argv[1]);\n    system(argv[1]);\n    gets(b);\n}\n",
    )
    .unwrap();
    fs::write(
        src.join("app.py"),
        "import os\nos.system(\"ls \" + x)\n",
    )
    .unwrap();
    fs::write(
        src.join("q.php"),
        "<?php\n  system($_GET['cmd']);\n",
    )
    .unwrap();
    // A binary file that contains a would-be match — must be skipped by default.
    fs::write(src.join("blob.bin"), b"\x00\x01 system(boom)\n").unwrap();

    let out = root.join("out");
    let status = rcq()
        .arg(root)
        .args(["-o"])
        .arg(&out)
        .arg("-q")
        .status()
        .unwrap();
    assert!(status.success());

    let read = |name: &str| fs::read_to_string(out.join(name)).unwrap_or_default();

    let sys = read("cmdi_system_noempty.txt");
    assert!(sys.contains("vuln.c:5:"), "system in C: {sys}");
    assert!(sys.contains("app.py:2:"), "system in py: {sys}");
    assert!(sys.contains("q.php:2:"), "system in php: {sys}");

    assert!(read("banned_strcpy.txt").contains("vuln.c:4:"));
    assert!(read("banned_gets.txt").contains("vuln.c:6:"));

    // Binary file must NOT appear anywhere in the system output.
    assert!(!sys.contains("blob.bin"), "binary should be skipped: {sys}");

    // Summary exists and reports findings.
    assert!(out.join("_summary.txt").exists());
}

#[test]
fn json_and_sarif_are_valid() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("a.py"), "os.system(cmd)\n").unwrap();
    let out = root.join("out");

    let status = rcq()
        .arg(root)
        .arg("-o")
        .arg(&out)
        .args(["-f", "json,sarif", "-q"])
        .status()
        .unwrap();
    assert!(status.success());

    let jsonl = fs::read_to_string(out.join("hits.jsonl")).unwrap();
    assert!(!jsonl.trim().is_empty());
    for line in jsonl.lines() {
        let rec: serde_json::Value = serde_json::from_str(line).expect("each JSONL line parses");
        // Every hit is classified as a lead or an issue (never "finding").
        let kind = rec["kind"].as_str().expect("kind present");
        assert!(kind == "lead" || kind == "issue", "bad kind {kind}");
    }

    let sarif: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out.join("hits.sarif")).unwrap()).unwrap();
    assert_eq!(sarif["version"], "2.1.0");
    let results = sarif["runs"][0]["results"].as_array().unwrap();
    assert!(!results.is_empty());
    // SARIF result.kind is set (lead->review, issue->fail).
    for r in results {
        let k = r["kind"].as_str().unwrap();
        assert!(k == "review" || k == "fail", "bad sarif kind {k}");
    }
}

#[test]
fn banned_function_is_an_issue() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("a.c"), "int main(){ char b[4]; gets(b); }\n").unwrap();
    let out = root.join("out");
    let status = rcq()
        .arg(root)
        .arg("-o")
        .arg(&out)
        .args(["-f", "json", "-q"])
        .status()
        .unwrap();
    assert!(status.success());
    let jsonl = fs::read_to_string(out.join("hits.jsonl")).unwrap();
    let banned = jsonl
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
        .find(|r| r["rule"] == "banned_gets")
        .expect("banned_gets fired");
    assert_eq!(banned["kind"], "issue", "banned function must be an issue");
}

#[test]
fn boundary_and_eof_matches() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    // A banned call flush at column 0: the leading delimiter is a boundary,
    // not a character to consume.
    fs::write(root.join("col0.c"), "strcpy(d, s);\n").unwrap();
    // A token flush against end-of-file with no trailing newline: EOF is a
    // delimiter like end-of-line.
    fs::write(root.join("eof.py"), "h = 3061837c4f9debaf19d4539bfa0074c1").unwrap();
    // Crypt-format hash: the '$' separators are literal, not anchors.
    fs::write(
        root.join("shadow.txt"),
        "root:$1$saltsalt$q1XVvdgHZaduZoGSGyPYT1:0:0:::\n",
    )
    .unwrap();

    let out = root.join("out");
    let status = rcq().arg(root).arg("-o").arg(&out).arg("-q").status().unwrap();
    assert!(status.success());
    let read = |name: &str| fs::read_to_string(out.join(name)).unwrap_or_default();

    assert!(
        read("banned_strcpy.txt").contains("col0.c:1:"),
        "column-0 banned call must match"
    );
    assert!(
        read("cred_hash_md4_md5.txt").contains("eof.py:1:"),
        "EOF-without-newline token must match"
    );
    assert!(
        read("cred_hash_1.txt").contains("shadow.txt:1:"),
        "crypt-format hash rule must fire"
    );
}

#[test]
fn batch_mode_mirrors_projects() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    // group/project layout at depth 2, with a basename collision across groups.
    for (g, p) in [("g1", "projx"), ("g1", "projy"), ("g2", "projx")] {
        let d = root.join(g).join(p);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("a.py"), "os.system(cmd)\n").unwrap();
    }
    let out = root.join("out");
    let status = rcq()
        .arg(root)
        .arg("-o")
        .arg(&out)
        .args(["--project-depth", "2", "--no-gitignore", "-q", "--yes"])
        .status()
        .unwrap();
    assert!(status.success());

    // Output mirrors structure; the colliding basenames stay separate.
    for (g, p) in [("g1", "projx"), ("g1", "projy"), ("g2", "projx")] {
        let hit = out.join(g).join(p).join("cmdi_system_noempty.txt");
        assert!(hit.exists(), "missing per-project output for {g}/{p}");
        assert!(fs::read_to_string(&hit).unwrap().contains("a.py:1:"));
    }
    // Aggregate index lists every project + a TOTAL.
    let index = fs::read_to_string(out.join("_index.txt")).unwrap();
    assert!(index.contains("g1/projx"));
    assert!(index.contains("g2/projx"));
    assert!(index.contains("TOTAL"));
    // Depth 0 produces no index (sanity: index is batch-only).
    assert!(!out.join("g1").join("projx").join("_index.txt").exists());
}

#[test]
fn batch_confirmation_aborts_without_yes() {
    use std::process::Stdio;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let d = root.join("proj");
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("a.py"), "os.system(cmd)\n").unwrap();
    let out = root.join("out");

    // No --yes and stdin is /dev/null (EOF) → must abort and scan nothing.
    let status = rcq()
        .arg(root)
        .arg("-o")
        .arg(&out)
        .args(["--project-depth", "1", "--no-gitignore", "-q"])
        .stdin(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success()); // graceful abort, not an error
    assert!(!out.exists(), "must not produce output when confirmation is declined");
}

#[test]
fn checks_filter_limits_rules() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("a.py"), "os.system(cmd)\npassword = \"x\"\n").unwrap();
    let out = root.join("out");

    let status = rcq()
        .arg(root)
        .arg("-o")
        .arg(&out)
        .args(["-c", "^cmdi_", "-q"])
        .status()
        .unwrap();
    assert!(status.success());

    // A cmdi rule fired; a non-cmdi rule file must not exist.
    assert!(out.join("cmdi_system_noempty.txt").exists());
    for entry in fs::read_dir(&out).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name.ends_with(".txt")
            && !name.starts_with('_')
            && !name.starts_with("tool_")
            && !name.starts_with("inventory_")
        {
            assert!(
                name.starts_with("cmdi_") || name.starts_with("df_"),
                "unexpected rule output with -c ^cmdi_: {name}"
            );
        }
    }
}
