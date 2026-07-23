#!/usr/bin/env python3
"""
extract_rules.py — one-shot migration of the original cq rule corpus into rcq TOML.

Reads ../cq/cq.py — a sibling checkout of the original
(https://github.com/chris-anley/cq), the authoritative source of patterns — and emits:
  rules/<category>.toml     — the LINE_REGEX_CHECKS, grouped by category, with metadata
  rules/file_checks.toml    — FILE_CHECKS (filename-matched)
  rules/tools.toml          — GLOBAL_CHECKS (external tools; opt-in, must be de-shelled in rcq)
  config/defaults.toml      — skip dirs/exts, extension groups, banned C functions

The original `regex` module is not required: we inject a tiny stub that records
`.pattern`, which is all this extractor needs. Patterns are copied verbatim except
the two confirmed malformed-regex fixes (see docs/SPEC.md C.3).

Run from the rcq repo root:  python3 scripts/extract_rules.py
"""
import os
import sys
import types

CQ_DIR = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..", "cq"))
OUT_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))

# --- stub the `regex` module so importing cq.py works without the dependency ---
_stub = types.ModuleType("regex")
class _Pat:
    def __init__(self, pattern, flags=0):
        self.pattern = pattern
        self.flags = flags
def _compile(pattern, flags=0):
    return _Pat(pattern, flags)
_stub.compile = _compile
_stub.IGNORECASE = 2
sys.modules["regex"] = _stub

sys.path.insert(0, CQ_DIR)
import cq  # noqa: E402

# ---------------------------------------------------------------------------
# Metadata seeds (SPEC.md B.3 / C.5). Severity/confidence are *seed* values for
# human review; they do not change default recall.
# ---------------------------------------------------------------------------

# first-token prefix -> category
PREFIX_CATEGORY = {
    "cred": "secret", "rootpwd": "secret", "useradd": "secret", "chpasswd": "secret",
    "export": "secret", "username": "secret", "auth": "secret",
    "cmdi": "command_injection",
    "sqli": "sql_injection",
    "df": "dataflow",
    "c": "memory_safety", "boost": "memory_safety", "asan": "memory_safety", "segv": "memory_safety",
    "dotnet": "dotnet",
    "php": "php",
    "go": "go",
    "py": "python", "python": "python", "workzeug": "python",
    "ruby": "ruby",
    "java": "java",
    "js": "javascript",
    "apple": "apple", "applescript": "apple",
    "crypto": "crypto",
    "rand": "crypto_rng",
    "ssl": "transport_security", "ssh": "transport_security", "trusted": "transport_security",
    "ver": "version_banner",
    "comment": "comment", "todo": "comment", "cve": "comment", "obfuscation": "comment",
    "routing": "routing", "endpoints": "routing", "url": "routing", "intercept": "routing",
    "web": "web", "http": "web", "cors": "web",
    "str": "string_construction", "paths": "string_construction",
    "ml": "ml",
    "file": "filesystem", "fileSystem": "filesystem", "memoryMappedFile": "filesystem",
    "new": "filesystem", "priv": "filesystem", "simpleDB": "filesystem",
    "unreal": "unreal",
    "win": "windows", "createEvent": "windows", "dllimport": "windows", "netsh": "windows",
    "nkt": "windows", "rpc": "windows",
    "insecure": "network", "secure": "network", "mongodb": "network", "rds": "network",
    "const": "network", "uniq": "network", "plaintext": "network",
    "define": "secret", "reference": "misc",
}

CATEGORY_DEFAULTS = {  # category -> (severity, confidence)
    "secret": ("high", "low"),
    "command_injection": ("high", "low"),
    "sql_injection": ("high", "low"),
    "memory_safety": ("high", "low"),
    "dataflow": ("info", "low"),
    "dotnet": ("medium", "low"),
    "php": ("medium", "low"),
    "go": ("medium", "low"),
    "python": ("medium", "low"),
    "ruby": ("medium", "low"),
    "java": ("medium", "low"),
    "javascript": ("medium", "low"),
    "apple": ("medium", "low"),
    "crypto": ("medium", "low"),
    "crypto_rng": ("medium", "low"),
    "transport_security": ("high", "medium"),
    "version_banner": ("info", "medium"),
    "comment": ("info", "low"),
    "routing": ("info", "low"),
    "web": ("info", "low"),
    "string_construction": ("info", "low"),
    "ml": ("info", "low"),
    "filesystem": ("medium", "low"),
    "unreal": ("info", "low"),
    "windows": ("low", "low"),
    "network": ("low", "low"),
    "misc": ("info", "low"),
}

