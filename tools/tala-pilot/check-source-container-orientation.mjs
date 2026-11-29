// Compare the native quarter turn and its real axis compaction with pinned Go.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile, mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const [checkout, rust, capture] = process.argv.slice(2);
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
const work = await mkdtemp(join(tmpdir(), 'tala-source-container-quarter-'));
try {
  const orientation = join(d2, packageName, 'container_orientation.go');
  const code = await readFile(orientation, 'utf8');
  const needle =
    'if err := compaction(ctx, g, compactionOptions{axis: axis, includeSizes: true, factor: 1, transition: true});';
  assert.equal(code.split(needle).length, 2, 'source orientation compaction boundary');
  const observedOrientation = join(work, 'container_orientation.go');
  await writeFile(
    observedOrientation,
    code.replace(needle, needle.replace('compaction(', 'pilotQuarterCompaction('))
  );
  const overlay = join(work, 'overlay.json');
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: {
        [orientation]: observedOrientation,
        [join(d2, packageName, 'pilot_source_container_orientation_test.go')]: join(
          tool,
          'trace-source-container-orientation-test.go.txt'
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
      '^(TestPilotSourceContainerQuarterTurn|TestContainerOrientation.*)$',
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
  const prefix = 'TALA_SOURCE_CONTAINER_QUARTER_TURN ';
  const cases = observed
    .split('\n')
    .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
  assert.equal(cases.length, 52);
  const expanded = cases.find(({ name }) => name === 'upright-boxes-require-real-axis-expansion');
  assert(
    expanded.input.transitions.some(
      ({ before, after }) => JSON.stringify(before) !== JSON.stringify(after)
    )
  );
  for (const { name, input, expected } of cases) {
    try {
      const actual = JSON.parse(
        execFileSync(resolve(rust), ['--source-container-orientation'], {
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
  if (capture) {
    await writeFile(capture, `[\n${cases.map((entry) => JSON.stringify(entry)).join(',\n')}\n]\n`);
  } else {
    const pinned = new URL(
      '../../crates/ferrigura-tala/src/source_engine/container_direct/quarter_turn/testdata/orientations.json',
      import.meta.url
    );
    assert.deepEqual(cases, JSON.parse(await readFile(pinned, 'utf8')));
  }
  console.log(`Matched ${cases.length} source quarter-turns including native axis compaction.`);
} finally {
  await rm(work, { recursive: true, force: true });
}
