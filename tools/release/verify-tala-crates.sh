#!/usr/bin/env bash
# Check the published cargo release from a checkout of its exact tag.
set -euo pipefail

tag="${1:?Pass the release tag}"
version="${tag#v}"
root="$(git rev-parse --show-toplevel)"
revision="$(git -C "$root" rev-parse HEAD)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

for crate in ferrigura-tala ferrigura-cli; do
  archive="$work/$crate.crate"
  curl --fail --silent --show-error --location --retry 5 --retry-all-errors --max-time 60 \
    "https://static.crates.io/crates/$crate/$crate-$version.crate" -o "$archive"
  tar -xOf "$archive" "$crate-$version/.cargo_vcs_info.json" |
    python3 -c 'import json, sys; assert json.load(sys.stdin)["git"]["sha1"] == sys.argv[1]' "$revision"
done
for license in LICENSE LICENSE-GO LICENSE-CSSCOLORPARSER NOTICE.md; do
  tar -xOf "$work/ferrigura-tala.crate" "ferrigura-tala-$version/$license" > "$work/$license"
  cmp "$root/crates/ferrigura-tala/$license" "$work/$license"
done

cargo install --locked --version "=$version" --root "$work/cli" ferrigura-cli
cli="$work/cli/bin/ferrigura"
test "$("$cli" --version)" = "ferrigura $version"
"$cli" --licenses > "$work/cli-notices.txt"
grep -Fx 'ELK Layered (EPL-2.0)' "$work/cli-notices.txt"
grep -Fx 'TALA (MPL-2.0)' "$work/cli-notices.txt"
grep -Fx 'CSS color parser (MIT)' "$work/cli-notices.txt"
grep -Fx "Corresponding Rust source: https://github.com/sebastian-software/ferrigura/tree/$revision/crates/ferrigura-tala" "$work/cli-notices.txt"
"$cli" --id comparison --layout-engine tala "$root/tools/tala-pilot/fixtures/library-architecture.mmd" > "$work/tala.svg"
"$cli" --id comparison --layout-engine elk "$root/tools/tala-pilot/fixtures/library-architecture.mmd" > "$work/elk.svg"
grep -q '^<svg ' "$work/tala.svg"
grep -q '^<svg ' "$work/elk.svg"
printf '%s\n' '{"htmlLabels":false}' > "$work/layout-config.json"
"$cli" --config "$work/layout-config.json" --layout-engine tala \
  "$root/homepage/public/layout-comparison/native-loop.mmd" > "$work/tala-loop.svg"
grep -q '^<svg ' "$work/tala-loop.svg"
grep -Fq '>retry</tspan>' "$work/tala-loop.svg"
grep -Fq 'job</tspan>' "$work/tala-loop.svg"
if cmp -s "$work/tala.svg" "$work/elk.svg"; then
  echo "The installed CLI returned the same rendering for both layout engines" >&2
  exit 1
fi

node "$root/homepage/scripts/verify-layout-release.mjs" \
  --cli "$cli" --version "$version" --revision "$revision"

mkdir -p "$work/library/src"
cat > "$work/library/Cargo.toml" <<TOML
[package]
name = "verify-ferrigura-release"
version = "0.0.0"
edition = "2024"

[features]
tala = ["ferrigura/tala"]

[dependencies]
ferrigura = "=$version"
TOML
cat > "$work/library/src/main.rs" <<'RS'
use ferrigura::{LayoutEngine, RenderOptions, Renderer, Value};

fn main() {
    let renderer = Renderer::new(&Value::empty_object());
    let diagram = "flowchart LR; Retry --> Retry";
    let options = RenderOptions::default();
    let elk = renderer
        .render_with_engine(diagram, &options, LayoutEngine::Elk)
        .expect("published Rust library can select ELK");
    assert!(elk.starts_with("<svg "));
    let tala = renderer.render_with_engine(diagram, &options, LayoutEngine::Tala);
    if cfg!(feature = "tala") {
        assert!(tala.expect("published Rust library can select TALA").starts_with("<svg "));
    } else {
        assert!(tala.unwrap_err().to_string().contains("tala"));
    }
}
RS
manifest="$work/library/Cargo.toml"
cargo run --quiet --manifest-path "$manifest"
cargo run --quiet --locked --manifest-path "$manifest" --features tala
