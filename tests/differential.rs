//! Differential parity vs the original `cq.py` over the fixtures tree. Driven by
//! `scripts/differential.py`, which normalizes for the documented intentional
//! deltas. Auto-skips (passing) when prerequisites are absent (no python3, no
//! `regex` module, or the sibling `../cq/cq.py` checkout), so the suite stays
//! portable; runs for real wherever the original is available.
use std::path::Path;
use std::process::Command;

fn have(cmd: &str, args: &[&str]) -> bool {
    Command::new(cmd)
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[test]
fn differential_parity_with_cq_py() {
    let repo = env!("CARGO_MANIFEST_DIR");
    let cq = Path::new(repo).join("..").join("cq").join("cq.py");
    if !cq.exists() {
        eprintln!(
            "SKIP: original ../cq/cq.py not present \
             (clone https://github.com/chris-anley/cq to ../cq to run this test)"
        );
        return;
    }
    if !have("python3", &["-c", "import regex"]) {
        eprintln!("SKIP: python3 with the `regex` module is required for the original");
        return;
    }
    // Ensure the release binary the harness invokes exists.
    assert!(
        have("cargo", &["build", "--release", "--quiet"]),
        "cargo build --release failed"
    );

    let status = Command::new("python3")
        .arg(Path::new(repo).join("scripts").join("differential.py"))
        .status()
        .expect("running differential.py");
    assert!(
        status.success(),
        "differential parity failed — see harness output above"
    );
}