# Rules flagged as high-noise in SPEC.md C.5: force confidence=low + tag.
NOISY = {
    "paths", "insecure_url", "insecure_url2", "secure_url", "str_interp_dollar",
    "str_interp_brace", "file_dot", "cred_base64", "crypto_algorithm_name",
    "comment_todos", "cmdi_options", "cmdi_command", "routing_node_get",
    "routing_node_post", "routing_node_put", "routing_web",
    "ruby_route_get", "ruby_route_post", "ruby_route_put", "ruby_route_match",
    "ruby_route_delete",
}

# Confirmed malformed-regex fixes (SPEC.md C.3): id -> (bad, good)
REGEX_FIXES = {
    "cred_CAPS_secret": ("{1..99}", "{1,99}"),
    "ssl_disable_python4": (".{99}", ".{0,99}"),
}

# CWE hints by category (optional, seed only)
CWE = {
    "command_injection": ["CWE-78"], "sql_injection": ["CWE-89"], "secret": ["CWE-798"],
    "memory_safety": ["CWE-119"], "crypto": ["CWE-327"], "crypto_rng": ["CWE-338"],
    "transport_security": ["CWE-295"], "dataflow": ["CWE-20"],
}


def category_for(rule_id):
    token = rule_id.split("_")[0]
    return PREFIX_CATEGORY.get(token, "misc")


# Build identity map for known extension groups so we can record a friendly label.
GROUP_BY_ID = {}
for gname in ["CFG_FILES", "CS_FILES", "C_FILES", "DOTNET_FILES", "GO_FILES", "HTM_FILES",
              "JAVA_FILES", "JS_FILES", "PHP_FILES", "PL_FILES", "PY_FILES", "RUBY_FILES",
              "APPLE_FILES", "EXTRA_CODE_FILES", "ALL_CODE_FILES"]:
    GROUP_BY_ID[id(getattr(cq, gname))] = gname


def toml_str(s):
    """Emit a TOML literal string. Use triple-quote literal to avoid escaping backslashes/quotes."""
    if "'''" in s:
        # extremely unlikely for these patterns; fall back to basic string with escaping
        esc = s.replace("\\", "\\\\").replace('"', '\\"')
        return '"' + esc + '"'
    return "'''" + s + "'''"


def toml_list(items):
    return "[" + ", ".join(toml_str(i) for i in items) + "]"


def translate_fmt(fmt):
    if fmt is None:
        return None
    return fmt.replace("{fname}", "{path}").replace("{line_num}", "{line}")


# ---------------------------------------------------------------------------
# Extract LINE_REGEX_CHECKS
# ---------------------------------------------------------------------------
seen_ids = {}
rules_by_cat = {}
report = {"renamed": [], "fixed": [], "string_files_bug": [], "noisy": []}

