// Run node tools/font-catalog/docs.mjs after editing catalog.json. CI uses --check.
import { readFile, writeFile } from 'node:fs/promises';
import { PUBLIC_BASE, readCatalog } from './catalog.mjs';

const guide = new URL('../../docs/fonts.md', import.meta.url);
const original = await readFile(guide, 'utf8');
const start = '<!-- BEGIN font catalog -->';
const end = '<!-- END font catalog -->';
const before = original.split(start);
const after = original.split(end);
if (before.length !== 2 || after.length !== 2 || !before[1].includes(end)) {
  throw new Error('Expected one font catalog block in docs/fonts.md');
}

const { families, manifestPath } = await readCatalog();
const rows = [['Family', 'Version', 'Upright', 'Italic', 'License']];
for (const { family, source, version, faces, license } of families) {
  const weights = (style) =>
    faces
      .filter((face) => face.style === style)
      .map((face) => face.weight)
      .join(', ') || '—';
  rows.push([
    `[${family}](${source})`,
    [...new Set(faces.map((face) => face.version ?? version))].join(' / '),
    weights('normal'),
    weights('italic'),
    `[${license.spdx}](https://spdx.org/licenses/${license.spdx}.html)`,
  ]);
}

// Keep the Markdown columns aligned like the repository formatter.
const widths = rows[0].map((_, i) => Math.max(...rows.map((row) => row[i].length)));
rows.splice(
  1,
  0,
  widths.map((width) => '-'.repeat(width))
);
const table = rows
  .map((row) => `| ${row.map((cell, i) => cell.padEnd(widths[i])).join(' | ')} |`)
  .join('\n');
const updated = `${before[0]}${start}\n\n[Catalog manifest](${PUBLIC_BASE}/${manifestPath})\n\n${table}\n\n${end}${after[1]}`;
if (process.argv.includes('--check')) {
  if (updated !== original)
    throw new Error('Refresh docs/fonts.md with node tools/font-catalog/docs.mjs');
} else {
  await writeFile(guide, updated);
}
