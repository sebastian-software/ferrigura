//! Process-isolated tests for `defaults::ensure_with`, `defaults::ensure_local`, and lazy loading.
//!
//! Each child scenario runs in a fresh subprocess of this test binary with its own process-wide
//! `FONTS` cell and explicit environment variables, avoiding both `unsafe` env mutation and
//! cross-test interference.

use std::path::Path;
use std::process::Command;

use ferrigura_text::{FontFamily, FontStyle, FontWeight, TextError, defaults, face, measure};

const CHILD_ENV: &str = "FERRIGURA_DEFAULTS_INIT_CHILD";

fn fixture_dir() -> &'static Path {
    Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/defaults/fonts"
    ))
}

fn run_child(test_name: &str, envs: &[(&str, Option<&str>)]) {
    let exe = std::env::current_exe().expect("current test binary path");
    let mut cmd = Command::new(exe);
    cmd.arg("--exact").arg(test_name).arg("--nocapture");
    cmd.env(CHILD_ENV, "1");
    for &(key, value) in envs {
        match value {
            Some(v) => {
                cmd.env(key, v);
            }
            None => {
                cmd.env_remove(key);
            }
        }
    }
    let output = cmd.output().expect("spawn child test process");
    assert!(
        output.status.success(),
        "child {test_name} failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn defaults_initialization_paths_run_in_isolated_processes() {
    if std::env::var_os(CHILD_ENV).is_some() {
        return;
    }

    let empty_cache = std::env::temp_dir().join(format!(
        "ferrigura-defaults-init-empty-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&empty_cache);
    std::fs::create_dir_all(&empty_cache).unwrap();
    let empty_cache_str = empty_cache.to_str().unwrap();

    run_child(
        "child_empty_font_dir_rejected",
        &[("FERRIGURA_FONT_DIR", Some(""))],
    );
    run_child(
        "child_missing_cache_fails_via_bytes_and_ensure_local",
        &[
            ("FERRIGURA_FONT_DIR", None),
            ("FERRIGURA_FONT_CACHE", Some(empty_cache_str)),
        ],
    );
    run_child(
        "child_font_dir_loads_and_second_call_short_circuits",
        &[("FERRIGURA_FONT_DIR", Some(fixture_dir().to_str().unwrap()))],
    );

    let _ = std::fs::remove_dir_all(&empty_cache);
}

#[test]
fn child_empty_font_dir_rejected() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    let err = defaults::ensure_local().unwrap_err();
    assert!(
        matches!(err, TextError::Registration(ref msg) if msg.contains("FERRIGURA_FONT_DIR is empty")),
        "{err:?}"
    );
}

#[test]
fn child_missing_cache_fails_via_bytes_and_ensure_local() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    let sans = face(FontFamily::Sans, FontWeight::Normal, FontStyle::Normal);
    let intermediate = face(FontFamily::Sans, FontWeight::Number(575), FontStyle::Normal);
    let err = measure(sans, "hi", 16.0).unwrap_err();
    assert!(
        matches!(err, TextError::Registration(ref msg) if msg.contains("default fonts unavailable")),
        "{err:?}"
    );
    assert!(matches!(
        measure(intermediate, "hi", 16.),
        Err(TextError::Registration(_))
    ));
    let runs = [ferrigura_text::Run {
        text: "office",
        face: intermediate,
    }];
    let cache = std::sync::Arc::new(ferrigura_text::embed::SubsetCache::default());
    let embed =
        || ferrigura_text::embed::with_subset_cache(&cache, || ferrigura_text::embed_runs(&runs));
    assert_eq!(embed().unwrap_err(), err);
    defaults::load_directory(fixture_dir()).unwrap();
    assert!(embed().unwrap()[0].css.contains("data:font/woff2"));
    assert!(measure(intermediate, "hi", 16.).unwrap() > 0.);
}

#[test]
fn child_font_dir_loads_and_second_call_short_circuits() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    defaults::ensure_local().unwrap();
    // Second call returns immediately via FONTS.get().is_some().
    defaults::ensure_with(|| panic!("already initialized")).unwrap();
    let sans = face(FontFamily::Sans, FontWeight::Normal, FontStyle::Normal);
    assert!(measure(sans, "Hello", 16.0).unwrap() > 0.0);
}
