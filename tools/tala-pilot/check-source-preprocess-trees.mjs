// Compare the source pipeline's guarded tree operations with the pinned Go functions.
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

const temp = await mkdtemp(join(tmpdir(), 'tala-source-preprocess-trees-'));
try {
  const observer = join(temp, 'trace_test.go');
  await copyFile(new URL('trace-source-preprocess-trees-test.go.txt', import.meta.url), observer);
  const packageName = 'd2layouts/d2talalayout/internal/trees';
  const overlay = join(temp, 'overlay.json');
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: { [join(root, packageName, 'pilot_source_preprocess_trees_test.go')]: observer },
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
      '^TestPilotSourcePreprocessTree(s|Transaction)$',
      '-v',
      `./${packageName}`,
    ],
    { ...options, cwd: root, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  const prefix = 'TALA_SOURCE_PREPROCESS_TREES ';
  const cases = observed
    .split('\n')
    .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
  assert.equal(cases.length, 23);
  for (const { name, expected, input } of cases) {
    const actual = JSON.parse(
      execFileSync(resolve(values.rust), ['--source-preprocess-trees'], {
        ...options,
        input: JSON.stringify(input),
      })
    );
    assert.deepEqual(actual, expected, name);
  }
  console.log(
    `${cases.length} source PreprocessTrees topology, forest and guarded work comparisons matched Go.`
  );
  const transactionPrefix = 'TALA_SOURCE_PREPROCESS_TREE_TRANSACTION ';
  const transactions = observed
    .split('\n')
    .flatMap((line) =>
      line.startsWith(transactionPrefix) ? [JSON.parse(line.slice(transactionPrefix.length))] : []
    );
  assert.equal(transactions.length, 6);
  for (const { name, expected, input } of transactions) {
    const actual = JSON.parse(
      execFileSync(resolve(values.rust), ['--source-preprocess-tree-transaction'], {
        ...options,
        input: JSON.stringify(input),
        stdio: ['pipe', 'pipe', 'pipe'],
      })
    );
    assert.deepEqual(actual, expected, name);
  }
  console.log(
    `${transactions.length} source PreprocessTrees transaction outcomes and poll counts matched Go.`
  );
} finally {
  await rm(temp, { recursive: true, force: true });
}
