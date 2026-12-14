/* eslint-disable security/detect-non-literal-fs-filename -- All inputs are named repository fixtures or packages installed in an isolated directory. */
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { chromium } from 'playwright';

import { installPublished } from './published-output.mjs';

const assets = new URL('../public/renderer-comparison/', import.meta.url);
const versions = { mermaid: '12.4.1', pele: '1.13.0' };
const platform = `${process.platform}-${process.arch}`;

async function mermaidSvg(browser, script, { source, id }) {
  const page = await browser.newPage({ viewport: { width: 1200, height: 900 } });
  try {
    await page.addScriptTag({ path: script });
    return await page.evaluate(
      async ([text, key]) => {
        globalThis.mermaid.initialize({
          startOnLoad: false,
          deterministicIds: true,
          deterministicIDSeed: key,
        });
        const result = await globalThis.mermaid.render(key, text);
        return result.svg;
      },
      [source, id]
    );
  } finally {
    await page.close();
  }
}

export async function renderCycles(run, check) {
  const manifest = new URL('../app/data/cycles.json', import.meta.url);
  const recorded = check ? JSON.parse(await readFile(manifest, 'utf8')) : undefined;
  const exact = !check || recorded.platform === platform;
  const packages = await installPublished(exact ? versions : { pele: versions.pele }, {
    quiet: check,
  });
  let browser;
  let samples;
  try {
    if (exact) browser = await chromium.launch();
    samples = await draw({ packages, browser, run, check });
  } finally {
    await browser?.close();
    await packages.remove();
  }
  const data = { versions, platform: recorded?.platform ?? platform, samples };
  if (check) assert.deepEqual(data, recorded);
  else await writeFile(manifest, `${JSON.stringify(data, null, 2)}\n`);
}

async function draw({ packages, browser, run, check }) {
  const modules = join(packages.directory, 'node_modules');
  const pele = await import(pathToFileURL(join(modules, 'pele/dist/pele.js')).href);
  const samples = [];
  for (const [id, title] of [
    ['delivery-cycle', 'Software delivery'],
    ['learning-loop', 'Learning loop'],
  ]) {
    const file = new URL(`${id}.mmd`, assets);
    const source = await readFile(file, 'utf8');
    const ferrigura = await save({ id, check }, 'ferrigura', run(fileURLToPath(file)));
    const peleSize = await save({ id, check }, 'pele', pele.render(source).svg);
    const mermaid = await save(
      { id, check },
      'mermaid',
      browser
        ? await mermaidSvg(browser, join(modules, 'mermaid/dist/mermaid.min.js'), { source, id })
        : await readFile(new URL(`${id}-mermaid.svg`, assets), 'utf8')
    );
    samples.push({ id, title, source, sizes: { ferrigura, pele: peleSize, mermaid } });
  }
  return samples;
}

async function save({ id, check }, renderer, svg) {
  assert.match(svg, /<svg\b/);
  assert.doesNotMatch(svg, /<script\b/i);
  const file = new URL(`${id}-${renderer}.svg`, assets);
  if (check) assert.equal(await readFile(file, 'utf8'), svg, `${id} ${renderer} drawing changed`);
  else await writeFile(file, svg);
  const box = /viewBox="([^"]+)"/.exec(svg);
  assert(box);
  const [width, height] = box[1].split(' ').slice(2).map(Number);
  assert(width > 0 && height > 0);
  return { width: Math.round(width), height: Math.round(height) };
}
