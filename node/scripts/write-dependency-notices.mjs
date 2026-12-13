import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { dependencyHeading, writeNotices } from './write-notices.mjs';

const root = path.resolve(import.meta.dirname, '../..');
const manifest = JSON.parse(await readFile(new URL('../ferrigura/package.json', import.meta.url)));
const args = [
  'about',
  'generate',
  '--locked',
  '--fail',
  '--format',
  'json',
  '--manifest-path',
  'crates/ferrigura-node/Cargo.toml',
  '--config',
  'node/about.toml',
  '--features',
  'tala',
  ...manifest.napi.targets.flatMap((target) => ['--target', target]),
];
const { licenses } = JSON.parse(
  execFileSync('cargo', args, {
    cwd: root,
    encoding: 'utf8',
    maxBuffer: 16 * 1024 * 1024,
  })
);

// The generator also finds workspace crates. Their original notices are added by write-notices.
const sections = new Map();
for (const { id, text, source_path, used_by } of licenses) {
  const crates = new Set(
    used_by.filter(({ crate }) => crate.source).map(({ crate }) => `${crate.name} ${crate.version}`)
  );
  if (crates.size === 0) continue;
  const listed = [...crates].sort().join(', ');
  assert(source_path, `Add a cargo-about clarification with the original ${id} text for ${listed}`);
  const heading = `### ${id} — ${listed}`;
  if (!sections.has(heading)) sections.set(heading, new Set());
  sections.get(heading).add(text.replaceAll('\r\n', '\n').trimEnd());
}
assert(sections.size > 0, 'The addon dependency graph must produce a notice');

const source =
  [
    dependencyHeading,
    'These notices cover the locked native addon dependencies across all supported npm targets.',
    ...[...sections.keys()]
      .sort()
      .flatMap((heading) => [heading, ...[...sections.get(heading)].sort()]),
  ].join('\n\n') + '\n';
await writeNotices({ check: process.argv.includes('--check'), dependencies: source });
