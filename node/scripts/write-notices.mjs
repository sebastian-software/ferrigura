import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readdir, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const root = path.resolve(import.meta.dirname, '../..');
export const packageTala = process.env.FERRIGURA_PACKAGE_TALA === '1';
const noticeFile = new URL('../ferrigura/NOTICE.md', import.meta.url);
export const dependencyHeading = '## Third-party Cargo dependencies';

export function releaseNoticeRevision() {
  if (!packageTala) return undefined;
  const git = (args) => execFileSync('git', args, { cwd: root, encoding: 'utf8' }).trim();
  assert.equal(
    git([
      'status',
      '--porcelain',
      '--untracked-files=normal',
      '--',
      'crates/ferrigura-elk',
      'crates/ferrigura-tala',
    ]),
    '',
    'Commit the ELK and TALA sources before building the release packages'
  );
  return git(['rev-parse', 'HEAD']);
}

export function layoutSourceUrl(engine, revision) {
  if (revision !== undefined) assert.match(revision, /^[0-9a-f]{40}$/);
  return `https://github.com/sebastian-software/ferrigura/tree/${revision ?? 'main'}/crates/ferrigura-${engine}`;
}

export async function readDependencyNotices() {
  const notice = await readFile(noticeFile, 'utf8');
  const start = notice.indexOf(`\n${dependencyHeading}\n`);
  assert(
    start !== -1,
    'Run node node/scripts/write-dependency-notices.mjs to generate the dependency notices'
  );
  return notice.slice(start + 1);
}

export async function writeNotices({ check = false, revision, dependencies } = {}) {
  const files = [];
  for (const crate of await readdir(path.join(root, 'crates'), { withFileTypes: true })) {
    if (!crate.isDirectory() || (crate.name === 'ferrigura-tala' && !revision)) continue;
    for (const name of await readdir(path.join(root, 'crates', crate.name))) {
      if (name === 'NOTICE.md' || name.startsWith('LICENSE')) {
        files.push(`crates/${crate.name}/${name}`);
      }
    }
  }
  const sections = [
    '# Ferrigura native distribution notices\n\nThe Node.js facade is MIT-licensed. Its native platform packages contain the Ferrigura engine and its layouts. The separate default font package includes its own licenses and attribution.\n',
    `\nThe native addon includes the EPL-2.0-covered ELK port.\n[Corresponding ELK Rust source](${layoutSourceUrl('elk', revision)})\n`,
  ];
  if (revision) {
    sections.push(
      `\nThe native addon includes the MPL-2.0-covered TALA port.\n[Corresponding Rust source](${layoutSourceUrl('tala', revision)})\n`
    );
  }
  for (const name of files.sort()) {
    const text = await readFile(path.join(root, name), 'utf8');
    sections.push(`\n## ${name}\n\n${text.replaceAll('\r\n', '\n')}\n`);
  }
  sections.push(dependencies ?? (await readDependencyNotices()));
  const source = sections.join('\n');
  if (check) {
    assert(
      (await readFile(noticeFile, 'utf8')) === source,
      dependencies === undefined
        ? 'Run node node/scripts/write-notices.mjs to refresh the native distribution notices'
        : 'Run node node/scripts/write-dependency-notices.mjs to refresh the dependency notices'
    );
  } else {
    await writeFile(noticeFile, source);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  await writeNotices({
    check: process.argv.includes('--check'),
    revision: releaseNoticeRevision(),
  });
}
