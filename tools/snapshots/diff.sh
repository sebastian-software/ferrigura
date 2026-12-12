#!/usr/bin/env bash
# Shows which renders of the corpus moved between a base revision and the working tree
# (docs/decisions/0005-quality-gates.md). The files are those whose line in the snapshot manifest,
# crates/ferrigura/tests/snapshots/svg.tsv, differs between the base and the working tree, so run it
# after `UPDATE_SNAPSHOTS=1 cargo test --release --test snapshots`:
#
#   tools/snapshots/diff.sh [base]      the base defaults to main
#
# Each changed file is rendered under the test's three configurations and four color schemes, with
# the base's renderer and with the working tree's, into target/snapshots/{base,head}/<file>/
# <configuration>-<scheme>.svg, and the renders that differ are listed. Every file also has its
# `compat` renders, named compat-<configuration>-<scheme>.svg. Compare them side by side, or check
# the new `compat` output against the reference with
# `pnpm -C tools/port port:geometry <type> --filter <file>`.
set -euo pipefail

base="${1:-main}"
root="$(git rev-parse --show-toplevel)"
cd "$root"
manifest=crates/ferrigura/tests/snapshots/svg.tsv
now=1791000000000

changed="$(diff <(git show "$base:$manifest" 2>/dev/null || true) "$manifest" |
  sed -n 's/^> \([^	]*\)	.*/\1/p' || true)"
if [ -z "$changed" ]; then
  echo "no corpus file changed against $base"
  exit 0
fi

work="$(mktemp -d "${TMPDIR:-/tmp}/ferrigura-snapshots.XXXXXX")"
cleanup() {
  git worktree remove --force "$work/base" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT
git worktree add --quiet --detach "$work/base" "$base"
if ! git show "$base:$manifest" >"$work/base.tsv" 2>/dev/null; then
  : >"$work/base.tsv"
fi

echo "building the renderer of $base and of the working tree" >&2
CARGO_TARGET_DIR="$root/target/snapshots/build-base" \
  cargo build --quiet --release --example render --manifest-path "$work/base/Cargo.toml"
cargo build --quiet --release --example render
base_bin="$root/target/snapshots/build-base/release/examples/render"
head_bin="$root/target/release/examples/render"

# Match the finite host text allowance in the snapshot test, including for the override config.
node --input-type=module - "$work" <<'JS'
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const work = process.argv[2];
const override = JSON.parse(readFileSync('crates/ferrigura/tests/snapshots/override.json', 'utf8'));
for (const [name, config] of Object.entries({ none: {}, override, dark: { theme: 'redux-dark-color' } })) {
  writeFileSync(join(work, `${name}.json`), JSON.stringify({ ...config, maxTextSize: 300_000 }));
}
JS

# Older snapshot revisions pass the fixture text through as written.
base_args=(--now "$now")
if grep -q -e '--decode-fixture' "$work/base/crates/ferrigura/examples/render.rs"; then
  base_args+=(--decode-fixture true)
fi

out="$root/target/snapshots"
rm -rf "$out/base" "$out/head"
count=0
while IFS= read -r file; do
  [ -n "$file" ] || continue
  count=$((count + 1))
  moved=""
  for mode in default compat; do
    prefix=""
    compat=false
    if [ "$mode" = compat ]; then
      prefix="compat-"
      compat=true
    fi
    for config in none override dark; do
      for scheme in none light dark auto; do
        args=(--config "$work/$config.json" --compat "$compat")
        if [ "$scheme" != none ]; then
          args+=(--scheme "$scheme")
        fi
        for side in base head; do
          mkdir -p "$out/$side/$file"
          target="$out/$side/$file/$prefix$config-$scheme.svg"
          if [ "$side" = base ] && [ -f "$work/base/$file" ]; then
            "$base_bin" "${base_args[@]}" "${args[@]}" <"$work/base/$file" >"$target" 2>&1 || true
          elif [ "$side" = head ] && [ -f "$file" ]; then
            "$head_bin" --now "$now" --decode-fixture true "${args[@]}" <"$file" >"$target" 2>&1 || true
          else
            echo "(no such file at $side)" >"$target"
          fi
        done
        if ! cmp -s "$out/base/$file/$prefix$config-$scheme.svg" "$out/head/$file/$prefix$config-$scheme.svg"; then
          moved="$moved $prefix$config-$scheme"
        fi
      done
    done
  done
  echo "$file:${moved:- no render differs (only the hash input changed)}"
done <<<"$changed"
echo "$count files; the renders are in $out/base and $out/head" >&2
