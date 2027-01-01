/**
 * Coverage checks for the bundled font faces (`tools/port/fonts/bundled.ts`) and placeholder
 * measurement warnings (`tools/port/geometry/measurement-coverage.ts`).
 */
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { describe, it } from 'node:test';

import {
  MONO_FILES,
  SANS_FILES,
  faceCoverage,
  labelCoverage,
  unicodeRange,
} from '../fonts/bundled.ts';
import { placeholderCoverageWarnings } from './measurement-coverage.ts';

describe('the coverage of the bundled faces', () => {
  it('keeps the same character coverage across all designs of each default text family', () => {
    assert.equal(SANS_FILES.length, 12);
    assert.equal(faceCoverage(SANS_FILES[0]).size, 634);
    for (const [first, ...others] of [SANS_FILES, MONO_FILES]) {
      for (const file of others) assert.deepEqual(faceCoverage(file), faceCoverage(first), file);
    }
  });

  it('covers what the text faces, the arrows, the text symbols and the emoji draw', () => {
    const covered = labelCoverage();
    for (const code of [0x41, 0xe9, 0x2192, 0x2665, 0x26a0, 0x2713, 0x1f600, 0x2615, 0x2795]) {
      assert.equal(covered.has(code), true, `U+${code.toString(16)}`);
    }
  });

  it('does not cover CJK, kana, box drawing, or emoji that Twemoji lacks', () => {
    const covered = labelCoverage();
    for (const code of [0x63d0, 0x307c, 0x3315, 0x2500, 0x1f6d8]) {
      assert.equal(covered.has(code), false, `U+${code.toString(16)}`);
    }
  });

  it('keeps the characters of Atkinson Mono out of a label, as no label falls back to it', () => {
    assert.equal(faceCoverage('AtkinsonHyperlegibleMono-Regular.ttf').has(0x266a), true);
    assert.equal(labelCoverage().has(0x266a), false);
  });

  it('writes a range list of exactly the code points it is given', () => {
    assert.equal(
      unicodeRange([0x2600, 0x2601, 0x2602, 0x2605, 0x2665]),
      'U+2600-2602, U+2605, U+2665'
    );
    assert.equal(unicodeRange([]), '');
  });
});

describe('internal measurement coverage', () => {
  it('reports missing placeholder glyphs for Mono and not Ferrigura Sans', () => {
    const source = 'sequenceDiagram\n  A->>B: using #lt;br#gt;';
    assert.deepEqual(placeholderCoverageWarnings(source, 'sans'), []);
    const warnings = placeholderCoverageWarnings(source, 'mono');
    assert.equal(warnings.length, 4);
    assert.ok(warnings.every((warning) => warning.includes('U+FB02 ﬂ')));
  });
  it('diagnoses the actual sequence line-break fixture for Mono and not Ferrigura Sans', () => {
    const source = readFileSync(
      new URL(
        '../../../e2e/diagrams/sequence/nightly-check/should-handle-different-line-breaks.mmd',
        import.meta.url
      ),
      'utf8'
    );
    assert.deepEqual(placeholderCoverageWarnings(source, 'sans'), []);
    assert.equal(placeholderCoverageWarnings(source, 'mono').length, 4);
  });
  it('recognizes numeric and already encoded placeholders without treating ordinary hashes as entities', () => {
    assert.equal(placeholderCoverageWarnings('A #123; ﬂ°amp¶ß', 'mono').length, 4);
    assert.deepEqual(placeholderCoverageWarnings('A #123 and #abc', 'mono'), []);
  });
});
