/* eslint-disable security/detect-non-literal-fs-filename -- All inputs are named repository fixtures or pinned packages in a fresh temporary directory. */
// Renders ten of the gallery types, the five hierarchy examples and the two
// feedback loops across six Mermaid-syntax renderers: Ferrigura (repository
// source with TALA), Mermaid 12 (Chromium), Mermaid 13 (Node), Pele (Node),
// beautiful-mermaid (Node) and mermaid-rs-renderer / mmdr (Rust CLI).
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdir, readdir, readFile, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { format } from 'oxfmt';
import { chromium } from 'playwright';

import { compareOutput, installPublished } from './published-output.mjs';

const check = process.argv.includes('--check');
const repository = new URL('../../', import.meta.url);
const cliBinary = fileURLToPath(new URL('target/debug/ferrigura', repository));
const assets = new URL('../public/renderer-comparison/', import.meta.url);
const manifestPath = new URL('../app/data/renderer-comparison.json', import.meta.url);
const samplesPath = new URL('../app/data/diagram-samples.json', import.meta.url);
const platform = `${process.platform}-${process.arch}`;

const versions = {
  mermaid12: '12.4.1',
  mermaid13: '13.0.0',
  pele: '1.13.0',
  'beautiful-mermaid': '1.1.3',
  mmdr: '0.3.1',
};

const cycleInputs = [
  {
    id: 'delivery-cycle',
    label: 'Software delivery',
    description:
      'A six-step software delivery loop where failed tests and production issues both return to planning.',
  },
  {
    id: 'learning-loop',
    label: 'Learning loop',
    description:
      'An eight-step learning loop with a shortcut from Adapt back to Observe alongside the full cycle.',
  },
];

const renderers = [
  {
    id: 'ferrigura',
    name: 'Ferrigura',
    shortName: 'Ferrigura',
    version: 'repository source',
    runtime: 'Rust (ELK + TALA, embedded fonts)',
  },
  {
    id: 'mermaid12',
    name: `Mermaid ${versions.mermaid12}`,
    shortName: 'Mermaid 12',
    version: versions.mermaid12,
    runtime: 'TypeScript in Chromium (ELK, HTML labels)',
  },
  {
    id: 'mermaid13',
    name: `Mermaid ${versions.mermaid13}`,
    shortName: 'Mermaid 13',
    version: versions.mermaid13,
    runtime: 'TypeScript in Node.js (DOM-free rewrite)',
  },
  {
    id: 'pele',
    name: `Pele ${versions.pele}`,
    shortName: 'Pele',
    version: versions.pele,
    runtime: 'TypeScript in Node.js (Obsidian)',
  },
  {
    id: 'beautiful-mermaid',
    name: `beautiful-mermaid ${versions['beautiful-mermaid']}`,
    shortName: 'beautiful-mermaid',
    version: versions['beautiful-mermaid'],
    runtime: 'TypeScript in Node.js (Luki Labs)',
  },
  {
    id: 'mmdr',
    name: `mmdr ${versions.mmdr}`,
    shortName: 'mmdr',
    version: versions.mmdr,
    runtime: 'Rust CLI (mermaid-rs-renderer)',
  },
];

function buildFerriguraCli() {
  execFileSync('cargo', ['build', '--locked', '-q', '-p', 'ferrigura-cli', '--bin', 'ferrigura'], {
    cwd: repository,
    stdio: 'inherit',
  });
}

function renderFerrigura(key, source) {
  const output = execFileSync(
    cliBinary,
    ['--scheme', 'light', '--id', `cmp-${key}`, '--now', '1791000000000'],
    {
      cwd: repository,
      env: {
        ...process.env,
        FERRIGURA_OFFLINE: '1',
        FERRIGURA_FONT_DIR: fileURLToPath(
          new URL('crates/ferrigura-text/tests/fixtures/defaults/fonts/', repository)
        ),
      },
      input: source,
      encoding: 'utf8',
      maxBuffer: 16 * 1024 * 1024,
    }
  );
  return output.trimEnd();
}

function findMmdr() {
  const candidates = [process.env.MMDR_BIN, 'mmdr'].filter(Boolean);
  for (const candidate of candidates) {
    try {
      const version = execFileSync(candidate, ['--version'], {
        encoding: 'utf8',
        stdio: ['ignore', 'pipe', 'ignore'],
      }).trim();
      if (version === `mmdr ${versions.mmdr}`) return candidate;
    } catch {
      // Try the next candidate.
    }
  }
  return null;
}

function renderMmdr(binary, source) {
  return execFileSync(binary, ['-e', 'svg'], {
    input: source,
    encoding: 'utf8',
    maxBuffer: 16 * 1024 * 1024,
  }).trimEnd();
}

