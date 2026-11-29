// SPDX-License-Identifier: MIT

use std::error::Error;
use std::path::Path;
use std::process::{Command, ExitCode};

use tala_architecture::{Build, Resolver, Sources, tala_dependencies};

fn main() -> Result<ExitCode, Box<dyn Error>> {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../crates/ferrigura-tala/src/lib.rs");
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let mut is_clean = true;
    for target in ["aarch64-apple-darwin", "x86_64-apple-darwin"] {
        let cfg = Command::new(&rustc)
            .args(["--print", "cfg", "--target", target])
            .output()?;
        if !cfg.status.success() {
            return Err(format!("{target}: {}", String::from_utf8_lossy(&cfg.stderr)).into());
        }
        let build = Build::from_rustc_cfg(std::str::from_utf8(&cfg.stdout)?)?;
        let sources = Sources::read(&root, &build)?;
        let findings = tala_dependencies(&Resolver::new(&sources))?;
        eprintln!("{target}: {} dependency violations", findings.len());
        is_clean &= findings.is_empty();
        for finding in findings {
            println!(
                "{target}\t{}:{}\t{}\t{}::{}",
                finding.file.display(),
                finding.line,
                finding.scope.segments().join("::"),
                finding.target.module.segments().join("::"),
                finding.target.name
            );
        }
    }
    Ok(if is_clean {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
