#!/usr/bin/env python3
"""Differential harness: run the original cq.py and the new rcq over the same
fixture tree and diff their line-rule findings.

Contract: rcq must find a SUPERSET of the original's findings.
  * anything the original finds that rcq misses is a hard failure;
  * anything extra rcq finds must appear, exactly, in EXPECTED_ONLY_RCQ —
    the reviewed list of hits the original *incorrectly missed* (see the
    delimiter-correctness deltas below). Unexpected extras fail; stale
    allowlist entries that no longer fire also fail.

Normalisation applied so the comparison is apples-to-apples:
  * paths reduced to fixture-relative;
  * duplicate-id suffixes (`_1`,`_2`,...) collapsed to their base name, since the
    original appends all duplicates to one file (SPEC C.1);
  * excluded from the diff (documented deltas): the 2 intentionally-fixed
    regexes, all external-tool / inventory / timing outputs, dataflow *_issues
    (the merge logic was corrected), and filename `record` checks.

Usage:  python3 scripts/differential.py [fixtures_dir]
"""
import glob
import os
import re
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
# Sibling checkout of the original (https://github.com/chris-anley/cq).
CQ = os.path.normpath(os.path.join(REPO, "..", "cq", "cq.py"))
RCQ = os.path.join(REPO, "target", "release", "rcq")

EXCLUDE_PREFIX = ("tool_", "inventory_", "basic_", "cloc", "bandit", "clamscan", "eslint", "nsp")
EXCLUDE_EXACT = {"cred_CAPS_secret", "ssl_disable_python4"}  # 2 fixed regexes (C.3)
# filename record checks (FILE_CHECKS) — not line rules
EXCLUDE_EXACT |= {"exe_scan", "minor_file_h5", "minor_file_hd5", "minor_file_hdf5",
                  "file_pkl", "minor_file_pt", "file_secret",
                  "minor_py_requirements", "shell_scan"}

# Delimiter-correctness deltas: hits the original MISSES because it (a) requires
# a consumed leading delimiter char, so column-0 matches are lost (rcq patterns
# use `(?:^|\W)`); (b) passes the final unterminated line without a trailing
# '\n', so EOF-flush matches are lost (rcq appends one); (c) carries an
# unescaped mid-pattern `$` in the crypt-format cred_hash rules, making them
# dead (rcq escapes the literal `$1$salt$hash` separators).
# Tuples are (collapsed rule, fixture-relative path, line, norm_text(matched)).
EXPECTED_ONLY_RCQ = {
    # (a) column-0 boundary matches
    ("banned_gets", "boundary_col0.c", "3", "gets(buf"),
    ("banned_strcpy", "boundary_col0.c", "2", "strcpy(dst, src"),
    ("c_gets", "boundary_col0.c", "3", "gets(buf"),
    ("cmdi_system_noempty", "boundary_col0.c", "4", "system(cmd"),
    # (b) end-of-file-without-newline matches
    ("cred_hash_Radmin2", "eol_cases.py", "6", "3061837c4f9debaf19d4539bfa0074c1"),
    ("cred_hash_md4_md5", "eol_cases.py", "6", "3061837c4f9debaf19d4539bfa0074c1"),
    # (c) resurrected crypt-format cred_hash rules
    ("cred_hash", "cred_hash_crypt.txt", "2", "1$saltsalt$q1XVvdgHZaduZoGSGyPYT1:19000:0:99999:7"),
    ("cred_hash", "cred_hash_crypt.txt", "3", "6$longsalt$hashhash12345678:19000:0:99999:7"),
    ("cred_hash", "cred_hash_crypt.txt", "4", "8$abcd1234$wxyz5678efgh:0:0"),
}


def collapse(name: str) -> str:
    return re.sub(r"_\d+$", "", name)


def norm_text(text: str) -> str:
    """Normalise a matched span for comparison: strip leading/trailing non-word
    runs. rcq patterns assert boundaries (\\b) where the original consumed
    delimiter characters (\\W), so spans may differ by an edge delimiter; the
    flagged (rule, file, line) must still agree exactly."""
    return re.sub(r"^\W+|\W+$", "", text)


def excluded(name: str) -> bool:
    return (name == "_summary"
            or name.startswith(EXCLUDE_PREFIX)
            # dataflow proximity dumps: orig "_issues" (double-.txt bug) / rcq "_leads"
            or "_issues" in name
            or "_leads" in name
            or name in EXCLUDE_EXACT)


def load(outdir: str, root: str):
    found = set()
    for path in glob.glob(os.path.join(outdir, "*.txt")):
        name = os.path.basename(path)[:-4]
        if excluded(name):
            continue
        rule = collapse(name)
        try:
            with open(path, "r", errors="replace") as fh:
                for line in fh:
                    line = line.rstrip("\n")
                    if not line:
                        continue
                    parts = line.split(":", 2)
                    if len(parts) < 3:
                        continue
                    fpath, lineno, text = parts
                    rel = os.path.relpath(fpath, root)
                    found.add((rule, rel, lineno, norm_text(text)))
        except OSError:
            pass
    return found


def main():
    root = sys.argv[1] if len(sys.argv) > 1 else os.path.join(REPO, "tests", "fixtures", "corpus")
    root = os.path.abspath(root)
    if not os.path.isdir(root):
        sys.exit(f"fixtures dir not found: {root}")
    if not os.path.exists(RCQ):
        sys.exit(f"rcq binary not built: {RCQ} (run `cargo build --release`)")

    out_orig = tempfile.mkdtemp(prefix="cq_orig_")
    out_rcq = tempfile.mkdtemp(prefix="cq_rcq_")

    # Original scans CWD and takes the output dir as the positional arg.
    subprocess.run([sys.executable, CQ, out_orig], cwd=root,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    # rcq: explicit target + -o; disable gitignore so both see the same files.
    subprocess.run([RCQ, root, "-o", out_rcq, "--no-gitignore", "-q"],
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    orig = load(out_orig, root)
    rcq = load(out_rcq, root)

    only_orig = sorted(orig - rcq)
    only_rcq = set(rcq - orig)
    common = orig & rcq

    unexpected = sorted(only_rcq - EXPECTED_ONLY_RCQ)
    stale = sorted(EXPECTED_ONLY_RCQ - only_rcq)

    print(f"fixtures:      {root}")
    print(f"common:        {len(common)}")
    print(f"only original: {len(only_orig)}")
    print(f"only rcq:      {len(only_rcq)} ({len(EXPECTED_ONLY_RCQ)} expected)")

    def dump(label, items):
        if items:
            print(f"\n--- {label} ({len(items)}) ---")
            for rule, rel, ln, text in items[:60]:
                print(f"  {rule}  {rel}:{ln}:{text}")

    dump("ONLY IN ORIGINAL (missing from rcq — recall regression)", only_orig)
    dump("UNEXPECTED EXTRAS (not in EXPECTED_ONLY_RCQ)", unexpected)
    dump("STALE ALLOWLIST ENTRIES (expected but did not fire)", stale)

    if not only_orig and not unexpected and not stale:
        print("\nOK: rcq finds a superset; extras match the documented deltas exactly.")
        return 0
    print("\nDIFFERENCES present — review against the documented deltas above.")
    return 1


if __name__ == "__main__":
    sys.exit(main())