for entry in cq.LINE_REGEX_CHECKS:
    name = entry[0]
    pat = entry[1].pattern
    files = entry[2] if len(entry) > 2 else None
    exclusions = entry[3] if len(entry) > 3 else None
    fmt = entry[4] if len(entry) > 4 else None

    # --- dedup ids (SPEC.md C.1) ---
    orig_name = name
    if name in seen_ids:
        seen_ids[name] += 1
        name = f"{orig_name}_{seen_ids[orig_name]}"
        report["renamed"].append((orig_name, name))
    else:
        seen_ids[name] = 0

    tags = []

    # --- malformed-regex fixes (SPEC.md C.3) ---
    if orig_name in REGEX_FIXES:
        bad, good = REGEX_FIXES[orig_name]
        if bad in pat:
            pat = pat.replace(bad, good)
            tags.append(f"fixed-regex:{bad}->{good}")
            report["fixed"].append((orig_name, bad, good))

    # --- extension filter ---
    extensions = None
    lang_label = None
    if files is None:
        pass
    elif isinstance(files, str):
        # original iterates a str char-by-char (a bug); intended semantics = endswith(files)
        extensions = [files]
        tags.append("string-filter-normalised")
        report["string_files_bug"].append((orig_name, files))
    else:
        extensions = list(files)
        lang_label = GROUP_BY_ID.get(id(files))

    excl = None
    if exclusions:
        excl = [e.pattern for e in exclusions]

    cat = category_for(orig_name)
    sev, conf = CATEGORY_DEFAULTS.get(cat, ("info", "low"))

    if orig_name in NOISY or orig_name.startswith("cred_hash_"):
        conf = "low"
        if orig_name in NOISY:
            tags.append("noisy-candidate")
            report["noisy"].append(orig_name)

    rule = {
        "id": name, "category": cat, "severity": sev, "confidence": conf,
        "pattern": pat, "extensions": extensions, "lang_label": lang_label,
        "exclude": excl, "format": translate_fmt(fmt), "cwe": CWE.get(cat),
        "tags": tags or None,
    }
    rules_by_cat.setdefault(cat, []).append(rule)


# ---------------------------------------------------------------------------
# Emit rule TOML files
# ---------------------------------------------------------------------------
os.makedirs(os.path.join(OUT_ROOT, "rules"), exist_ok=True)
os.makedirs(os.path.join(OUT_ROOT, "config"), exist_ok=True)

HEADER = (
    "# rcq rule corpus — auto-generated by scripts/extract_rules.py from the original cq.py (https://github.com/chris-anley/cq)\n"
    "# DO NOT hand-edit blindly; see docs/SPEC.md Part B.3 for the schema.\n"
    "# `pattern` is a literal TOML string (no escape processing). `extensions` are\n"
    "# lowercase str.endswith tokens (original semantics); absent = all files.\n"
    "# `engine` is intentionally omitted: rcq detects the tier by compile-probe at load.\n\n"
)

total = 0
for cat in sorted(rules_by_cat):
    rules = sorted(rules_by_cat[cat], key=lambda r: r["id"])
    total += len(rules)
    lines = [HEADER]
    for r in rules:
        lines.append("[[rule]]")
        lines.append(f"id = {toml_str(r['id'])}")
        lines.append(f"category = {toml_str(r['category'])}")
        lines.append(f"severity = {toml_str(r['severity'])}")
        lines.append(f"confidence = {toml_str(r['confidence'])}")
        lines.append(f"pattern = {toml_str(r['pattern'])}")
        if r["extensions"]:
            lines.append(f"extensions = {toml_list(r['extensions'])}")
        if r["lang_label"]:
            lines.append(f"lang_label = {toml_str(r['lang_label'])}")
        if r["exclude"]:
            lines.append(f"exclude = {toml_list(r['exclude'])}")
        if r["format"]:
            lines.append(f"format = {toml_str(r['format'])}")
        if r["cwe"]:
            lines.append(f"cwe = {toml_list(r['cwe'])}")
        if r["tags"]:
            lines.append(f"tags = {toml_list(r['tags'])}")
        lines.append("")
    with open(os.path.join(OUT_ROOT, "rules", f"{cat}.toml"), "w") as f:
        f.write("\n".join(lines))

# ---------------------------------------------------------------------------
# Classification of the original GLOBAL_CHECKS + FILE_CHECKS into rcq kinds
# (SPEC.md B.6). `{target}`/`{file}`/`{files}` are rcq-reserved placeholders,
# substituted as separate argv elements (NEVER into a shell string). Other
# braces (e.g. bandit's `{abspath}`) are passed through untouched.
# ---------------------------------------------------------------------------
orig_global = {e[0]: e[2] for e in cq.GLOBAL_CHECKS}
orig_file = {e[0]: (e[1].pattern, e[3]) for e in cq.FILE_CHECKS}

# basic_* are summary stamps, not tools (-> run _summary). Listed here so the
# coverage assertion below knows they were handled.
STAMPS = {"basic_start_time", "basic_path", "basic_end_time"}

