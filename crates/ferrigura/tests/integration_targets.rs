//! The facade lives outside the package root, so Cargo cannot discover its tests.

use std::path::Path;
use std::process::Command;

#[test]
fn each_top_level_test_file_is_a_cargo_target() {
    let output = Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--format-version=1",
            "--no-deps",
            "--locked",
            "--offline",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let facade = metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|package| package["name"] == env!("CARGO_PKG_NAME"))
        .unwrap();
    let targets = facade["targets"].as_array().unwrap();
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/ferrigura/tests");
    for entry in tests.read_dir().unwrap() {
        let file = entry.unwrap().path();
        if file.extension().is_some_and(|ext| ext == "rs") {
            assert!(
                targets.iter().any(|target| target["kind"][0] == "test"
                    && Path::new(target["src_path"].as_str().unwrap()) == file),
                "add a [[test]] entry in Cargo.toml for {}",
                file.display()
            );
        }
    }
}
