// Compare the pinned step paths and geometry with the source pipeline kernels.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';

const { values } = parseArgs({
  options: { d2: { type: 'string' }, rust: { type: 'string' } },
});
assert(values.d2 && values.rust, 'Pass --d2 and --rust.');
const root = resolve(values.d2);
const reference = await readFile(new URL('reference/build.sh', import.meta.url), 'utf8');
const pin = /^pin=([a-f0-9]{40})$/m.exec(reference)?.[1];
assert(pin, 'The Go reference must declare a D2 pin.');
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 };
assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], { ...options, cwd: root }).trim(), pin);

const temp = await mkdtemp(join(tmpdir(), 'tala-source-step-paths-'));
try {
  const observer = join(temp, 'trace_test.go');
  await copyFile(new URL('trace-source-sequence-kernels-test.go.txt', import.meta.url), observer);
  const guardObserver = join(temp, 'sequence_guards_test.go');
  await copyFile(
    new URL('trace-source-sequence-guards-test.go.txt', import.meta.url),
    guardObserver
  );
  const packageName = 'd2layouts/d2talalayout/internal/grouping';
  const overlay = join(temp, 'overlay.json');
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: {
        [join(root, packageName, 'pilot_step_paths_test.go')]: observer,
        [join(root, packageName, 'pilot_sequence_guards_test.go')]: guardObserver,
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
      '^(TestPilotSource(SequenceKernels|AddSequences|AddSequencesSnapshotCancellation|SequenceGuards)|TestAddSequencesMidLoopCancellationRestoresRememberedTopology|TestAddSequencesLateCancellationRestoresExactSliceAliases|TestSequenceDefiningEdgesMidContainerTraversalCancellation)$',
      '-v',
      `./${packageName}`,
    ],
    { ...options, cwd: root, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  const prefix = 'TALA_SOURCE_SEQUENCE_KERNELS ';
  const cases = observed
    .split('\n')
    .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
  assert.equal(cases.length, 22);
  const actual = JSON.parse(
    execFileSync(resolve(values.rust), ['--source-sequence-kernels'], {
      ...options,
      input: JSON.stringify(cases.map(({ input }) => input)),
    })
  );
  assert.equal(actual.length, cases.length);
  for (const [index, { name, expected }] of cases.entries()) {
    assert.deepEqual(actual[index], expected, name);
  }
  console.log(`${cases.length} ordered step discovery and vessel geometry comparisons matched Go.`);
  const stagePrefix = 'TALA_SOURCE_ADD_SEQUENCES ';
  const stages = observed
    .split('\n')
    .flatMap((line) =>
      line.startsWith(stagePrefix) ? [JSON.parse(line.slice(stagePrefix.length))] : []
    );
  assert.equal(stages.length, 10);
  for (const { name, input, expected } of stages) {
    const actual = JSON.parse(
      execFileSync(resolve(values.rust), ['--source-add-sequences'], { ...options, input })
    );
    assert.deepEqual(actual, expected, name);
    if (name === 'reverse-container-order') {
      const { beforeRestore, afterRestore, reapplied } = actual.placementAbductions;
      assert.notDeepEqual(afterRestore.edges, beforeRestore.edges, name);
      assert.deepEqual(reapplied.edges, beforeRestore.edges, name);
    }
    if (['parallel-inherited-edges', 'inherited-source-cluster'].includes(name)) {
      const { beforeRestore, afterRestore } = actual.placementAbductions;
      assert.equal(beforeRestore.abductions.length, 2, name);
      assert.notDeepEqual(afterRestore.abductions, beforeRestore.abductions, name);
    }
  }
  console.log(
    `${stages.length} complete AddSequences, next RNG, and inherited placement abduction states matched Go.`
  );
  const cancellations = observed
    .split('\n')
    .filter((line) => line.startsWith('TALA_SOURCE_ADD_SEQUENCES_CANCELLATION '));
  assert.equal(cancellations.length, 12);
  for (const [at, line] of cancellations.entries()) {
    assert.equal(
      line,
      'TALA_SOURCE_ADD_SEQUENCES_CANCELLATION ' +
        `preflight=7 at=${at} polls=${at || 11} installed=${at === 0 || at === 11} ` +
        `final=${at === 0 ? 1 : 0} next=${at === 0 || at === 11 ? '8674665223082153551' : '5577006791947779410'}`
    );
  }
  console.log(
    `${cancellations.length} AddSequences cancellation and RNG states matched pinned observations.`
  );
  const guardPrefix = 'TALA_SOURCE_SEQUENCE_GUARDS ';
  const guards = observed.split('\n').filter((line) => line.startsWith(guardPrefix));
  assert.deepEqual(
    guards.map((line) => line.slice(guardPrefix.length)),
    [
      'mid polls=176 next=5577006791947779410',
      'late polls=11 next=8674665223082153551',
      'defining polls=149',
    ]
  );
  console.log('Three observed sequence guard boundaries match the native rollback tests.');
} finally {
  await rm(temp, { recursive: true, force: true });
}
