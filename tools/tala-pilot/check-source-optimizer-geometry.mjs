// Compare guarded candidate geometry and its exact work with pinned Go.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile, mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and native probe.');
const d2 = resolve(checkout);
const tool = dirname(fileURLToPath(import.meta.url));
const packageName = 'd2layouts/d2talalayout/internal/placement';
const revision = /^pin=([a-f0-9]{40})$/m.exec(
  await readFile(join(tool, 'reference/build.sh'), 'utf8')
)?.[1];
assert.equal(
  execFileSync('git', ['rev-parse', 'HEAD'], { cwd: d2, encoding: 'utf8' }).trim(),
  revision
);
const work = await mkdtemp(join(tmpdir(), 'tala-source-optimizer-geometry-'));
try {
  const overlay = join(work, 'overlay.json');
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: {
        [join(d2, packageName, 'pilot_source_optimizer_geometry_test.go')]: join(
          tool,
          'trace-source-optimizer-geometry-test.go.txt'
        ),
      },
    })
  );
  const observed = execFileSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      '^(TestPilotSourceOptimizerGeometry|TestPilotSourceOptimizerRawAncestry|TestOptimizerAncestryHostileDepthIsIterative|TestCanOptimizeNode|TestOptimizerSetupHonorsCanceledContext|TestPilotSourceOptimizerLongDistanceTail|TestSizedOptimizerDoesNotTruncateLargeParallelEdgeRequirements|TestOptimizerOccupancyTreatsSignedZeroAsEqual|TestMoveNodeToBest|TestBestSwapCandidate|TestSizedSwapRestoresPositionsOnSymmetryCancellation)$',
      '-v',
      `./${packageName}`,
    ],
    {
      cwd: d2,
      encoding: 'utf8',
      maxBuffer: 24 * 1024 * 1024,
      env: { ...process.env, GOFLAGS: '', GOWORK: 'off' },
    }
  );
  const prefix = 'TALA_SOURCE_OPTIMIZER_GEOMETRY ';
  const cases = observed
    .split('\n')
    .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
  assert.equal(cases.length, 112);
  for (const { name, input, expected } of cases) {
    try {
      const actual = JSON.parse(
        execFileSync(resolve(rust), ['--source-optimizer-geometry'], {
          input: JSON.stringify(input),
          encoding: 'utf8',
          timeout: 20_000,
        })
      );
      assert.deepEqual(actual, expected);
    } catch (error) {
      throw new Error(name, { cause: error });
    }
  }
  assert.deepEqual(
    observed.split('\n').filter((line) => line.startsWith('TALA_SOURCE_OPTIMIZER_LONG_TAIL ')),
    ['TALA_SOURCE_OPTIMIZER_LONG_TAIL work=16 points=[[300,-100],[300,1500],[0,500],[1400,500]]']
  );
  console.log(`Matched ${cases.length} source optimizer geometry and work receipts.`);
} finally {
  await rm(work, { recursive: true, force: true });
}

const median = await observeSourceTest(d2, {
  observer: 'trace-source-optimizer-median-test.go.txt',
  packageName: 'placement',
  testPattern:
    '^(TestPilotSourceOptimizerMedianSingleton|TestOptimizerMedianSingleton|TestOptimizerMedianSingletonRetainsErrorOrder)$',
});
function bits(value) {
  const bytes = Buffer.alloc(8);
  bytes.writeDoubleBE(value);
  return bytes.toString('hex');
}
assert.deepEqual(
  median.filter((line) => line.startsWith('TALA_SOURCE_OPTIMIZER_MEDIAN ')),
  [
    `sizeless ok ${bits(1.75)}/${bits(-2.25)} polls=3 work=1`,
    `sized ok ${bits(3.25 / 3)}/${bits(1.25 / 3)} polls=3 work=1`,
    `nan ok nan/${bits(-2.25)} polls=3 work=1`,
    'W-1 limit - polls=1 work=1',
    'cancel-before-cell canceled - polls=3 work=1',
    'missing-before-poll missing - polls=1 work=1',
  ].map((line) => 'TALA_SOURCE_OPTIMIZER_MEDIAN ' + line)
);
console.log(
  'Six singleton median arithmetic, work and cancellation observations match the native cases.'
);

const mutations = await observeSourceTest(d2, {
  observer: 'trace-source-optimizer-mutation-test.go.txt',
  packageName: 'placement',
  testPattern:
    '^(TestPilotSourceOptimizerMutation|TestPilotSourceOptimizerMutationClosure|TestPilotSourceOptimizerMutationReuse|TestOptimizerMutationScratchRecapturesAndReleases|TestOptimizerCostSnapshotCancellationChargesExactCacheWork|TestOptimizerCostSnapshotWorkLimitBoundary|TestOptimizerCostSnapshotChecksCancellationAfterCopy)$',
});
const mutationPrefix = 'TALA_SOURCE_OPTIMIZER_MUTATION ';
const expected = mutations
  .filter((line) => line.startsWith(mutationPrefix))
  .map((line) => JSON.parse(line.slice(mutationPrefix.length)));
const actual = JSON.parse(
  execFileSync(resolve(rust), ['--source-optimizer-mutation'], {
    encoding: 'utf8',
    timeout: 20_000,
  })
);
assert.equal(expected.length, 4);
assert.deepEqual(actual, expected);
assert.deepEqual(
  mutations.filter((line) => line.startsWith('TALA_SOURCE_OPTIMIZER_CLOSURE ')),
  ['TALA_SOURCE_OPTIMIZER_CLOSURE work=13 restored=true']
);
console.log('Four optimizer snapshot outcomes and the complete hidden-node closure match Go.');
assert.deepEqual(
  mutations.filter((line) => line.startsWith('TALA_SOURCE_OPTIMIZER_SCRATCH ')),
  ['TALA_SOURCE_OPTIMIZER_SCRATCH work=[394 6 46] restored=true']
);
console.log('Three Go snapshots restore repeatedly and reuse the same released scratch.');
