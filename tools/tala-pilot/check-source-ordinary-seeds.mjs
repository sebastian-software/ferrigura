// Compare validated source-engine attempts and the projected ordinary winner with pinned Go.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdtemp, readdir, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

const {
  positionals: [checkout, measure, native],
  values,
} = parseArgs({
  allowPositionals: true,
  options: { fixture: { type: 'string', multiple: true }, compact: { type: 'boolean' } },
});
assert(
  checkout && measure && native,
  'Pass the pinned D2 checkout, Ferrigura measure tool and native probe.'
);
const fixtures = fileURLToPath(new URL('fixtures/', import.meta.url));
const available = (await readdir(fixtures, { recursive: true }))
  .filter((name) => name.endsWith('.mmd'))
  .sort();
const cases = values.fixture ?? available;
assert(cases.length > 0, 'No flowchart fixtures');
assert.equal(new Set(cases).size, cases.length, 'Select each fixture once.');
for (const name of cases) assert(available.includes(name), `Unknown flowchart fixture ${name}.`);
const compact = values.compact ?? false;
const operation = compact ? '--source-compact-trial' : '--source-ordinary-seeds';
const options = { encoding: 'utf8', maxBuffer: 16_000_000, timeout: 60_000 };
const scratch = await mkdtemp(join(tmpdir(), 'ferrigura-ordinary-seeds-'));
const mismatches = [];
try {
  const reference = join(scratch, 'reference');
  const d2 = resolve(checkout);
  const overlayScript = fileURLToPath(new URL('trace-overlay.mjs', import.meta.url));
  execFileSync(process.execPath, [overlayScript, d2, scratch, 'ordinary-seeds'], options);
  const build = fileURLToPath(new URL('reference/build.sh', import.meta.url));
  execFileSync('sh', [build, d2, reference], {
    ...options,
    env: { ...process.env, GOFLAGS: `-overlay=${join(scratch, 'overlay.json')}` },
  });
  for (const name of cases) {
    try {
      const measured = execFileSync(resolve(measure), ['measure', join(fixtures, name)], options);
      const graph = JSON.parse(measured);
      const expected = observeReference(reference, measured);
      const actual = JSON.parse(
        execFileSync(resolve(native), [operation], {
          ...options,
          input: JSON.stringify({ graph }),
        })
      );
      assert.deepEqual(
        actual.attempts,
        expected.attempts,
        'ordinary scores and orientation eligibility'
      );
      const { boxes, edges, ...winner } = expected.winner;
      assert.deepEqual(actual.winner, winner, 'selected winner');
      if (compact)
        assert.equal(actual.compacted, expected.compacted, 'compact hierarchy trial acceptance');
      assert.deepEqual(
        actual.layout.nodes.map(({ id }) => id),
        graph.nodes.map(({ id }) => id),
        'authored node order'
      );
      assert.deepEqual(
        actual.layout.nodes.map(({ x, y, width, height }) => [x, y, width, height].map(bits)),
        boxes,
        'projected node boxes'
      );
      const index = new Map(graph.edges.map(({ id }, index) => [id, index]));
      assert.deepEqual(
        actual.layout.edges.map((edge) => ({
          index: index.get(edge.id),
          points: edge.points.map(point),
          label: edge.label && point(edge.label),
          curve: edge.isCurve,
        })),
        edges,
        'projected edge order, routes, and label centers'
      );
    } catch (error) {
      mismatches.push(name);
      console.error(`${name}: ${error.message}`);
    }
  }
} finally {
  await rm(scratch, { recursive: true, force: true });
}
const phase = compact ? 'compact hierarchy trial selections' : 'ordinary seed selections';
console.log(
  `${cases.length - mismatches.length}/${cases.length} exact ${phase} and projected layouts.`
);
if (mismatches.length > 0) process.exitCode = 1;

function observeReference(binary, measured) {
  const run = spawnSync(binary, ['--default'], {
    ...options,
    input: measured,
    env: {
      ...process.env,
      TALA_PILOT_ORDINARY_SEEDS: '1',
      TALA_PILOT_COMPACT_TRIAL: compact ? '1' : '0',
    },
  });
  assert.ifError(run.error);
  assert.equal(run.status, 0, run.stderr);
  const records = (kind) => {
    const prefix = `TALA_PILOT_ORDINARY_${kind} `;
    return run.stderr
      .split('\n')
      .filter((line) => line.startsWith(prefix))
      .map((line) => JSON.parse(line.slice(prefix.length)));
  };
  const attempts = records('ATTEMPT').sort((a, b) => a.index - b.index);
  const winners = records(compact ? 'COMPACT_WINNER' : 'WINNER');
  const compacted = records('COMPACTED');
  assert.equal(compacted.length, Number(compact), 'Go compact hierarchy trial receipt');
  assert.deepEqual(
    attempts.map(({ seed }) => seed),
    [1, 2, 3],
    'Go ordinary seed attempts'
  );
  assert.equal(winners.length, 1, 'Go must select one ordinary winner');
  return { attempts, winner: winners[0], compacted: compacted[0] };
}

function bits(value) {
  const buffer = Buffer.allocUnsafe(8);
  buffer.writeDoubleBE(value);
  return buffer.toString('hex');
}

function point({ x, y }) {
  return [bits(x), bits(y)];
}
