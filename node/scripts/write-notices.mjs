import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readdir, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const root = path.resolve(import.meta.dirname, '../..');
const talaCrate = 'crates/ferrigura-tala';
export const packageTala = process.env.FERRIGURA_PACKAGE_TALA === '1';

function checkedSourceRevision() {
  const git = (args) => execFileSync('git', args, { cwd: root, encoding: 'utf8' }).trim();
  const revision = git(['rev-parse', 'HEAD']);
  assert.equal(
    git(['status', '--porcelain', '--untracked-files=normal', '--', talaCrate]),
    '',
    'Commit the TALA source before building packages that link to the covered revision'
  );
  return revision;
}

export function talaSourceUrl(revision = checkedSourceRevision()) {
  assert.match(revision, /^[0-9a-f]{40}$/);
  return `https://github.com/sebastian-software/ferrigura/tree/${revision}/${talaCrate}`;
}

export async function writeNotices({ check = false, talaSource } = {}) {
  const files = [];
  for (const crate of await readdir(path.join(root, 'crates'), { withFileTypes: true })) {
    if (!crate.isDirectory() || (crate.name === 'ferrigura-tala' && !talaSource)) continue;
    for (const name of await readdir(path.join(root, 'crates', crate.name))) {
      if (name === 'NOTICE.md' || name.startsWith('LICENSE')) {
        files.push(`crates/${crate.name}/${name}`);
      }
    }
  }
  for (const name of await readdir(path.join(root, 'crates/ferrigura-text/fonts'))) {
    if (name.startsWith('LICENSE') || name.startsWith('OFL')) {
      files.push(`crates/ferrigura-text/fonts/${name}`);
    }
  }
  const sections = [
    '# Ferrigura native distribution notices\n\nThis distribution contains the Ferrigura engine, its layouts, and bundled fonts.\nThe following original notices and license texts accompany every native platform package.\n',
  ];
  if (talaSource) {
    sections.push(
      `\nThe native addon includes the MPL-2.0-covered TALA port.\n[Corresponding Rust source](${talaSource})\n`
    );
  }
  for (const name of files.sort()) {
    sections.push(`\n## ${name}\n\n${await readFile(path.join(root, name), 'utf8')}\n`);
  }
  const source = `${sections.join('\n')}\n`;
  const destination = path.join(root, 'node/ferrigura/NOTICE.md');
  if (check) {
    assert.equal(
      await readFile(destination, 'utf8'),
      source,
      'Regenerate the native distribution notices'
    );
  } else {
    await writeFile(destination, source);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  await writeNotices({
    check: process.argv.includes('--check'),
    talaSource: packageTala ? talaSourceUrl() : undefined,
  });
}
