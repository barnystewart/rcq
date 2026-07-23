# Rule corpus

The corpus lives in `rules/*.toml` (+ [`config/defaults.toml`](../config/defaults.toml)),
embedded into the binary at build time and overridable via `--rules`. See the
schema in [`../../cq/SPEC.md`](../../cq/SPEC.md) Part B.3. 552 line rules + 146
banned-function generators + 7 filename checks + 7 tool descriptors.

## Authoring convention

Patterns are matched against single lines **without** their terminator, so
`^`/`$` are start/end of line. Express token boundaries with assertions — `\b`
(or `(?:^|\W)` / `(?:\W|$)` when the token edge is not a word character) —
never by consuming a delimiter character: a consumed delimiter does not exist
at column 0 or end of line and the match is lost. The rationale and worked
examples are in [`../docs/delimiter-correctness.md`](../docs/delimiter-correctness.md).

Each rule is classified as a **lead** or an **issue** (see
[`../docs/differences-from-cq.md`](../docs/differences-from-cq.md) for the
terminology contract); unique rule ids are enforced at load.
