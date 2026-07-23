# Tests

```sh
cargo test                       # rule-compile, golden, fuzz, differential
python3 scripts/differential.py  # superset-of-cq check vs ../cq/cq.py (needs python `regex`)
```

The differential harness compares against a sibling checkout of the original:
clone [`cq`](https://github.com/chris-anley/cq) to `../cq`. The `cargo test`
wrapper auto-skips (passing) when the checkout — or `python3` with the `regex`
module — is absent.

- **rule-compile** — every rule compiles in its detected tier; ids unique; the
  Tier-2 set is pinned.
- **golden** — planted hits fire; binaries skipped; JSON/SARIF valid (incl.
  `kind`); banned functions classified as issues; `-c` filter limits rules.
- **fuzz** — random/binary/pathological input never panics.
- **differential** — rcq reproduces every original line-rule hit over the
  fixtures (0 missing, 0 extra) within the documented deltas (see
  [`differences-from-cq.md`](differences-from-cq.md)).