async function renderMermaid12(browser, script, { source, key }) {
  const page = await browser.newPage({ viewport: { width: 1200, height: 900 } });
  try {
    await page.evaluate(() => {
      let seed = 0x12_34_56_78;
      Math.random = () => {
        seed = (seed + 0x6d_2b_79_f5) | 0;
        let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
        t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
        return ((t ^ (t >>> 14)) >>> 0) / 4_294_967_296;
      };
      let counter = 0;
      if (globalThis.crypto && typeof globalThis.crypto.randomUUID === 'function') {
        globalThis.crypto.randomUUID = () =>
          `00000000-0000-4000-8000-${String(++counter).padStart(12, '0')}`;
      }
    });
    await page.addScriptTag({ path: script });
    return await page.evaluate(
      async ([text, id]) => {
        globalThis.mermaid.initialize({
          startOnLoad: false,
          deterministicIds: true,
          deterministicIDSeed: id,
        });
        const result = await globalThis.mermaid.render(id, text);
        // Mermaid 12 returns HTML; a standalone SVG file is XML and needs its line breaks closed.
        return result.svg.replaceAll('<br>', '<br/>');
      },
      [source, `m12-${key}`]
    );
  } finally {
    await page.close();
  }
}

async function renderMermaid13(mermaid13, { source, key }) {
  mermaid13.initialize({
    startOnLoad: false,
    deterministicIds: true,
    deterministicIDSeed: `m13-${key}`,
  });
  const result = await mermaid13.render(`m13-${key}`, source);
  return result.svg;
}

function svgDimensions(svg, label) {
  assert.match(svg, /<svg\b/, `${label} is not an SVG`);
  assert.doesNotMatch(svg, /<script\b/i, `${label} must not contain scripts`);
  assert.doesNotMatch(svg, /<br>/, `${label} has an unclosed line break and is not valid XML`);
  const box = /viewBox="([^"]+)"/.exec(svg);
  assert(box, `${label} has no viewBox`);
  const parts = box[1]
    .trim()
    .split(/[\s,]+/)
    .map(Number);
  const width = parts[2];
  const height = parts[3];
  assert(width > 0 && height > 0, `${label} has invalid viewBox ${box[1]}`);
  return {
    width: Math.round(width),
    height: Math.round(height),
  };
}

function fileKey(group, id) {
  return group === 'cycles' ? id : `${group}-${id}`;
}

const recorded = check ? JSON.parse(await readFile(manifestPath, 'utf8')) : undefined;
const exact = !check || recorded.platform === platform;
const samplesData = JSON.parse(await readFile(samplesPath, 'utf8'));

// Load the two cycle inputs before clearing the directory on write.
const cycles = await Promise.all(
  cycleInputs.map(async (entry) => ({
    ...entry,
    source: await readFile(new URL(`${entry.id}.mmd`, assets), 'utf8'),
  }))
);

// Only Mermaid 13 and Ferrigura draw these types, so they are not compared.
const onlyInMermaid13 = new Set(['json', 'yaml']);

const groups = [
  {
    name: 'gallery',
    items: samplesData.samples
      .filter(({ id }) => !onlyInMermaid13.has(id))
      .map(({ id, label, description, source }) => ({ id, label, description, source })),
  },
  {
    name: 'hierarchy',
    items: samplesData.hierarchy.samples.map(({ id, label, description, source }) => ({
      id,
      label,
      description,
      source,
    })),
  },
  {
    name: 'cycles',
    items: cycles,
  },
];

const mmdrBinary = exact ? findMmdr() : undefined;
if (!check && !mmdrBinary) {
  throw new Error(
    `mmdr ${versions.mmdr} is required for comparisons:write (set MMDR_BIN or install mermaid-rs-renderer ${versions.mmdr})`
  );
}

const npmDependencies = {
  mermaid13: `npm:mermaid@${versions.mermaid13}`,
  pele: versions.pele,
  'beautiful-mermaid': versions['beautiful-mermaid'],
  ...(exact ? { mermaid12: `npm:mermaid@${versions.mermaid12}` } : {}),
};

buildFerriguraCli();
const packages = await installPublished(npmDependencies, { quiet: check });
let browser;

function tryRenderBeautifulMermaid(beautifulMermaid, source) {
  try {
    return beautifulMermaid.renderMermaidSVG(source);
  } catch {
    return null;
  }
}

function recordSvg(expectedFiles, { base, rendererId, svg, verify }) {
  if (svg === null) return null;
  const label = `${base}-${rendererId}`;
  expectedFiles.set(`${label}.svg`, { content: svg, verify });
  return svgDimensions(svg, label);
}

async function readOrRender(file, render, shouldRender) {
  return shouldRender ? render() : readFile(new URL(file, assets), 'utf8');
}

