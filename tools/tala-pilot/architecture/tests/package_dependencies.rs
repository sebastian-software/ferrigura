// SPDX-License-Identifier: MIT

use std::path::Path;
use std::process::Command;

use tala_architecture::{Build, ModulePath, Resolver, Sources, tala_dependencies};

#[test]
fn package_dependencies_match_the_go_architecture() {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../crates/ferrigura-tala/src/lib.rs");
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let module_controls: &[(&[&str], bool)] = &[
        (&["source_engine", "ordinary_seed"], true),
        (
            &["layout_graph", "source_views", "route_stage", "graph"],
            true,
        ),
        (&["layout_graph", "source_views", "scoring"], true),
        (&["flat"], false),
        (&["layout_graph", "pilot"], false),
    ];
    for target in ["aarch64-apple-darwin", "x86_64-apple-darwin"] {
        let cfg = Command::new(&rustc)
            .args(["--print", "cfg", "--target", target])
            .output()
            .unwrap();
        assert!(
            cfg.status.success(),
            "{target}: {}",
            String::from_utf8_lossy(&cfg.stderr)
        );
        let build = Build::from_rustc_cfg(std::str::from_utf8(&cfg.stdout).unwrap()).unwrap();
        let sources = Sources::read(&root, &build).unwrap();
        let resolver = Resolver::new(&sources);
        for &(module, expected) in module_controls {
            let path = ModulePath::from_segments(module);
            assert_eq!(
                resolver.modules().any(|candidate| candidate == &path),
                expected,
                "{target}: {}",
                module.join("::")
            );
        }
        let findings = tala_dependencies(&resolver).unwrap();
        assert!(findings.is_empty(), "{target}: {findings:#?}");
    }
}
