import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, binary] = process.argv.slice(2);
const prefix = 'FERRIGURA_TREE_ANNOTATION ';
const records = (lines) =>
  lines
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
const go = records(
  await observeSourceTest(checkout, {
    observer: 'trace-source-tree-annotation-test.go.txt',
    packageName: 'routing',
    testPattern: '^TestFerriguraSourceTreeAnnotations$',
    sourceHooks: {
      'coordinator.go': (source) => {
        const start = '\tvar treeFallback []*Route';
        const end = '\tunroutedEdges := make([]*layoutgraph.Edge, 0, len(g.Edges))';
        assert.equal(source.split(start).length, 2);
        assert.equal(source.split(end).length, 2);
        return source
          .replace(start, '\tferriguraAnnotationStart = ovgGuard.work\n' + start)
          .replace(
            end,
            '\tferriguraTraceTreeAnnotations(g, existingRoutes, treeFallback, ovgGuard.work)\n' +
              end
          );
      },
    },
  })
);
assert.equal(go.length, 4);
if (binary) {
  const output = execFileSync(binary, ['source_tree_annotations_match_pinned_go', '--nocapture'], {
    encoding: 'utf8',
    env: { ...process.env, TALA_SOURCE_OVG_TREE_TRACE: '1' },
  });
  assert.deepEqual(records(output.split('\n')), go);
}
console.log(JSON.stringify(go));
