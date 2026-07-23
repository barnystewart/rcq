//! rcq — Rust CQ: a high-recall, regex-driven SAST aid for human reviewers.
//! Library crate exposing the engine so it can be integration-tested; the `rcq`
//! binary (`main.rs`) is a thin orchestration layer over these modules.
pub mod config;
pub mod dataflow;
pub mod hit;
pub mod output;
pub mod report;
pub mod rules;
pub mod scan;
pub mod tools;
pub mod walk;
