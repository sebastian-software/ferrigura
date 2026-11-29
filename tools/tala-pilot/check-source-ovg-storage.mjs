// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');

const hooks = {
  TestAddNodeUnchecked(source) {
    return after(source, 'assert.Equal(t, 2, len(ovg.Nodes))', '\tobserveOVGStorageUnchecked(ovg)');
  },
  TestMergePortsCanonicalizesBaseAndHierarchyPorts(source) {
    return atEnd(source, '\tobserveOVGStorageMerge(ovg, sharedPoint, ovg.Ports[base], ovg.Ports[hierarchical])');
  },
  TestFixedOverlapsCacheIncludesNodeSubset(source) {
    source = after(source, 'got, err := ovg.fixedOverlapsForBuild(g, subset, guard)', '\tfirstWork := guard.work');
    source = after(source, 'got, err = ovg.fixedOverlapsForBuild(g, full, guard)', '\tsecondWork := guard.work');
    return atEnd(source, '\tobserveOVGStorageCache(firstWork, secondWork, guard.work)');
  },
  TestFixedOverlapsCacheConcurrentSubsets(source) {
    return after(source, 'workers.Wait()', '\tobserveOVGStorageConcurrent()');
  },
  TestBoundingBox(source) {
    source = after(source, 'tl, br, err := guard.ovgBoundingBox(ovg)', '\temptyWork := guard.work');
    const anchor = 'tl, br, err = guard.ovgBoundingBox(ovg)';
    source = replace(source, anchor, `startWork := guard.work\n\t${anchor}`);
    return atEnd(source, '\tobserveOVGStorageBounds(emptyWork, guard.work-startWork, tl, br)');
  },
  TestEquals(source) {
    source = replace(source, 'assert.False(t, ovg1.Equals(ovg2))\n\tn6', 'missingPoint := ovg1.Equals(ovg2)\n\tassert.False(t, ovg1.Equals(ovg2))\n\tn6');
    source = replace(source, 'assert.False(t, ovg1.Equals(ovg2))\n\tovg2.Connect', 'missingLink := ovg1.Equals(ovg2)\n\tassert.False(t, ovg1.Equals(ovg2))\n\tovg2.Connect');
    return atEnd(source, '\tobserveOVGStorageEquals(missingPoint, missingLink, ovg1.Equals(ovg2))');
  },
  TestBuildOVGFromGraphEnsureThereAreEdgesToTraceRoute(source) {
    source = replace(source, '_, _, err = router.search(ctx, edge)', 'route, distance, err := router.search(ctx, edge)');
    return atEnd(source, '\tobserveOVGStorageRoute("shape_route", route, distance)');
  },
  TestAddCornerNodes(source) {
    return atEnd(source, '\tobserveOVGStorageRoute("corners_route", route, d)');
  },
};

function replace(source, oldText, newText) {
  assert(source.includes(oldText), oldText);
  return source.replace(oldText, newText);
}

function after(source, text, insertion) {
  return replace(source, text, `${text}\n${insertion}`);
}

function atEnd(source, insertion) {
  const closing = source.lastIndexOf('\n}');
  assert(closing >= 0);
  return source.slice(0, closing) + '\n' + insertion + source.slice(closing);
}

const go = await observeSourceTest(checkout, {
  observer: 'trace-source-ovg-storage-test.go.txt',
  packageName: 'routing',
  testPattern: `^(${Object.keys(hooks).join('|')})$`,
  sourceHooks: {
    'ovg_test.go'(source) {
      for (const [name, hook] of Object.entries(hooks)) {
        const start = source.indexOf(`func ${name}(`);
        assert(start >= 0, name);
        const next = source.indexOf('\nfunc ', start + 1);
        const end = next < 0 ? source.length : next;
        source = source.slice(0, start) + hook(source.slice(start, end)) + source.slice(end);
      }
      return source;
    },
  },
});
const rust = execFileSync(
  resolve(nativeTests),
  ['ovg::tests::storage', 'route_component::tests::visibility', '--nocapture', '--test-threads=1'],
  { encoding: 'utf8', timeout: 60_000 },
).split('\n');

const prefix = 'TALA_OVG_STORAGE ';
const observations = (lines) => lines.filter((line) => line.includes(prefix))
  .map((line) => line.slice(line.indexOf(prefix) + prefix.length)).sort();
const expected = observations(go);
assert.equal(expected.length, Object.keys(hooks).length);
assert.deepEqual(observations(rust), expected);
console.log(`Matched ${expected.length} pinned Go visibility storage, bounds, and routing cases.`);
