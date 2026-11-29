// Check source placement clearance, pairwise exemptions and work charges.
import assert from 'node:assert/strict';
import { observeSourceTest } from './source-go-observation.mjs';

const observed = await observeSourceTest(process.argv[2], {
  observer: 'trace-source-overlap-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: '^TestPilotSourcePositionedOverlap$',
});
const prefix = 'TALA_SOURCE_OVERLAP ';
assert.deepEqual(
  observed.filter((line) => line.startsWith(prefix)).map((line) => line.slice(prefix.length)),
  [
    'x=0 y=0 except=false pair=false w=10 h=10 gap=150 adj=4 hit=true units=6',
    'x=0 y=0 except=true pair=false w=10 h=10 gap=150 adj=4 hit=false units=15',
    'x=21 y=0 except=true pair=false w=10 h=10 gap=150 adj=4 hit=true units=8',
    'x=21 y=0 except=true pair=true w=10 h=10 gap=150 adj=4 hit=false units=7',
    'x=20 y=0 except=true pair=false w=10 h=10 gap=150 adj=4 hit=false units=11',
    'x=0 y=0 except=true pair=false w=31 h=10 gap=150 adj=4 hit=true units=8',
    'x=165 y=-109 except=true pair=false w=10 h=10 gap=109 adj=4 hit=true units=8',
    'x=220 y=30 except=true pair=false w=10 h=10 gap=100 adj=4 hit=true units=8',
    'packing-pair true',
  ]
);
console.log('Go matched eight guarded placement overlaps and the packing clearance case.');
