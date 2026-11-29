import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, capture] = process.argv.slice(2);
const output = await observeSourceTest(d2, {
  observer: 'trace-source-corridor-rollback-test.go.txt',
  packageName: 'routing',
  testPattern: '^TestHierarchyCorridorCancellationRestoresOriginalPoints$',
  sourceHooks: {
    'post_route_atomicity_test.go': (source) => {
      const type = 'type cancelWhenRouteMutates struct {';
      const poll = 'func (ctx *cancelWhenRouteMutates) Err() error {';
      assert.equal(source.split(type).length, 2);
      assert.equal(source.split(poll).length, 2);
      return source
        .replace(type, type + '\n\tcorridorPolls int\n\tcorridorWork uint64')
        .replace(poll, poll + '\n\tctx.corridorPolls++');
    },
    'hierarchy_corridors.go': (source) => {
      const corridor = 'return refineHierarchyCorridors(g, guard)';
      assert.equal(source.split(corridor).length, 2);
      return source.replace(
        corridor,
        `defer func() {
        if observer, ok := ctx.(interface{ recordCorridorWork(uint64) }); ok {
          observer.recordCorridorWork(guard.used)
        }
      }()
      ${corridor}`
      );
    },
    'hierarchy_corridors_test.go': (source) => {
      const restored = 'original.assertRestored(t)';
      assert.equal(source.split(restored).length, 2);
      return source.replace(restored, restored + '\n\tobserveCorridorRollback(t, ctx)');
    },
  },
});
const prefix = 'TALA_SOURCE_CORRIDOR_ROLLBACK ';
const rows = output.filter((line) => line.startsWith(prefix));
assert.equal(rows.length, 1);
const result = JSON.parse(rows[0].slice(prefix.length));
assert.equal(result.observed, true);
assert.equal(result.restored, true);
if (capture) {
  await writeFile(resolve(capture), JSON.stringify(result) + '\n');
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/layout_graph/source_views/route_stage/refine_selected/hierarchy/corridor-cancel.json',
    import.meta.url
  );
  assert.deepEqual(result, JSON.parse(await readFile(fixture, 'utf8')));
}
console.log(
  `Go cancels after a real corridor move and restores its backing after ${result.polls} polls and ${result.used} work units.`
);