async function renderEntry(item, groupName, context) {
  const { modules, mermaid13, pele, beautifulMermaid, browser, mmdrBinary, expectedFiles } =
    context;
  const base = fileKey(groupName, item.id);
  expectedFiles.set(`${base}.mmd`, { content: item.source, verify: 'exact' });
  const m12Script = join(modules, 'mermaid12/dist/mermaid.min.js');
  const m12Svg = await readOrRender(
    `${base}-mermaid12.svg`,
    () => renderMermaid12(browser, m12Script, { source: item.source, key: base }),
    Boolean(browser)
  );
  const m13Svg = await renderMermaid13(mermaid13, { source: item.source, key: base });
  const mmdrSvg = await readOrRender(
    `${base}-mmdr.svg`,
    () => renderMmdr(mmdrBinary, item.source),
    Boolean(mmdrBinary)
  );
  const results = {
    ferrigura: recordSvg(expectedFiles, {
      base,
      rendererId: 'ferrigura',
      svg: renderFerrigura(base, item.source),
      verify: 'numeric',
    }),
    mermaid12: recordSvg(expectedFiles, {
      base,
      rendererId: 'mermaid12',
      svg: m12Svg,
      verify: browser ? 'numeric' : 'skip',
    }),
    mermaid13: recordSvg(expectedFiles, {
      base,
      rendererId: 'mermaid13',
      svg: m13Svg,
      verify: 'numeric',
    }),
    pele: recordSvg(expectedFiles, {
      base,
      rendererId: 'pele',
      svg: pele.render(item.source).svg,
      verify: 'numeric',
    }),
    'beautiful-mermaid': recordSvg(expectedFiles, {
      base,
      rendererId: 'beautiful-mermaid',
      svg: tryRenderBeautifulMermaid(beautifulMermaid, item.source),
      verify: 'numeric',
    }),
    mmdr: recordSvg(expectedFiles, {
      base,
      rendererId: 'mmdr',
      svg: mmdrSvg,
      verify: mmdrBinary ? 'exact' : 'skip',
    }),
  };
  return {
    id: item.id,
    label: item.label,
    description: item.description,
    fileBase: base,
    source: item.source,
    results,
  };
}

async function verifyGenerated(expectedFiles, formattedCode) {
  const actualManifest = await readFile(manifestPath, 'utf8');
  compareOutput({
    actual: actualManifest,
    expected: formattedCode,
    label: 'renderer-comparison.json',
    exact,
    message: 'renderer-comparison.json drifted; run pnpm comparisons:write',
  });
  const directoryEntries = await readdir(assets);
  const committed = directoryEntries.filter(
    (name) => name.endsWith('.svg') || name.endsWith('.mmd')
  );
  assert.deepEqual(
    committed.toSorted(),
    [...expectedFiles.keys()].toSorted(),
    'renderer-comparison files drifted; run pnpm comparisons:write'
  );
  for (const [name, { content, verify }] of expectedFiles) {
    if (verify === 'skip') continue;
    const actual = await readFile(new URL(name, assets), 'utf8');
    compareOutput({
      actual,
      expected: content,
      label: name,
      exact: verify === 'exact' ? true : exact,
      message: `${name} drifted; run pnpm comparisons:write`,
    });
  }
}

try {
  const modules = join(packages.directory, 'node_modules');
  const mermaid13Module = await import(
    pathToFileURL(join(modules, 'mermaid13/dist/index.js')).href
  );
  const mermaid13 = mermaid13Module.default;
  const pele = await import(pathToFileURL(join(modules, 'pele/dist/pele.js')).href);
  const beautifulMermaid = await import(
    pathToFileURL(join(modules, 'beautiful-mermaid/dist/index.js')).href
  );
  if (exact) browser = await chromium.launch();

  const expectedFiles = new Map();
  const outputGroups = {};
  const context = {
    modules,
    mermaid13,
    pele,
    beautifulMermaid,
    browser,
    mmdrBinary,
    expectedFiles,
  };

  for (const group of groups) {
    const entries = [];
    for (const item of group.items) {
      entries.push(await renderEntry(item, group.name, context));
    }
    outputGroups[group.name] = entries;
  }

  const manifestData = {
    versions,
    platform: check ? recorded.platform : platform,
    renderers,
    ...outputGroups,
  };
  const formatted = await format('renderer-comparison.json', JSON.stringify(manifestData));
  assert.equal(formatted.errors.length, 0);

  const svgCount = [...expectedFiles.keys()].filter((name) => name.endsWith('.svg')).length;
  if (check) {
    await verifyGenerated(expectedFiles, formatted.code);
    console.log(
      `Verified ${svgCount} renderer comparison SVGs across ${renderers.length} renderers${exact ? '' : ` (${platform}, numbers within 0.01 of ${recorded.platform})`}.`
    );
  } else {
    await rm(assets, { recursive: true, force: true });
    await mkdir(assets, { recursive: true });
    for (const [name, { content }] of expectedFiles) {
      await writeFile(new URL(name, assets), content);
    }
    await writeFile(manifestPath, formatted.code);
    console.log(
      `Wrote ${svgCount} renderer comparison SVGs across ${renderers.length} renderers into public/renderer-comparison/.`
    );
  }
} finally {
  await browser?.close();
  await packages.remove();
}
