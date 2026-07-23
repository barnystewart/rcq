//! Output writers. Text is the default, behaviour-compatible format (one file
//! per rule, `path:line:match`); JSON and SARIF are structured additions.
pub mod json;
pub mod sarif;
pub mod text;

use anyhow::{Context, Result};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

/// Write all `lines` to `path` with a single buffered writer (flush once).
pub fn write_lines(path: &Path, lines: impl IntoIterator<Item = String>) -> Result<()> {
    let f = File::create(path).with_context(|| format!("creating {path:?}"))?;
    let mut w = BufWriter::new(f);
    for line in lines {
        w.write_all(line.as_bytes())?;
        w.write_all(b"\n")?;
    }
    w.flush()?;
    Ok(())
}
