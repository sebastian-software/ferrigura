// Compare guarded cluster discovery with the pinned Go engine.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [source, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(source && rust, 'usage: node check-source-cluster-discovery.mjs <D2 checkout> <Rust>');
const reference = await readFile(new URL('reference/build.sh', import.meta.url), 'utf8');
const pin = /^pin=([a-f0-9]{40})$/m.exec(reference)?.[1];
assert(pin, 'The reference must declare a D2 pin.');
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 };
assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], { ...options, cwd: source }).trim(), pin);
const scratch = await mkdtemp(join(tmpdir(), 'tala-cluster-discovery-'));
const pkg = 'd2layouts/d2talalayout/internal/grouping';
try {
  const probe = join(scratch, 'probe.go');
  const overlay = join(scratch, 'overlay.json');
  await copyFile(new URL('trace-source-cluster-discovery.go.txt', import.meta.url), probe);
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: { [join(source, pkg, 'pilot_cluster_discovery_test.go')]: probe },
    })
  );
  const reference = execFileSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      '^(TestPilotSourceClusterDiscovery|TestClusterOverlap)$',
      '-v',
      `./${pkg}`,
    ],
    { ...options, cwd: source, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  const prefix = 'TALA_SOURCE_CLUSTER_DISCOVERY ';
  const expected = reference
    .split('\n')
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
  assert.equal(expected.length, 110);
  const results = JSON.parse(
    execFileSync(rust, ['--source-cluster-discovery'], {
      ...options,
      input: JSON.stringify(expected.map(({ input }) => input)),
    })
  );
  assert.equal(results.length, expected.length);
  for (const [index, { name, expected: capture }] of expected.entries()) {
    assert.deepEqual(results[index], capture, name);
  }
  console.log(
    `Matched ${results.length} live source cluster indexes and guarded work totals, including accepted formation and six AddClusters runs.`
  );
} finally {
  await rm(scratch, { recursive: true, force: true });
}

const atomicity = await observeSourceTest(source, {
  observer: 'trace-source-add-clusters-atomicity-test.go.txt',
  packageName: 'grouping',
  testPattern:
    '^(TestPilotAddClustersLateAtomicity|TestAddClustersCancellationAfterMutationRestoresExactWholeStageState|TestAddClustersPanicAfterMutationRestoresExactWholeStageState)$',
});
assert.deepEqual(
  atomicity.filter((line) => line.startsWith('TALA_SOURCE_ADD_CLUSTERS_ATOMICITY ')),
  [false, true].map(
    (panic) => `TALA_SOURCE_ADD_CLUSTERS_ATOMICITY panic=${panic} polls=27 next=8674665223082153551`
  )
);
console.log(
  'Go and native tests observe both AddClusters rollback outcomes at poll 27 after one vessel draw.'
);

const sharedJoin = await observeSourceTest(source, {
  observer: 'trace-source-shared-position-join-test.go.txt',
  packageName: 'grouping',
  testPattern:
    '^(TestPilotSharedClusterJoin|TestJoinDistancedClustersRestoresSharedPositionAliases)$',
});
assert.deepEqual(
  sharedJoin.filter((line) => line.startsWith('TALA_JOIN_SHARED_')),
  [
    'TALA_JOIN_SHARED_TRIAL poll=11 left=20,0 right=1000,0 child=20,0 same=true',
    'TALA_JOIN_SHARED_FINAL left=0,0 right=1000,0 child=0,0 same=true',
  ]
);
console.log(
  'Pinned Go matches the native shared-position join mutation and rollback observations.'
);
