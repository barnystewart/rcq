//! Corpus integrity: every shipped rule compiles in its detected tier, ids are
//! unique, and the Tier-2 set is exactly the rules that genuinely need the
//! backtracking engine. This test also pins (and documents) which rules fall
//! back to fancy-regex, so an accidental new fallback is caught.
use rcq::rules::{self, compiled::Engine};

#[test]
fn corpus_loads_and_compiles() {
    let corpus = rules::load(None).expect("embedded corpus must load");
    let n = corpus.rules.len();
    assert!(n > 600, "expected the full corpus (~695 rules), got {n}");

    let eng = Engine::build(corpus.rules).expect("every rule must compile in some tier");
    let (t1, t2) = eng.tier_counts();
    assert_eq!(t1 + t2, eng.rules.len());
    assert!(t1 > 0 && t2 > 0);
}

#[test]
fn ids_are_unique() {
    let corpus = rules::load(None).unwrap();
    let mut ids: Vec<&str> = corpus.rules.iter().map(|r| r.id.as_str()).collect();
    ids.sort_unstable();
    let total = ids.len();
    ids.dedup();
    assert_eq!(ids.len(), total, "duplicate rule ids present");
}

#[test]
fn tier2_set_is_pinned() {
    let corpus = rules::load(None).unwrap();
    let eng = Engine::build(corpus.rules).expect("compile");
    let mut tier2: Vec<String> = eng.tier2.iter().map(|&i| eng.rules[i].id.clone()).collect();
    tier2.sort();

    // The 5 documented backref rules MUST be Tier 2.
    for must in [
        "c_cpy_sizeof_src1",
        "c_cpy_sizeof_src2",
        "c_cpy_sizeof_src3",
        "c_cpy_sizeof_src4",
        "c_cpy_sizeof_src5",
    ] {
        assert!(
            tier2.iter().any(|id| id == must),
            "backref rule {must} must be Tier 2; tier2={tier2:?}"
        );
    }

    // The full Tier-2 set, pinned. Beyond the 5 backref rules, 11 more route to
    // fancy-regex because Rust's `regex` crate is stricter than Python's `regex`
    // module about two constructs that the corpus uses verbatim:
    //   * `\_`  — Rust rejects it as an unknown escape; Python (and fancy-regex)
    //     treat it as a literal `_`  (cred_key/password/secret/access_token_1, rootpwd).
    //   * a stray `{` not forming a valid quantifier, e.g. `{.{0,99}` / `{\d+}`
    //     — Rust errors; Python/fancy-regex treat `{` as a literal
    //     (the 6 *interpolation* rules).
    // fancy-regex matches identically to the original in both cases, so behaviour
    // (and recall) is preserved. Patterns are kept verbatim (round-trip-verified);
    // the probe routes them automatically. This list is the documented delta from
    // SPEC B.1.1's "exactly 5" (which audited only backrefs).
    let expected = [
        "c_cpy_sizeof_src1",
        "c_cpy_sizeof_src2",
        "c_cpy_sizeof_src3",
        "c_cpy_sizeof_src4",
        "c_cpy_sizeof_src5",
        "cred_access_token_1",
        "cred_key",
        "cred_password",
        "cred_secret",
        "dotnet_dotnet_interpolation",
        "dotnet_sqli_interpolation",
        "rootpwd",
        "ruby_sqli_where_interp",
        "sqli_dotnet_interpolation2",
        "str_dot_net",
        "str_interp_brace",
    ];
    assert_eq!(
        tier2,
        expected,
        "Tier-2 set changed. If deliberate, update this list and the migration note."
    );
}
