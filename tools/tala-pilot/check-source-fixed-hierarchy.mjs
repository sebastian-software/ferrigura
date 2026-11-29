// Compare whole hierarchy stages on the pinned fixed-node cases.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';

const {
  values: { d2, rust, oracle },
} = parseArgs({
  options: {
    d2: { type: 'string' },
    rust: { type: 'string' },
    oracle: { type: 'string' },
  },
});
assert(d2 && rust, 'Pass --d2 and --rust.');
const root = resolve(d2);
const options = { encoding: 'utf8', timeout: 120_000, maxBuffer: 4_000_000 };
const goOptions = {
  ...options,
  cwd: root,
  env: { ...process.env, GOFLAGS: '', GOWORK: 'off', GOTOOLCHAIN: 'local' },
};
const reference = await readFile(new URL('reference/build.sh', import.meta.url), 'utf8');
assert.equal(
  execFileSync('git', ['rev-parse', 'HEAD'], goOptions).trim(),
  /^pin=([a-f0-9]{40})$/m.exec(reference)?.[1]
);
assert.equal(
  execFileSync('git', ['status', '--porcelain', '--untracked-files=all'], goOptions),
  ''
);

const scratch = await mkdtemp(join(tmpdir(), 'tala-source-fixed-hierarchy-'));
try {
  const fixtures = [
    [
      'engine',
      'trace-source-fixed-hierarchy-engine-test.go.txt',
      ['TestPilotFixedHierarchyEngineStage', 'TestHierarchyStageDoesNotMoveFixedMember'],
    ],
    [
      'hierarchy',
      'trace-source-fixed-hierarchy-test.go.txt',
      [
        'TestPilotFixedHierarchyIsolates',
        'TestAssignNodeHierarchyKeepsUnrelatedForcedComponent',
        'TestAssignNodeHierarchyKeepsUnrelatedAutomaticComponent',
      ],
    ],
  ];
  const captured = [];
  for (const [name, fixture, tests] of fixtures) {
    const scope = `d2layouts/d2talalayout/internal/${name}`;
    const probe = join(scratch, `${name}_test.go`);
    await copyFile(new URL(fixture, import.meta.url), probe);
    const overlay = join(scratch, `${name}.json`);
    await writeFile(
      overlay,
      JSON.stringify({ Replace: { [join(root, scope, 'pilot_fixed_hierarchy_test.go')]: probe } })
    );
    const output = execFileSync(
      'go',
      [
        'test',
        '-mod=readonly',
        '-count=1',
        `-overlay=${overlay}`,
        '-run',
        `^(${tests.join('|')})$`,
        '-v',
        `./${scope}`,
      ],
      goOptions
    );
    const prefix = 'TALA_SOURCE_FIXED_HIERARCHY ';
    captured.push(
      ...output
        .split('\n')
        .filter((line) => line.startsWith(prefix))
        .map((line) => JSON.parse(line.slice(prefix.length)))
    );
  }
  const actual = JSON.parse(
    execFileSync(resolve(rust), ['--source-fixed-hierarchy'], { ...options, input: '' })
  );
  const byName = (rows) => Object.fromEntries(rows.map((row) => [row.name, row.stages]));
  assert.equal(captured.length, 3);
  assert.deepEqual(byName(actual), byName(captured));
  console.log(
    'All seven fixed-hierarchy snapshots match stock Go positions, rank ownership and adjacency.'
  );

  const topLevel = 'd2layouts/d2talalayout';
  const probe = join(scratch, 'fixed_layout_test.go');
  await copyFile(new URL('trace-source-fixed-layout-test.go.txt', import.meta.url), probe);
  const overlay = join(scratch, 'fixed_layout.json');
  await writeFile(
    overlay,
    JSON.stringify({ Replace: { [join(root, topLevel, 'pilot_fixed_layout_test.go')]: probe } })
  );
  const full = execFileSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      '^(TestPilotFixedLayout|TestLayoutKeepsForcedHierarchyWithUnrelatedFixedNode)$',
      '-v',
      `./${topLevel}`,
    ],
    goOptions
  );
  const prefix = 'TALA_FIXED_LAYOUT ';
  const goLayout = JSON.parse(
    full
      .split('\n')
      .find((line) => line.startsWith(prefix))
      .slice(prefix.length)
  );
  const rustLayout = JSON.parse(
    execFileSync(resolve(rust), ['--source-fixed-layout'], { ...options, input: '' })
  );
  if (oracle)
    await writeFile(resolve(oracle), JSON.stringify({ captured, actual, goLayout, rustLayout }));
  assert.deepEqual(rustLayout, goLayout);
  console.log(
    'The selected fixed hierarchy matches all nine stock Go node boxes and seven routes.'
  );
} finally {
  await rm(scratch, { recursive: true, force: true });
}
