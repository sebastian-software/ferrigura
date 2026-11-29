// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, native] = process.argv.slice(2);
assert(checkout && native, 'Pass the pinned D2 checkout and the Rust test executable.');
const prefix = 'TALA_SOURCE_STANDALONE_TABLE ';
function rows(lines) {
  return lines.flatMap((line) => {
    const index = line.indexOf(prefix);
    return index < 0 ? [] : [JSON.parse(line.slice(index + prefix.length))];
  });
}
function afterStatements(source, test, statement, observations) {
  const start = source.indexOf(`func ${test}(`);
  assert(start >= 0);
  const following = source.indexOf('\nfunc ', start + 1);
  const end = following < 0 ? source.length : following;
  const parts = source.slice(start, end).split(statement);
  assert.equal(parts.length, observations.length + 1);
  let body = parts[0];
  for (const [index, observation] of observations.entries()) {
    body += statement + observation + parts[index + 1];
  }
  return source.slice(0, start) + body + source.slice(end);
}
const expected = rows(
  await observeSourceTest(checkout, {
    observer: 'trace-source-standalone-table-test.go.txt',
    packageName: 'routing',
    testPattern:
      '^TestRouteEdges(KeepsSelectedTableEdgeOnRowPorts|CancellationRestoresTentativeTableRoute|TableWorkLimitIsExactAndAtomic)$',
    sourceHooks: {
      'standalone_table_ports_test.go': (source) => {
        let body = afterStatements(
          source,
          'TestRouteEdgesKeepsSelectedTableEdgeOnRowPorts',
          '\tassertRoute()\n',
          [
            '\tobserveStandaloneTable(t, "initial", graph, nil)\n',
            '\tobserveStandaloneTable(t, "repeat", graph, nil)\n',
          ]
        );
        body = afterStatements(
          body,
          'TestRouteEdgesCancellationRestoresTentativeTableRoute',
          '\tsnapshot.assertRestored(t)\n',
          ['\tobserveStandaloneTable(t, "cancelled", graph, nil)\n']
        );
        return afterStatements(
          body,
          'TestRouteEdgesTableWorkLimitIsExactAndAtomic',
          '\t}\n\twantFrom, wantTo, hasFrom, hasTo, _ := edge.FacingTablePortValues(nil, nil)\n',
          ['\tobserveStandaloneTable(t, "exact-limit", graph, &high)\n']
        );
      },
    },
  })
);
const output = execFileSync(
  resolve(native),
  ['positioned_coordinator::tests::table', '--nocapture'],
  {
    encoding: 'utf8',
    env: { ...process.env, TALA_SOURCE_STANDALONE_TABLE: '1' },
  }
);
const actual = new Map(rows(output.split('\n')).map((row) => [row.name, row]));
assert.deepEqual(
  expected.map(({ name }) => name),
  ['initial', 'repeat', 'cancelled', 'exact-limit']
);
assert.equal(actual.size, expected.length);
for (const row of expected) assert.deepEqual(actual.get(row.name), row, row.name);
console.log(
  `Matched ${actual.size} pinned Go standalone SQL route results and the exact work limit.`
);
