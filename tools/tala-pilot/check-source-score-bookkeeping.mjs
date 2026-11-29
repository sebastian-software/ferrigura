// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests, capture] = process.argv.slice(2);
assert(checkout && (nativeTests || capture), 'Pass the pinned Go checkout and Rust test binary.');
const source = await observeSourceTest(checkout, {
  observer: 'trace-source-score-bookkeeping-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestScoreMemoBookkeepingRandomOperations$',
  sourceHooks: {
    'optimizer_search3_test.go': (code) => {
      const start = code.indexOf('func TestScoreMemoBookkeepingRandomOperations(');
      const end = code.indexOf('func nestedMoveGraph(', start);
      assert(start >= 0 && end > start);
      let body = code.slice(start, end);
      function edit(anchor, replacement) {
        assert.equal(body.split(anchor).length, 2, anchor);
        body = body.replace(anchor, replacement);
      }
      const owner = 'optim.txGuard = txGuard';
      edit(owner, owner + '\n\t\ttrace := newBookkeepingTrace(t, trial, g, stats)');
      const begin = 'var err error\n\t\t\tswitch kind';
      edit(
        begin,
        'var err error\n\t\t\tinput := map[string]any{"node": node.ID}\n\t\t\tswitch kind'
      );
      const move =
        'moved, err = optim.moveNodeToBestGuarded(ctx, node, points, random.Intn(2) == 0, guard)';
      edit(
        move,
        'mustImprove := random.Intn(2) == 0\n\t\t\t\tinput["operation"], input["points"], input["mustImprove"] = "move", bookkeepPoints(points), mustImprove\n\t\t\t\tmoved, err = optim.moveNodeToBestGuarded(ctx, node, points, mustImprove, guard)'
      );
      const swap = 'counts["swap"]++';
      edit(swap, swap + '\n\t\t\t\tinput["operation"] = "swap"');
      const commit = 'err = optim.commitSwap(node, other, guard)';
      edit(
        commit,
        'input["other"], input["points"] = other.ID, bookkeepPoints(points)\n\t\t\t\t\t' + commit
      );
      for (const operation of ['transpose', 'herds', 'hub', 'stage']) {
        const count = `counts["${operation}"]++`;
        edit(count, count + `\n\t\t\t\tinput["operation"] = "${operation}"`);
      }
      const hub = 'err = optim.reSearchHub(ctx, node, spokes, 1, nil, true, nil, guard)';
      edit(hub, 'input["spokes"] = bookkeepSlots(spokes)\n\t\t\t\t' + hub);
      const change = 'node.TopLeft = geo.NewPoint(node.TopLeft.X, node.TopLeft.Y+g.CellSize)';
      edit(change, change + '\n\t\t\t\t\tinput["external"] = bookkeepPoint(*node.TopLeft)');
      const close = '\t\t}\n\t\toptim.txGuard = nil';
      edit(
        close,
        '\t\t\ttrace.event(input, g, stats, &optim.scores, err, guard.Used(), txGuard.Used())\n\t\t}\n\t\ttrace.emit(t)\n\t\toptim.txGuard = nil'
      );
      return code.slice(0, start) + body + code.slice(end);
    },
  },
});
const prefix = 'FERRIGURA_SCORE_BOOKKEEPING ';
const events = source
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(events.length, 120);
assert(events.every(({ events }) => events.length === 40));
if (capture) await writeFile(resolve(capture), JSON.stringify(events));
if (nativeTests && nativeTests !== '-') {
  const scratch = await mkdtemp(resolve(tmpdir(), 'tala-bookkeeping-'));
  try {
    const file = resolve(scratch, 'bookkeeping.json');
    await writeFile(file, JSON.stringify(events));
    const native = spawnSync(
      resolve(nativeTests),
      ['source_score_memo_bookkeeping_replays_original_operations', '--nocapture'],
      {
        encoding: 'utf8',
        env: { ...process.env, TALA_SCORE_BOOKKEEPING: file },
        timeout: 180_000,
      }
    );
    assert.equal(native.status, 0, native.error?.message ?? native.stdout + native.stderr);
    assert.match(native.stdout, /120 trials and 4800 original optimizer operations/);
    console.log(
      'Matched the source bookkeeping for 120 trials and 4,800 original optimizer operations.'
    );
  } finally {
    await rm(scratch, { recursive: true, force: true });
  }
}
