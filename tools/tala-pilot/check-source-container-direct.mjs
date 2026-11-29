// Compare the actual Go orientation preflight and Direct decision before mutation.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile, mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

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
const work = await mkdtemp(join(tmpdir(), 'tala-source-container-direct-'));
try {
  const direct = join(d2, packageName, 'direct.go');
  const source = await readFile(direct, 'utf8');
  const needle = 'return mirrorAxes(ctx, graph, transforms.mirrorX, transforms.mirrorY)';
  assert.equal(source.split(needle).length, 3, 'Direct must have two source mirror paths');
  const observed = join(work, 'direct.go');
  await writeFile(
    observed,
    source.replace(needle, needle.replace('mirrorAxes', 'pilotObserveDirectMirror'))
  );
  const overlay = join(work, 'overlay.json');
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: {
        [direct]: observed,
        [join(d2, packageName, 'pilot_source_container_direct_test.go')]: join(
          tool,
          'trace-source-container-direct-test.go.txt'
        ),
      },
    })
  );
  const output = execFileSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      '^TestPilotSourceContainerDirect$',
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
  const prefix = 'TALA_SOURCE_CONTAINER_DIRECT ';
  const cases = output
    .split('\n')
    .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
  assert.equal(cases.filter(({ input }) => !input.applyGeometry && !input.mirrorAxes).length, 19);
  assert.equal(cases.filter(({ input }) => input.applyGeometry || input.mirrorAxes).length, 17);

  for (const { name, input, expected } of cases) {
    const actual = JSON.parse(
      execFileSync(resolve(rust), ['--source-container-direct'], {
        input: JSON.stringify(input),
        encoding: 'utf8',
        timeout: 20_000,
      })
    );
    assert.deepEqual(actual, expected, name);
  }
  console.log(
    `Matched ${cases.length} container Direct decisions, applied mirrors, tree rollback, and cancellation polls.`
  );
} finally {
  await rm(work, { recursive: true, force: true });
}
