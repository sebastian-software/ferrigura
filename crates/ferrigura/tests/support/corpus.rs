use std::path::{Path, PathBuf};

use ferrigura::Error;
use ferrigura_syntax::sanitize::decode_references;
use ferrigura_text::TextError;

/// Appends every `.mmd` file below `folder` to `files`.
pub fn collect(folder: &Path, files: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(folder)
        .unwrap_or_else(|error| panic!("{} cannot be read: {error}", folder.display()));
    for entry in entries {
        let path = entry.expect("a folder entry").path();
        if path.is_dir() {
            collect(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "mmd") {
            files.push(path);
        }
    }
}

/// Reads the diagram as Mermaid's e2e viewer does: decode its HTML references once in text context.
/// Raw angle brackets are diagram syntax and pass through untouched.
pub fn read(path: &Path) -> String {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("{} cannot be read: {error}", path.display()));
    if text.contains('&') {
        decode_references(&text)
    } else {
        text
    }
}

/// Validates the expected result for each corpus input.
pub fn check_output(path: &str, result: &Result<String, Error>) {
    match (path, result) {
        // The large performance fixture exercises the host's default edge limit.
        (
            "e2e/platform/dev-diagrams/performance/flowcharts/huge2.mmd",
            Err(Error::Parse(error)),
        ) if error.message.starts_with("Edge limit exceeded.") => {}
        ("e2e/platform/dev-diagrams/performance/flowcharts/huge2.mmd", other) => {
            panic!(
                "{path}: expected the edge limit error, got {}",
                describe(other)
            );
        }
        // This fixture contains a newline in a label that cannot be measured (#430).
        (
            "e2e/platform/dev-diagrams/performance/flowcharts/medium2.mmd",
            Err(Error::Text(TextError::NewlineInLine)),
        ) => {}
        ("e2e/platform/dev-diagrams/performance/flowcharts/medium2.mmd", other) => {
            panic!(
                "{path}: expected a newline measurement error, got {}",
                describe(other)
            );
        }
        (_, Ok(_)) => {}
        (_, Err(error)) => panic!("{path}: unexpected render error: {error}"),
    }
}

fn describe(result: &Result<String, Error>) -> String {
    match result {
        Ok(_) => "a successful render".into(),
        Err(error) => error.to_string(),
    }
}