# Inventory one-liners -> reimplemented natively from the walker (no subprocess).
INVENTORY = {
    "inventory_extensions": "file-extension histogram (count of files per extension)",
    "inventory_git_repos":  "paths of nested .git directories",
    "inventory_dotfiles":  "paths of dotfiles (names beginning with '.')",
}

# Structured external-tool descriptors (program + argv). enabled=false (opt-in).
TOOL_SPECS = {
    "tool_cloc": dict(program="cloc", args=["--progress-rate=0", "{target}"],
                      scope="global", parser="raw", trust="executes-external-binary"),
    "tool_clamav": dict(program="clamscan", args=["-r", "{target}"],
                        scope="global", parser="raw", trust="executes-external-binary",
                        note="optional AV scan; orthogonal to SAST"),
    "tool_bandit": dict(program="bandit",
                        args=["--ignore-nosec", "-r", "{target}", "--format", "custom",
                              "--msg-template",
                              "{abspath}:{line}: {test_id}[bandit]: {severity}: {msg}"],
                        scope="global", parser="bandit", trust="executes-external-binary",
                        note="msg-template braces are bandit's, not rcq placeholders"),
    "tool_eslint": dict(program="eslint", args=["{target}"],
                        scope="global", parser="raw", trust="runs-repo-config",
                        note="loads project .eslintrc + plugins = code execution from scanned repo"),
    "tool_nsp": dict(program="npm", args=["audit"], scope="per_dir", glob="package.json",
                     parser="raw", trust="network-egress", deprecated_orig="nsp",
                     note="REPLACES EOL nsp; consider osv-scanner instead"),
    # per-file tools (originally in FILE_CHECKS, here unified as tool descriptors)
    "tool_shellcheck": dict(program="shellcheck", args=["{files}"],
                            scope="per_file", glob="*.sh", parser="raw",
                            trust="executes-external-binary"),
    "minor_py_requirements": dict(program="safety", args=["check", "--full-report", "-r", "{file}"],
                                  scope="per_file", glob="requirements.txt", parser="raw",
                                  trust="network-egress", note="contacts vulnerability DB (network)"),
}

# ---------------------------------------------------------------------------
# FILE_CHECKS -> rules/file_checks.toml  (kind = "record" only; tools moved out)
# ---------------------------------------------------------------------------
fc_lines = [HEADER.replace("rule corpus", "filename checks (kind=record; zero-dependency, always on)")]
record_count = 0
for entry in cq.FILE_CHECKS:
    name, pat_obj, fnobj = entry[0], entry[1], entry[2]
    fnname = getattr(fnobj, "__name__", str(fnobj))
    if fnname in ("file_scan_exe", "file_exists"):  # pure "record path" checks
        record_count += 1
        fc_lines.append("[[file_check]]")
        fc_lines.append(f"id = {toml_str(name)}")
        fc_lines.append(f"filename_pattern = {toml_str(pat_obj.pattern)}")
        fc_lines.append("kind = '''record'''")
        fc_lines.append("")
with open(os.path.join(OUT_ROOT, "rules", "file_checks.toml"), "w") as f:
    f.write("\n".join(fc_lines))

# ---------------------------------------------------------------------------
# tools.toml — structured descriptors + native-inventory section + provenance
# ---------------------------------------------------------------------------
t_lines = [HEADER.replace(
    "rule corpus",
    "external tools (opt-in via --tools). Descriptors are argv vectors run WITHOUT a shell.\n"
    "# {target}/{file}/{files} are rcq-reserved placeholders -> separate argv elements.\n"
    "# basic_start_time/basic_path/basic_end_time are NOT tools -> run _summary stamps.")]

