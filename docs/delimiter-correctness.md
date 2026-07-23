# Delimiter correctness: from consumed characters to boundary assertions

This document records, in full, the July 2026 overhaul of how the rule corpus
expresses token boundaries, and the scanner/harness changes that went with it.
It covers the problem, the redefinition of "correct", and every stage of the
migration, with examples.

## 1. Background: the problem

The corpus inherited from [`cq`](https://github.com/chris-anley/cq) writes
token boundaries as **consumed characters**. A rule that wants to flag the token `exec` — but not `reexecute`
— was written as:

```
\Wexec\W
```

`\W` is a character class: it matches (and consumes) **exactly one** non-word
character (anything outside `[A-Za-z0-9_]`). That encodes "not part of a longer
word" correctly in the middle of a line, but a consumed character must
physically exist, and at three positions it does not:

| Position | Example | What happened |
|---|---|---|
| Column 0 | `exec(cmd)` at line start | No character before `exec` → leading `\W` unsatisfiable → **hit silently lost** |
| End of line | `... = exec` at line end | Only works if the line's `\n` is part of the matched text (newline is a `\W` character) |
| End of file, no final newline | `... = exec<EOF>` | No character after `exec` at all → trailing `\W` unsatisfiable → **hit silently lost** |

The Python original iterated text-mode lines, which keep their trailing `\n` —
so the EOL case worked *by accident of representation*, while the column-0 and
EOF cases were silently broken in both `cq` and (for parity) early `rcq`.
An earlier parity fix had faithfully reproduced this: it attached the `\n` to each
line (restoring 6,134 hits the newline-stripped port had lost) and locked the
behaviour in with a differential test asserting **exact parity** with `cq`.

Two further latent defects surfaced during the audit:

- **Six rules were dead.** The crypt-format hash rules (`cred_hash_1/3/4/5/6/7`
  for `$1$`, `$5$`, `$6$`, `$8$`, `$9$`, `$apr1$`) contained an unescaped
  mid-pattern `$`:

  ```
  \$1\$\w{4,99}$\w{4,99}.{0,99}$
                ^ anchor, meant to be the literal '$' in $1$salt$hash
  ```

  A `$` anchor followed by required content is unsatisfiable on a single line,
  so these rules had never matched anything, in either tool. Parity testing
  could not notice: both tools were identically wrong.

- **~139 patterns began with `\W`/`\s`** and ~120 had a consuming delimiter at
  a possible end-of-line position — the column-0 and EOF holes applied to a
  large fraction of the hand-written corpus, not an edge case.

## 2. The redefinition of "correct"

The original contract was *"rcq behaves identically to cq"*, proven by a
differential harness requiring zero diff in both directions. That definition
was replaced with:

> **Correct = every match the patterns intend, on the real content of the
> file.** Where the process or the patterns are wrong, fix them; parity with
> cq is evidence, not the goal.

Concretely, the differential contract became: **rcq must find a superset of
cq's hits**. Anything cq finds that rcq misses is a hard failure; anything
extra rcq finds must appear, exactly, in a reviewed allowlist of hits that cq
*incorrectly misses* (`EXPECTED_ONLY_RCQ` in `scripts/differential.py`). Stale
allowlist entries that stop firing also fail, so the list cannot rot.

## 3. Phase A — closing the recall holes (first pass)

Phase A fixed the three defect classes with minimal disturbance to the
existing pattern style. Parts of it were later superseded by Phase B, but the
intermediate state is recorded here because it explains the final design.

### A.1 End of file: virtual trailing newline (superseded in Phase B)

`src/scan.rs` normalised the final unterminated line to `body + '\n'`, making
"every line ends in exactly one `\n`" an invariant. EOF then behaved like EOL
for every trailing-delimiter pattern, with no pattern edits. *(Removed again in
stage 4 below, once patterns no longer needed any newline at all.)*

### A.2 Column 0: leading delimiters become alternations

All 139 patterns beginning with a consuming delimiter were mechanically
rewritten (a `sed` sweep over `rules/*.toml`), plus the generated `banned_*`
template in `src/rules/mod.rs`:

```
before:  \Wexec\W                    after:  (?:^|\W)exec\W
before:  \s--password\s*=...         after:  (?:^|\s)--password\s*=...
before:  \Wstrcpy\s*\(.{0,99}$       after:  (?:^|\W)strcpy\s*\(.{0,99}$   (banned template)
```

`(?:^|\W)` is semantics-preserving for every existing hit — mid-line the
delimiter is still consumed, so matched text and columns do not move — and only
*adds* the previously-lost start-of-line matches. The group is non-capturing,
so backreference numbering (`\2` in the strcpy-family rules) is unaffected.

### A.3 Dead crypt-hash rules: escape the separator

```
before:  \$1\$\w{4,99}$\w{4,99}.{0,99}$      (dead: mid-pattern anchor)
after:   \$1\$\w{4,99}\$\w{4,99}.{0,99}$     (literal $1$salt$hash separator)
```

### A.4 Harness, fixtures, tests

- `scripts/differential.py`: superset contract + `EXPECTED_ONLY_RCQ` allowlist
  (strict both ways: unexpected extras fail, stale entries fail).
- New fixtures: `tests/fixtures/corpus/boundary_col0.c` (column-0 banned
  calls), `tests/fixtures/corpus/cred_hash_crypt.txt` (crypt-format hashes);
  the existing `eol_cases.py` unterminated final line exercises the EOF class.
- New cq-independent golden test `boundary_and_eof_matches` in
  `tests/golden.rs`, so the fixed behaviour is asserted even where the `../cq`
  checkout is absent (the differential auto-skips there).

Result: 34 common hits, 0 missing from rcq, 9 expected extras (4 column-0,
2 EOF, 3 resurrected crypt-hash).

## 4. Phase B — the `\b` sweep (stages 0–4)

Phase A left the corpus correct but still delimiter-consuming, dependent on a
haystack convention (lines carry their `\n`). Phase B moved the corpus to
**boundary assertions** — `\b` where the token edge is a word character,
explicit `(?:…|$)` alternations where it is not — and then deleted the
newline machinery from the scanner entirely. Patterns became self-contained
and portable to any regex engine.

Why `\b`: a word boundary is a **zero-width assertion** — the position between
a `\w` char and a non-`\w` char (or an edge). It consumes nothing, so it works
at column 0, at EOL, and at EOF simultaneously, with no haystack convention.
Its constraint: it is only meaningful where the adjacent pattern element is a
word character. `\brand\s*\(\b` would be wrong — after `(` (non-word), `\b`
asserts the *next* char is a word char, the opposite of delimiter intent.

Every stage was verified by the full test suite plus the live differential
against `../cq/cq.py`, holding one invariant: **0 hits missing, exactly the
same 9 expected extras** — i.e. the flagged (rule, file, line) set never moved.

### Stage 0 — harness: compare spans with normalised edges

`\W` consumes the delimiter into the matched text; `\b` does not. So converting
`\Wexec\W` → `\bexec\b` changes a reported span from ` exec(` to `exec(` (and
the column now points at the token — an improvement, visible in text output and
SARIF `startColumn`). To keep the differential meaningful across this drift,
`scripts/differential.py` normalises the text field on **both** sides before
comparing — stripping leading/trailing non-word runs — while still requiring
the (rule, file, line) tuple to match exactly:

```python
def norm_text(text):
    return re.sub(r"^\W+|\W+$", "", text)
```

The `EXPECTED_ONLY_RCQ` entries were re-canonicalised to the normalised forms
(e.g. `"gets(buf);"` → `"gets(buf"`).

### Stage 1 — leading edges → `\b` (132 patterns + banned template)

A script (`stage1_leading.py`, scratchpad) converted `'''(?:^|\W)…` →
`'''\b…` **only** when the next element is guaranteed to start with a word
character: a literal letter/digit, `\w`, a word-only class (`[0-9a-fA-F]`), or
a group whose every alternative starts with one.

```
(?:^|\W)exec\W.{0,200}$                          ->  \bexec\W.{0,200}$
(?:^|\W)(TODO|HACK|FIXME|XXX|BROKEN)\W.{0,99}$   ->  \b(TODO|HACK|...)\W.{0,99}$
(?:^|\W)[0-9a-fA-F]{32}\W.{0,99}$                ->  \b[0-9a-fA-F]{32}\W.{0,99}$
r"(?:^|\W){func}\s*\(.{0,99}$"                    ->  r"\b{func}\s*\(.{0,99}$"   (banned template)
```

3 skips kept the alternation form (punctuation edges where `\b` is wrong):

```
KEEP  (?:^|\W)\.exec.{0,99}$                                  (starts with '.')
KEEP  (?:^|\W)[0-9a-zA-Z\+\.\/]{46}=\W.{0,99}$                (class contains + . /)
KEEP  (?:^|\W)(OleDbConnection|ADODB\.|System\.Data\.Sql|\.ResultSet).{0,99}$
                                                              (\.ResultSet alternative)
```

The 4 `(?:^|\s)` variants were left untouched throughout: `\s` is stricter
than "any non-word", so `\b` would widen them.

### Stage 2 — trailing / pre-tail edges → `\b` (91 patterns)

The equivalence rule is stricter on the trailing side, so `stage2_trailing.py`
converted a `\W` only when **both** conditions held:

1. **Before it**: an element guaranteed to *end* in a word character —
   letter/digit/`_`, `\w`, a word-only class with quantifier (`[1-7]`,
   `[0-9a-fA-F]{32}`), a group whose every alternative ends wordy, or an
   optional wordy atom (`lucky*` ends at a word char whether or not the
   optional `y` matches).
2. **After it**: only a display tail (`.{0,N}`), a `$`, or pattern end.

Condition 2 is the subtle one. In `X\WY` with literal `Y` following, the `\W`
*consumes* the separator that `Y` then does not have to match:

```
select\Wfrom   on "select from":  \W eats the space, then "from" matches  OK
select\bfrom   on "select from":  \b asserts (zero-width), then "from"
                                  must match at the space               FAILS
```

So interior separators keep `\W`; only edges whose remainder is nullable
convert. Examples converted:

```
\bexec\W                                  ->  \bexec\b
\bcvv\W.{0,99}$                           ->  \bcvv\b.{0,99}$
\b(AES|DES|SHA|...)\W.{0,99}$             ->  \b(AES|DES|SHA|...)\b.{0,99}$
\b[a-f0-9]{32}:\w+\W.{0,99}$              ->  \b[a-f0-9]{32}:\w+\b.{0,99}$
(Mkdir|...)\W0[0-7][0-7][1-7]\W.{0,99}$   ->  (Mkdir|...)\W0[0-7][0-7][1-7]\b.{0,99}$
```

14 skips (converted in stage 3 instead): paren edges (`rand\s*\(\W`),
backreference edges (`\2\W` — content unknowable statically), and classes with
non-word alphabets (`[A-Za-z0-9.+=_@!^&*()-?]{8,200}\W`, salted-hash classes
containing `+/$.`).

### Stage 3 — remaining EOL-position consumers → `(?:X|$)` (32 lines)

Prerequisite for deleting the newline machinery: **no** pattern may depend on
consuming a `\n`. An element relies on the attached newline iff it (a) can
match `\n` (`\W`, `\s`, a negated class not excluding `\n`), (b) is
non-nullable, and (c) is followed only by a nullable tail. `stage3_alternations.py`
rewrote every such element `X` to `(?:X|$)` — consume-first, so mid-line spans
are unchanged; at EOL the anchor branch fires. Applied to `pattern` **and**
`exclude` fields (a suppression that silently stopped matching would
re-introduce false positives):

```
\brand\s*\((?:\W|$).{0,99}$                       (paren edge)
...\s*,[^,;}]+\W\2(?:\W|$)                        (backref edge)
Authorization:\s*\w+\s*[A-Za-z0-9.+=...]{8,200}(?:\W|$)
\bdelete(?:\s|$)                                  (ruby routing; \s matches \n)
\bsystem\((?:[^)]|$).{0,99}$                      (negated class w/o \n)
^\s*(\*+|//|/*|#|;)(?:\s+|$)                      (exclude pattern)
```

One machine rewrite required a **hand correction**. The export-secret rule:

```
machine:  ...=(?:[^$]{6,199}|$)$     WRONG: accepts an empty value
hand:     ...=[^$]{5,199}$
```

Under the old representation `[^$]` also matched the line's `\n`, so a
5-real-character value plus newline reached the required 6 — the observed
threshold was 5 real characters. The faithful terminator-free form is
`{5,199}`, not an alternation that would loosen the rule to match `export
PASS=` with no value at all.

An audit then confirmed zero residual reliance: no `\W`/`\s`/newline-capable
negated class followed by any nullable tail shape (`.{0,N}`, `.*`, `\s*`,
optional groups) remained in any pattern or exclude.

### Stage 4 — delete the scanner's newline machinery

With patterns self-contained, the representation shims came out:

- **`src/scan.rs`**: lines are sliced **without** their terminator (CRLF and
  LF alike). The CRLF normalisation scratch buffer and the Phase-A virtual EOF
  newline are gone — line slicing is now fully zero-copy in all cases. Blank
  lines consult the (empty for the stock corpus) list of rules matching the
  empty string.
- **`src/rules/compiled.rs`**: the `(?m)` wrapper is gone — `^`/`$` are
  exactly start/end of line on a single-line haystack. The capture
  newline-trimming (`cap_text`) is gone — no `\n` can appear in a haystack.
  `blank_matchers` is defined by `captures("")` instead of `captures("\n")`.

Result: identical outputs to stage 3 (differential invariant held), simpler and
slightly faster scanning, and `^`/`$` mean what any regex user expects.

## 5. Verification summary

After every stage, the full suite ran green:

| Check | Result (every stage) |
|---|---|
| Differential vs `../cq/cq.py` | 34 common, **0 only-original**, 9 only-rcq — all 9 in the allowlist |
| Golden tests (7, incl. `boundary_and_eof_matches`) | pass |
| Rule-compile (all rules compile; ids unique; Tier-2 set pinned) | pass — Tier-2 stayed at 16; every rewrite remained Tier-1 |
| Scan fuzz (garbage bytes, pathological lines) | pass |

The 9 expected extras (hits cq incorrectly misses):

```
banned_gets          boundary_col0.c:3    (column 0)
banned_strcpy        boundary_col0.c:2    (column 0)
c_gets               boundary_col0.c:3    (column 0)
cmdi_system_noempty  boundary_col0.c:4    (column 0)
cred_hash_Radmin2    eol_cases.py:6       (EOF without newline)
cred_hash_md4_md5    eol_cases.py:6       (EOF without newline)
cred_hash_1          cred_hash_crypt.txt:2  ($1$ — resurrected rule)
cred_hash_4          cred_hash_crypt.txt:3  ($6$ — resurrected rule)
cred_hash_5          cred_hash_crypt.txt:4  ($8$ — resurrected rule)
```

## 6. Real-world validation

Beyond the fixtures, the pre-overhaul binary (built from the last commit
before these changes) was diffed against the post-overhaul binary over real
codebases, same
flags, comparing the full per-rule hit sets. On every target the old hits were
a **strict subset** of the new ones — no hit was lost anywhere.

| Target | Old hits | New hits | Delta |
|---|---:|---:|---|
| `dotnet_eShop` (C#, 748 files) | 1,139 | 1,139 | none — sets byte-identical |
| Nextcloud server mirror | 1,315 | 42,323 | **+41,008**, all from the fixed classes |

**eShop: zero delta is the expected result** for well-indented application
code — tokens almost never sit at column 0 and lines end after punctuation, so
the consumed-delimiter style happened to work. Equally important: the rewrite
added no noise there.

**Nextcloud: the delta decomposes into exactly the fixed classes:**

- **42,202 hits from `cred_hash_sha1`, nearly all in one file: `packed-refs`.**
  The mirror is a bare repository, so `packed-refs` sits at the top level
  (outside the `.git` skip rule), and every line starts with a 40-hex SHA1
  flush at column 0:

  ```
  d749f515deadd6c8006b4b6991082cf43b1923ab refs/pull/24823/head
  ```

  The old `\W[0-9a-fA-F]{40}\W…` could not match a single one (nothing
  precedes the hash); `\b…` matches them all. A degenerate case — git refs,
  not credentials, and a triager excludes the file in one glance — but a
  faithful demonstration: for a high-recall tool those lines *are* what the
  pattern intends to surface, and the old version surfaced none of them.

- **`crypto_algorithm_name` now flags `SHA1=$3` at column 0** in
  `hooks/prepare-commit-msg.sample` — an ordinary shell-script line the old
  pattern skipped because no character preceded `SHA1`.

The overall picture: in indented source code the old bugs rarely bit. They
bite where content starts at column 0 (checksum lists, data files, shell/PHP
top-level statements, generated files), on tokens flush against an EOF without
a trailing newline, and — categorically — for the six resurrected crypt-hash
rules, which could never have matched a real `$1$salt$hash` shadow entry.

A side observation from the same runs: the new binary was consistently faster
(Nextcloud ≈13 s vs ≈30 s; eShop ≈2 s vs ≈4 s), plausibly the always-zero-copy
line slicing and simpler patterns — but cache warmth was not controlled, so
treat the numbers as indicative, not a benchmark.

## 7. Authoring convention (the end state)

- Patterns are matched against single lines **without** their terminator;
  `^`/`$` are exactly start/end of line.
- Express token boundaries with assertions, never consumed characters:
  - token edge is a word character → `\b`;
  - token edge is punctuation / a mixed class → `(?:^|\W)` on the left,
    `(?:\W|$)` (or the class-specific `(?:[^…]|$)`) on the right,
    consume-first so mid-line spans include the delimiter as before.
- A `$` inside a token must be escaped (`\$`); a bare mid-pattern `$` followed
  by required content can never match and will make the rule silently dead.
- Reported spans start at the token (no leading delimiter char); the
  differential harness compares spans with edge delimiters normalised.

## 8. Files touched

| Area | Files |
|---|---|
| Scanner | `src/scan.rs`, `src/rules/compiled.rs` |
| Rule generation | `src/rules/mod.rs` (banned template) |
| Corpus | `rules/*.toml` (≈250 pattern/exclude lines across the phases) |
| Harness | `scripts/differential.py` (superset contract, span normalisation, allowlist) |
| Tests | `tests/golden.rs` (`boundary_and_eof_matches`), `tests/fixtures/corpus/boundary_col0.c`, `tests/fixtures/corpus/cred_hash_crypt.txt` |
| Docs | `docs/differences-from-cq.md` (migration notes), `rules/README.md` (authoring convention), this file |

The rewrite scripts themselves (`stage1_leading.py`, `stage2_trailing.py`,
`stage3_alternations.py`) were one-shot session tools, run from a scratchpad
and not kept in the repository; their logic is described above.
