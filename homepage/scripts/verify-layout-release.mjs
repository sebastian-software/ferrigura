/* eslint-disable security/detect-non-literal-fs-filename -- Asset names come from the checked-in comparison. */
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

const { values } = parseArgs({
  options: {
    cli: { type: 'string' },
    version: { type: 'string' },
    revision: { type: 'string' },
  },
});
assert(
  values.cli && values.version && /^[0-9a-f]{40}$/.test(values.revision ?? ''),
  'Pass --cli <installed ferrigura>, --version <release version>, and --revision <release commit>.'
);

const binary = resolve(values.cli);
const run = (args, input) =>
  execFileSync(binary, args, {
    env: {
      ...process.env,
      FERRIGURA_FONT_DIR: fileURLToPath(
        new URL('../../crates/ferrigura-text/tests/fixtures/defaults/fonts/', import.meta.url)
      ),
    },
    encoding: 'utf8',
    input,
    maxBuffer: 16 * 1024 * 1024,
  });
assert.equal(run(['--version']).trimEnd(), `ferrigura ${values.version}`);
const licenses = run(['--licenses']).split(/\r?\n/);
assert(licenses.includes('ELK Layered (EPL-2.0)'));
assert(licenses.includes('TALA (MPL-2.0)'));
assert(licenses.includes('CSS color parser (MIT)'));
assert(
  licenses.includes(
    `Corresponding Rust source: https://github.com/sebastian-software/ferrigura/tree/${
      values.revision
    }/crates/ferrigura-tala`
  ),
  'The installed CLI must identify the covered source at the release commit.'
);

const { examples } = JSON.parse(
  await readFile(new URL('../app/data/layout-comparison.json', import.meta.url), 'utf8')
);
assert(examples.length > 0);
const assets = new URL('../public/layout-comparison/', import.meta.url);
const scratch = await mkdtemp(join(tmpdir(), 'ferrigura-layout-release-'));
try {
  const config = join(scratch, 'config.json');
  // Use the same measured text settings as the comparison generator.
  await writeFile(config, JSON.stringify({ htmlLabels: false }));
  const diagrams = [];
  for (const { id, source } of examples) {
    assert.match(id, /^[a-z0-9-]+$/);
    assert.equal(await readFile(new URL(`${id}.mmd`, assets), 'utf8'), source);
    const hashes = {};
    for (const engine of ['elk', 'tala']) {
      const expected = await readFile(new URL(`${id}-${engine}.svg`, assets), 'utf8');
      const actual = run(['--config', config, '--layout-engine', engine], source);
      // The CLI adds a newline after each SVG when writing to standard output.
      assert(
        actual === `${expected}\n`,
        `${id} (${engine}) differs from the installed release rendering.`
      );
      hashes[engine] = createHash('sha256').update(expected).digest('hex');
    }
    diagrams.push({ id, ...hashes });
  }
  console.log(
    JSON.stringify({ version: values.version, revision: values.revision, diagrams }, null, 2)
  );
} finally {
  await rm(scratch, { recursive: true, force: true });
}