t_lines.append("# --- third-party tools (enabled=false; rcq de-shells + captures output) ---\n")
def emit_tool(tid, spec):
    t_lines.append("[[tool]]")
    t_lines.append(f"id = {toml_str(tid)}")
    t_lines.append(f"program = {toml_str(spec['program'])}")
    t_lines.append(f"args = {toml_list(spec['args'])}")
    t_lines.append(f"scope = {toml_str(spec['scope'])}")
    if "glob" in spec:
        t_lines.append(f"glob = {toml_str(spec['glob'])}")
    t_lines.append(f"parser = {toml_str(spec['parser'])}")
    t_lines.append("enabled = false")
    t_lines.append(f"trust = {toml_str(spec['trust'])}")
    if "deprecated_orig" in spec:
        t_lines.append(f"deprecated_orig = {toml_str(spec['deprecated_orig'])}")
    if "note" in spec:
        t_lines.append(f"note = {toml_str(spec['note'])}")
    # provenance: the original shell command (global or per-file)
    oc = orig_global.get(tid) or (orig_file.get(tid, (None, None))[1])
    if oc:
        t_lines.append(f"orig_command = {toml_str(oc)}")
    t_lines.append("")

for tid in TOOL_SPECS:
    emit_tool(tid, TOOL_SPECS[tid])

t_lines.append("# --- inventory: computed natively from the walker, no subprocess (always available) ---\n")
for iid, desc in INVENTORY.items():
    t_lines.append("[[inventory]]")
    t_lines.append(f"id = {toml_str(iid)}")
    t_lines.append(f"description = {toml_str(desc)}")
    oc = orig_global.get(iid)
    if oc:
        t_lines.append(f"orig_command = {toml_str(oc)}")
    t_lines.append("")

with open(os.path.join(OUT_ROOT, "rules", "tools.toml"), "w") as f:
    f.write("\n".join(t_lines))

# coverage assertion: every original GLOBAL/FILE check id is accounted for
all_orig_ids = set(orig_global) | set(orig_file)
classified = set(TOOL_SPECS) | set(INVENTORY) | STAMPS | {
    e[0] for e in cq.FILE_CHECKS if getattr(e[2], "__name__", "") in ("file_scan_exe", "file_exists")}
unhandled = all_orig_ids - classified
assert not unhandled, f"UNCLASSIFIED original checks: {unhandled}"

# ---------------------------------------------------------------------------
# config/defaults.toml — skip lists, extension groups, banned functions
# ---------------------------------------------------------------------------
cfg = ["# rcq default scan config — auto-generated from the original cq.py (https://github.com/chris-anley/cq)\n"]
cfg.append("[skip]")
cfg.append("dirs = " + toml_list([p.pattern for p in cq.SKIP_DIRS]))
cfg.append("exts = " + toml_list([p.pattern for p in cq.SKIP_EXTS]))
cfg.append("")
cfg.append("[extension_groups]")
for gname in ["CFG_FILES", "CS_FILES", "C_FILES", "DOTNET_FILES", "GO_FILES", "HTM_FILES",
              "JAVA_FILES", "JS_FILES", "PHP_FILES", "PL_FILES", "PY_FILES", "RUBY_FILES",
              "APPLE_FILES", "EXTRA_CODE_FILES", "ALL_CODE_FILES"]:
    cfg.append(f"{gname} = " + toml_list(getattr(cq, gname)))
cfg.append("")
cfg.append("# Generated per-C-file as banned_<fn> rules: pattern  \\W<fn>\\s*\\(.{0,99}$")
cfg.append("[banned_functions]")
cfg.append("c_family = " + toml_list(cq.BannedFunctions))
with open(os.path.join(OUT_ROOT, "config", "defaults.toml"), "w") as f:
    f.write("\n".join(cfg) + "\n")

# ---------------------------------------------------------------------------
# Report
# ---------------------------------------------------------------------------
print(f"Line rules emitted: {total} across {len(rules_by_cat)} categories")
print(f"  duplicates renamed: {len(report['renamed'])} -> {report['renamed']}")
print(f"  malformed-regex fixed: {report['fixed']}")
print(f"  string-filter normalised (orig per-char bug): {report['string_files_bug']}")
print(f"  noisy-candidate tagged: {len(report['noisy'])}")
print(f"  categories: {sorted(rules_by_cat)}")
print(f"  file_checks(record): {record_count}  tools: {len(TOOL_SPECS)}  inventory(native): {len(INVENTORY)}  stamps: {len(STAMPS)}")
print(f"  banned_fns: {len(cq.BannedFunctions)}  (all original GLOBAL+FILE checks classified, no leftovers)")
