use std::{fs, path::Path, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let provenance = Path::new(".cargo_vcs_info.json");
    let revision = if provenance.is_file() {
        println!("cargo:rerun-if-changed={}", provenance.display());
        archive_revision(provenance)
    } else {
        checkout_revision()
    };
    if let Some(revision) =
        revision.filter(|sha| sha.len() == 40 && sha.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        println!("cargo:rustc-env=FERRIGURA_TALA_SOURCE_REVISION={revision}");
    }
}

fn archive_revision(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let metadata: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let git = metadata.get("git")?;
    if git.get("dirty").and_then(serde_json::Value::as_bool) == Some(true) {
        return None;
    }
    git.get("sha1")?.as_str().map(str::to_owned)
}

fn checkout_revision() -> Option<String> {
    for path in [
        "src",
        "Cargo.toml",
        "LICENSE",
        "LICENSE-GO",
        "LICENSE-CSSCOLORPARSER",
        "NOTICE.md",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    for reference in [
        Some("HEAD".to_owned()),
        git(&["symbolic-ref", "-q", "HEAD"]),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(path) = git(&["rev-parse", "--git-path", &reference])
            && Path::new(&path).is_file()
        {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    git(&[
        "status",
        "--porcelain",
        "--untracked-files=normal",
        "--",
        ".",
    ])
    .filter(String::is_empty)?;
    git(&["rev-parse", "--verify", "HEAD"])
}

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    output.status.success().then_some(())?;
    Some(String::from_utf8(output.stdout).ok()?.trim().to_owned())
}
