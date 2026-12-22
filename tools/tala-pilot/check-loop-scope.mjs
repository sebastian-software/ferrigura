// Compare a positioned loop inspection to the original pinned Go scope.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

const { positionals, values } = parseArgs({
  allowPositionals: true,
  options: { source: { type: 'boolean' } },
});
const [d2, ferrigura, pilot] = positionals.map((path) => resolve(path));
assert(
  d2 && Boolean(ferrigura) === Boolean(pilot),
  'Pass the pinned D2 checkout and optionally both Ferrigura executables.'
);
const pin = 'b463ea5d47272f4da6e1e08012dbb15a6a4dbcde';
assert.equal(
  execFileSync('git', ['-C', d2, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim(),
  pin
);
const scratch = await mkdtemp(join(tmpdir(), 'tala-loop-scope-'));
const packageDir = 'd2layouts/d2talalayout/internal/quality';
try {
  const source = join(d2, packageDir, 'loop_inspection_test.go');
  const extension = await readFile(new URL('trace-loop-scope.go.txt', import.meta.url), 'utf8');
  const test = join(scratch, 'loop_inspection_test.go');
  const overlay = join(scratch, 'overlay.json');
  const reference = join(scratch, 'reference.json');
  const imports = [
    'encoding/json',
    'fmt',
    'sort',
    'github.com/d2lang/d2/d2layouts/d2talalayout/internal/labeling',
    'github.com/d2lang/d2/lib/label',
  ]
    .map((path) => JSON.stringify(path))
    .join('\n');
  await writeFile(
    test,
    (await readFile(source, 'utf8')).replace('import (', `import (\n${imports}`) + extension
  );
  await writeFile(overlay, JSON.stringify({ Replace: { [source]: test } }));
  const go = execFileSync(
    'go',
    [
      'test',
      '-overlay',
      overlay,
      `./${packageDir}`,
      '-run',
      '^Test(PilotLoopScope|LoopRepairKeepsExistingClearances|LoopInspectionUsesNonrectangularBoundsOnlyAsVeto)$',
      '-v',
      '-count=1',
    ],
    { cwd: d2, encoding: 'utf8', maxBuffer: 8 * 1024 * 1024, timeout: 60_000 }
  );
  const prefix = 'TALA_LOOP_SCOPE ';
  const records = go
    .split('\n')
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
  assert.equal(records.length, 9);
  await writeFile(reference, JSON.stringify(records));
  const rust = execFileSync(
    'cargo',
    [
      'test',
      '--locked',
      '-p',
      'ferrigura-tala',
      'quality::loop_inspection::tests::pinned_go_loop_scope_preserves_route_and_caption_pair_identities',
      '--',
      '--exact',
      '--ignored',
    ],
    {
      cwd: fileURLToPath(new URL('../..', import.meta.url)),
      env: { ...process.env, TALA_TEST_LOOP_SCOPE_ORACLE: reference },
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'inherit'],
      timeout: 60_000,
    }
  );
  assert.match(rust, /test result: ok\. 1 passed/, 'The native loop scope replay did not execute.');
  for (const { name, expected, improves } of records) {
    console.log(
      `${name} · ${expected.conflicts} loop conflicts · ${expected.pairs.length} pairs · ${expected.work} work units${improves === undefined ? '' : ` · improves ${improves}`}`
    );
  }
  if (ferrigura) await checkPublicRepair(d2, ferrigura, pilot, scratch);
} finally {
  await rm(scratch, { force: true, recursive: true });
}

async function checkPublicRepair(d2, ferrigura, pilot, scratch) {
  const source = join(d2, 'd2layouts/d2talalayout/loop_clearance.go');
  const trace = join(scratch, 'loop_clearance.go');
  const overlay = join(scratch, 'public-overlay.json');
  const traced = join(scratch, 'traced-reference');
  const original = await readFile(source, 'utf8');
  const before = 'if err != nil || before.LoopConflicts == 0 {';
  const after = 'if err != nil || !after.Improves(before) {';
  assert(
    original.includes(before) && original.includes(after),
    'Pinned loop trial hooks are missing.'
  );
  const logBefore = String.raw`if err == nil { fmt.Fprintf(os.Stderr, "TALA_LOOP_BEFORE %d\n", before.LoopConflicts) }`;
  const logAfter = String.raw`if err == nil { fmt.Fprintf(os.Stderr, "TALA_LOOP_AFTER %d %t\n", after.LoopConflicts, after.Improves(before)) }`;
  await writeFile(
    trace,
    original
      .replace('"context"', '"context"\n"fmt"\n"os"')
      .replace(before, logBefore + '\n' + before)
      .replace(after, logAfter + '\n' + after)
  );
  await writeFile(overlay, JSON.stringify({ Replace: { [source]: trace } }));
  execFileSync(fileURLToPath(new URL('reference/build.sh', import.meta.url)), [d2, traced], {
    env: { ...process.env, GOFLAGS: `-overlay=${overlay}` },
    timeout: 60_000,
  });
  const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 4_000_000 };
  // Go's loop trial for each fixture as Ferrigura measures it: conflicts before,
  // after, and whether Go accepts the trial. The set covers skipped, accepted
  // and retained trials; a file name can name a different outcome.
  for (const [name, prior, next, accepted] of [
    ['loop-clearance-accept.mmd', 1, 0, true],
    ['loop-clearance-reject.mmd', 2, 0, true],
    ['connected-loop-clearance-clean.mmd', 0],
    ['connected-loop-clearance-accept.mmd', 2, 2, false],
    ['connected-loop-clearance-reject.mmd', 2, 2, false],
    ['connected-loop-clearance-mixed-arrows.mmd', 1, 0, true],
    ['connected-loop-clearance-wide-reserve.mmd', 0],
  ]) {
    const file = fileURLToPath(new URL(`fixtures/${name}`, import.meta.url));
    const input = execFileSync(ferrigura, ['measure', file], options);
    const go = spawnSync(traced, ['--default'], { ...options, input });
    assert.ifError(go.error);
    assert.equal(go.status, 0, go.stderr);
    const events = go.stderr.split('\n');
    assert(events.includes(`TALA_LOOP_BEFORE ${prior}`), go.stderr);
    if (next === undefined) {
      assert(!events.some((event) => event.startsWith('TALA_LOOP_AFTER ')), go.stderr);
    } else {
      assert(events.includes(`TALA_LOOP_AFTER ${next} ${accepted}`), go.stderr);
    }
    let actual;
    if (values.source) {
      const graph = JSON.parse(input);
      const ordinary = JSON.parse(
        execFileSync(pilot, ['--source-ordinary-seeds'], {
          ...options,
          input: JSON.stringify({ graph }),
        })
      );
      const receipt = JSON.parse(
        execFileSync(pilot, ['--source-loop-clearance'], {
          ...options,
          input: JSON.stringify({ graph, seed: ordinary.winner.seed }),
        })
      );
      assert.equal(receipt.before, prior, `${name} incumbent conflicts`);
      assert.equal(receipt.after, next ?? null, `${name} attempted conflicts`);
      assert.equal(receipt.accepted, accepted ?? false, `${name} trial acceptance`);
      actual = {
        nodes: receipt.layout.nodes.map(({ id, x, y, width, height }) => ({
          id,
          x,
          y,
          width,
          height,
        })),
        edges: receipt.layout.edges.map(({ id, points, label }) => ({ id, points, label })),
      };
    } else {
      actual = JSON.parse(execFileSync(pilot, ['--layout'], { ...options, input }));
    }
    const expected = JSON.parse(go.stdout);
    assert.deepEqual(
      actual.nodes,
      expected.nodes.map(({ id, x, y, width, height }) => ({ id, x, y, width, height })),
      name
    );
    assert.deepEqual(
      actual.edges,
      expected.edges.map(({ id, points, label = null }) => ({ id, points, label })),
      name
    );
    const result =
      next === undefined
        ? `${prior} loop conflicts · skipped trial`
        : `${prior} to ${next} loop conflicts · ${accepted ? 'accepted' : 'retained incumbent'}`;
    console.log(`${name} · ${result}`);
  }
}
