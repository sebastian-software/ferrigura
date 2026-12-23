/* eslint-disable security/detect-non-literal-fs-filename -- Every page comes from the repository-owned route manifest. */
// Checks the prerendered site after `ardo build`: every page wears the
// Monografie header and footer, documentation reads in the Monografie reading
// layout and nothing renders or bundles the retired Ferra theme,
// the homepage carries the release, its drawings and
// the figures of the coverage table and of the origin record, and the only local stylesheet stays
// scoped to the homepage's specimens.
import assert from 'node:assert/strict';
import { readdir, readFile } from 'node:fs/promises';
import { join } from 'node:path';

import { expectedPages } from './site-pages.mjs';

/** A selector list split at its top-level commas, so `:is(a, b)` stays whole. */
function selectorList(prelude) {
  const selectors = [''];
  let depth = 0;
  for (const char of prelude) {
    if (char === '(') depth += 1;
    if (char === ')') depth -= 1;
    if (char === ',' && depth === 0) selectors.push('');
    else selectors[selectors.length - 1] += char;
  }
  return selectors.map((selector) => selector.trim());
}

// Shared presentation lives in ferramenta-family. The one exception is the
// homepage's own specimens: every rule there names an `fgr-` class, so nothing
// reusable or global can grow in homepage/app.
const specimenStyles = join('components', 'homepage-specimens.css');
const appFiles = await readdir(new URL('../app/', import.meta.url), { recursive: true });
for (const file of appFiles.filter((name) => name.endsWith('.css'))) {
  assert.equal(file, specimenStyles, `Use the shared theme instead of homepage/app/${file}`);
  const css = await readFile(new URL(`../app/${file}`, import.meta.url), 'utf8');
  const unscoped = css
    .replaceAll(/\/\*[\s\S]*?\*\//g, '')
    .split('{')
    .slice(0, -1)
    .map((chunk) =>
      chunk.slice(Math.max(chunk.lastIndexOf('}'), chunk.lastIndexOf(';')) + 1).trim()
    )
    .filter((prelude) => !prelude.startsWith('@'))
    .flatMap((prelude) => selectorList(prelude))
    .filter((selector) => !/\.fgr-/.test(selector));
  assert.deepEqual(unscoped, [], `${file}: scope these selectors to an fgr- class`);
}

const output = new URL('../build/client/', import.meta.url);
const readJson = async (path) => JSON.parse(await readFile(new URL(path, import.meta.url), 'utf8'));
const site = await readJson('../app/data/site.json');
const coverage = await readJson('../app/data/coverage.json');
const benchmark = await readJson('../app/data/benchmark.json');
const origin = await readJson('../app/data/origin.json');
const samples = await readJson('../app/data/diagram-samples.json');
const grouped = (value) => value.toLocaleString('en-US');

for (const page of expectedPages) {
  const source = await readFile(new URL(page, output), 'utf8');
  const html = source.replaceAll(/<!--[\s\S]*?-->/g, '');
  assert.equal([...html.matchAll(/<h1\b/g)].length, 1, `${page} needs exactly one h1`);
  assert.equal(
    [...html.matchAll(/<main\b|role="main"/g)].length,
    1,
    `${page} needs exactly one main landmark`
  );
  // Every page wears the Monografie header and footer, never Ardo's or the Ferra ones.
  const fragments = ['class="mono-header"', 'class="mono-footer"', 'rel="icon"'];
  if (page !== 'index.html')
    fragments.push(
      'class="mono mono-docs fgr-docs"',
      'class="ardo-sidebar-tabs ',
      'class="ardo-sidebar-tabs ',
      'class="ardo-sidebar ',
      'class="mono-prose"',
      'aria-label="Toggle menu"'
    );
  const absent = fragments.filter((fragment) => !html.includes(fragment));
  const stray = ['class="ardo-header', 'class="ardo-footer'].filter((fragment) =>
    html.includes(fragment)
  );
  assert.deepEqual([absent, stray], [[], []], `${page}: missing or unexpected shell parts`);
  assert.deepEqual(retiredFerraClasses(html), [], `${page} renders Ferra classes`);
  // Only the CLI help is literal output. Diagram sources need tokens even under details.
  for (const [block] of html.matchAll(/<pre\b[^>]*>[\s\S]*?<\/pre>/gu)) {
    if (page === 'reference/cli/index.html' && block.includes('class="language-text"')) continue;
    assert.match(
      block,
      /<span [^>]*(?:color:|--shiki-light:)/u,
      `${page} contains code without syntax highlighting`
    );
  }
  if (page === 'index.html') {
    verifyHomepage(html);
    continue;
  }
  const blocks = [...html.matchAll(/<pre\b[^>]*>/g)];
  assert(
    blocks.every(([tag]) => tag.includes('tabindex="0"')),
    `${page} has a code block without keyboard scrolling`
  );
  const tables = [...html.matchAll(/<table\b/g)];
  const regions = [
    ...html.matchAll(/<div\s[^>]*role="region"[^>]*tabindex="0"[^>]*>[\s\S]*?<table\b/g),
  ];
  assert.equal(
    regions.length,
    tables.length,
    `${page} has a table without a keyboard-scrollable region`
  );
}

function verifyHomepage(html) {
  const required = [
    `v${site.version}`,
    'data-product="ferrigura"',
    'Mermaid diagrams. No browser required.',
    // The drawings that stand on the page before any choice is made.
    'id="homepage-release"',
    'id="homepage-flowchart"',
    'id="homepage-sequence"',
    'id="homepage-xychart"',
    'src="/renderer-comparison/hierarchy-pipeline-ferrigura.svg"',
    'id="homepage-scheme-light"',
    'id="homepage-scheme-dark"',
    // Today's figures, recomputed from the coverage table and the snapshot manifest.
    `${coverage.types.length}</em>`,
    `<dd class="mono-figure">${grouped(coverage.parsed)}</dd>`,
    `<dd class="mono-figure">${grouped(coverage.specs)}</dd>`,
    `<dd class="mono-figure">${grouped(coverage.pinned)}</dd>`,
    ...coverage.types.map((row) => `${grouped(row.parsed)} inputs`),
    // The render times of docs/comparisons/README.md, with every competitor and the method.
    `${benchmark.median.ferrigura} ms`,
    ...[benchmark.median, benchmark.p90, ...benchmark.types].flatMap((row) =>
      [row.ferrigura, row.pele, row.mermaid].map(
        (value) => `<td class="mono-num">${value.toFixed(2)}</td>`
      )
    ),
    `${(benchmark.median.mermaid / benchmark.median.ferrigura).toFixed(2)}×`,
    `${(benchmark.median.pele / benchmark.median.ferrigura).toFixed(2)}×`,
    benchmark.machine,
    // Upstream, by name and with its authors, and the licenses of the ported engines.
    'https://github.com/mermaid-js/mermaid',
    'Knut Sveidqvist',
    'EPL-2.0',
    'MPL-2.0',
    // The origin record, set apart from today's checks.
    'Where it started',
    'What is checked today',
    `<dd class="mono-figure">${grouped(origin.agreed)}</dd>`,
    `Of ${grouped(origin.compared)} comparable drawings`,
    `<dd class="mono-figure">${grouped(origin.notCompared)}</dd>`,
    // The published anchors.
    ...[
      'overview',
      'example',
      'performance',
      'architecture',
      'types',
      'visual-hierarchy',
      'layout-engines',
      'text',
      'schemes',
      'checked',
      'alternatives',
      'runtimes',
      'family',
      'start',
    ].map((id) => `id="${id}"`),
  ];
  // The homepage alone wears the dark Foundry surface; the documentation stays on light paper.
  assert(/class="mono \w+ fgr-site"/.test(html), 'The homepage lost its Foundry surface');
  const missing = required.filter((fragment) => !html.includes(fragment));
  assert.deepEqual(missing, [], 'The homepage is missing these fragments');
  // The match with Mermaid is a record of the origin, set out after its heading,
  // never a figure of the hero or of today's checks.
  const started = html.indexOf('Where it started');
  const today = html.indexOf('What is checked today');
  const pixels = [...html.matchAll(/within [\d.]+ pixels/g)].map((match) => match.index);
  assert(pixels.length > 0, 'The homepage lost its origin record');
  assert(
    pixels.every((index) => index > started && index < today),
    'The homepage presents pixel agreement with Mermaid outside its origin record'
  );
  // Installing comes before the light closing band with the family and the workshop.
  assert(
    html.indexOf('id="install"') < html.indexOf('id="family"'),
    'The closing band must follow the installation'
  );
  assert.doesNotMatch(html, /<foreignObject\b/, 'Homepage drawings must keep their labels as text');
}

// The Ferra theme is retired: no bundled stylesheet and no import of the site
// may bring it back. Only the Monografie entry's identity classes keep the name.
for (const file of await readdir(new URL('assets/', output), { recursive: true })) {
  if (!file.endsWith('.css')) continue;
  const css = await readFile(new URL(`assets/${file}`, output), 'utf8');
  const ferra = [...new Set(retiredFerra([...css.matchAll(/\.(ferra-[\w-]+)/g)].map((m) => m[1])))];
  assert.deepEqual(ferra, [], `assets/${file} bundles Ferra styles`);
}
for (const file of appFiles.filter((name) => /\.(?:tsx?|mdx|css)$/.test(name))) {
  const source = await readFile(new URL(`../app/${file}`, import.meta.url), 'utf8');
  assert.doesNotMatch(
    source,
    /ferramenta-family\/(?:ferra(?:-ardo)?\.css|ferra)['"]/,
    `homepage/app/${file} imports the Ferra entry or its stylesheets`
  );
}

/** The ferra- names a page may keep: the Monografie entry's identity classes. */
function retiredFerra(names) {
  const kept = new Set(['ferra-mark', 'ferra-instrument', 'ferra-workshop-logo']);
  return names.filter((name) => name.startsWith('ferra-') && !kept.has(name));
}

/** Every ferra- class a page renders outside the kept identity classes. */
function retiredFerraClasses(html) {
  return retiredFerra(
    [...html.matchAll(/\sclass="([^"]*)"/g)].flatMap((match) => match[1].split(/\s+/))
  );
}

console.log(
  `Verified the Monografie shell on all ${expectedPages.length} pages and the homepage's drawings from Ferrigura (${samples.renderedWith.ferrigura}).`
);
