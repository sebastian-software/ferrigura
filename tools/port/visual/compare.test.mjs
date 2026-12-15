import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { promisify } from 'node:util';
import { chromium } from 'playwright';

const run = promisify(execFile);
const compare = fileURLToPath(new URL('./compare.mjs', import.meta.url));

test('compares exact raster pixels and sizes and opens the offline report', async (t) => {
  const temp = await mkdtemp(join(tmpdir(), 'ferrigura-visual-'));
  t.after(() => rm(temp, { recursive: true, force: true }));
  const before = join(temp, 'before');
  const after = join(temp, 'after');
  const output = join(temp, 'output');
  await Promise.all([mkdir(before), mkdir(after)]);

  function svg(fill, width = 10, limit = width) {
    return `<svg xmlns="http://www.w3.org/2000/svg" width="100%" style="max-width:${limit}px" viewBox="0 0 ${width} 10"><rect width="1" height="1" fill="${fill}"/></svg>`;
  }

  await Promise.all([
    writeFile(join(before, 'responsive-light.svg'), svg('transparent')),
    writeFile(join(after, 'responsive-light.svg'), svg('transparent', 10, 5)),
    writeFile(join(before, 'color-dark.svg'), svg('#102030')),
    writeFile(join(after, 'color-dark.svg'), svg('#102031')),
    writeFile(join(before, 'same-light.svg'), svg('red')),
    writeFile(join(after, 'same-light.svg'), svg('red')),
    writeFile(join(before, 'size-light.svg'), svg('red')),
    writeFile(join(after, 'size-light.svg'), svg('red', 11)),
  ]);
  await run(process.execPath, [compare, before, after, output]);
  const summary = JSON.parse(await readFile(join(output, 'summary.json'), 'utf8'));
  assert.equal(summary.changed, 86);
  assert.equal(summary.total, 410);
  assert.deepEqual(
    summary.comparisons.map(({ name, changed, total }) => [name, changed, total]),
    [
      ['color-dark', 1, 100],
      ['responsive-light', 75, 100],
      ['same-light', 0, 100],
      ['size-light', 10, 110],
    ]
  );
  assert.equal(summary.comparisons[3].baseline.width, 10);
  assert.equal(summary.comparisons[3].candidate.width, 11);

  const browser = await chromium.launch();
  try {
    const page = await browser.newPage({ offline: true });
    await page.goto(pathToFileURL(join(output, 'index.html')).href);
    const section = page.locator('details').first();
    await section.locator('input').fill('25');
    const frame = section.locator('.frame');
    assert.equal(await frame.evaluate((el) => el.style.getPropertyValue('--split')), '25%');
    await section.locator('select').selectOption('diff');
    assert.equal(await frame.getAttribute('data-mode'), 'diff');
    assert.equal(await section.locator('input').isVisible(), false);
    await section.locator('img.diff').evaluate((img) => img.decode());
  } finally {
    await browser.close();
  }

  await rm(join(after, 'size-light.svg'));
  await assert.rejects(run(process.execPath, [compare, before, after, output]), {
    message: /Missing candidate SVG: size-light.svg/,
  });
});
