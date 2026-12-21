/* eslint-disable security/detect-non-literal-fs-filename -- Vite and axe paths are package-owned; pages come from the site route list. */
import assert from 'node:assert/strict';
import { mkdir, readFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { preview } from 'vite';

import { expectedPages, pagePath } from './site-pages.mjs';

const homepageRoot = fileURLToPath(new URL('..', import.meta.url));
const require = createRequire(import.meta.url);
const axeSource = await readFile(require.resolve('axe-core/axe.min.js'), 'utf8');
const requestedPort = Number(process.env.FERRIGURA_PREVIEW_PORT ?? 0);
assert(
  Number.isInteger(requestedPort) && requestedPort >= 0 && requestedPort <= 65_535,
  'FERRIGURA_PREVIEW_PORT must be a valid TCP port'
);
const selectors = {
  nav: '.mono-header nav',
  // The header's own menu; documentation pages hand narrow screens to their drawer instead.
  headerMenu: '.mono-header .mono-menu-button',
  menu: 'button[aria-label="Toggle menu"]',
  search: 'button[aria-label="Search"]',
};

let browser;
let previewServer;
try {
  previewServer = await preview({
    configFile: false,
    root: homepageRoot,
    logLevel: 'silent',
    base: '/',
    build: { outDir: 'build/client' },
    preview: {
      host: '127.0.0.1',
      port: requestedPort,
      strictPort: requestedPort !== 0,
    },
  });
  const address = previewServer.httpServer.address();
  assert(
    address && typeof address !== 'string',
    'Vite preview did not expose a listening TCP address'
  );
  const origin = `http://127.0.0.1:${address.port}`;
  browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ colorScheme: 'light' });
  const runtimeErrors = [];
  page.on('pageerror', (error) => runtimeErrors.push(error.message));
  for (const pageFile of expectedPages) {
    for (const viewport of [
      { name: 'phone-small', width: 320, height: 760 },
      { name: 'phone-compact', width: 375, height: 812 },
      { name: 'phone', width: 390, height: 844 },
      { name: 'phone-wide', width: 640, height: 900 },
      { name: 'tablet', width: 768, height: 1024 },
      { name: 'landscape', width: 844, height: 390 },
      { name: 'tablet-wide', width: 1024, height: 900 },
      { name: 'desktop', width: 1440, height: 900 },
    ]) {
      await verifyViewport({ page, pageFile, viewport, origin });
    }
  }

  await verifyExample(page, origin);
  await verifyHierarchyComparison(page);
  await verifyMagazine(page);
  await verifyRenderersPage(page, origin);
  await verifyLayouts(page, origin);
  await verifyNavigation(page, origin);
  await verifyHeaderMenu(page, origin);
  await verifySearch(page, origin);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.goto(new URL('/', origin).href, { waitUntil: 'load' });
  const motion = await page
    .locator('.mono, .mono *')
    .evaluateAll((elements) =>
      elements
        .map((element) => getComputedStyle(element).animationDuration)
        .filter((value) => value !== '0s')
    );
  assert.deepEqual(motion, [], 'Reduced motion still animates the page');
  assert.deepEqual(runtimeErrors, [], 'The site raised browser runtime errors');
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await capture(page, origin);
  console.log(
    'Verified all pages at eight widths, the opening, diagram choices and files, ELK/TALA comparisons, both menus, search, focus return, reduced motion and runtime errors.'
  );
} finally {
  await browser?.close();
  await previewServer?.close();
}

async function verifyOverview(page, choice, example) {
  for (const width of [375, 1440]) {
    await page.setViewportSize({ width, height: 900 });
    await choice.getByRole('button', { name: 'Overview' }).click();
    const grid = example.locator('.fgr-overview');
    assert.equal(await grid.getByRole('button').count(), 10);
    assert(await grid.evaluate((element) => element.scrollWidth <= element.clientWidth));
    for (const image of await grid.locator('img').all()) {
      await image.scrollIntoViewIfNeeded();
      await image.evaluate((element) => element.decode());
    }
    await grid.getByRole('button', { name: 'Sequence' }).click();
    await example
      .locator('svg[id="homepage-sequence"] .frame-wash')
      .first()
      .waitFor({ state: 'attached' });
    await verifySourceColors(example, 'Sequence');
  }
}

async function verifyExample(page, origin) {
  await page.goto(new URL('/', origin).href, { waitUntil: 'load' });
  const example = page.locator('#example');
  const choice = example.getByRole('group', { name: 'Diagram type', exact: true });
  await verifyOverview(page, choice, example);
  for (const [id, label] of [
    ['class', 'Class'],
    ['gantt', 'Gantt'],
    ['pie', 'Pie'],
    ['quadrant', 'Quadrant'],
    ['sequence', 'Sequence'],
    ['er', 'Entity relationship'],
    ['state', 'State'],
    ['mindmap', 'Mindmap'],
    ['xychart', 'XY chart'],
    ['flowchart', 'Flowchart'],
  ]) {
    await choice.getByRole('button', { name: label, exact: true }).click();
    await example.locator(`svg[id="homepage-${id}"]`).waitFor();
    assert.equal(
      await choice.getByRole('button', { name: label, exact: true }).getAttribute('aria-pressed'),
      'true',
      `The ${label} choice is not pressed`
    );
    assert((await example.locator('svg text').count()) > 0, 'Diagram labels must remain SVG text');
    assert.equal(await example.locator('foreignObject').count(), 0);
    await verifySourceColors(example, label);
    const file = await example
      .getByRole('link', { name: 'Open the SVG file' })
      .getAttribute('href');
    const response = await page.request.get(new URL(file, origin).href);
    const body = await response.text();
    assert(
      response.ok() && body.includes(`id="homepage-${id}"`),
      `The ${label} file link does not lead to its SVG`
    );
  }
}
async function verifySourceColors(example, label) {
  const colors = await example
    .locator('.fgr-source span[style]')
    .evaluateAll((spans) => new Set(spans.map((span) => getComputedStyle(span).color)).size);
  assert(colors > 1, `Missing syntax colors for ${label}`);
}
async function verifyHierarchyComparison(page) {
  const section = page.locator('#compare');
  const compareChoice = section.getByRole('group', { name: 'Compare with', exact: true });
  // The current Mermaid release leads the choice and is the one compared first.
  const first = compareChoice.getByRole('button').first();
  assert.equal(await first.textContent(), 'Mermaid 13');
  assert.equal(await first.getAttribute('aria-pressed'), 'true');
  for (const [id, label] of [
    ['mermaid12', 'Mermaid 12'],
    ['pele', 'Pele'],
    ['beautiful-mermaid', 'beautiful-mermaid'],
    ['mmdr', 'mmdr'],
    ['mermaid13', 'Mermaid 13'],
  ]) {
    await compareChoice.getByRole('button', { name: label, exact: true }).click();
    const img = section.locator(`img[src="/renderer-comparison/hierarchy-decision-${id}.svg"]`);
    await img.waitFor();
    await img.evaluate((image) => image.decode());
  }
}

async function verifyRenderersPage(page, origin) {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto(new URL('/comparisons/renderers/', origin).href, { waitUntil: 'load' });
  await page
    .getByRole('heading', { name: 'Visual comparison (10 types)', level: 1, exact: true })
    .waitFor();
  assert.equal(await page.locator('.fgr-renderer-section').count(), 10);
  assert.equal(await page.locator('.fgr-renderer-unsupported').count(), 4);
  const firstImg = page.locator('.fgr-renderer-paper img').first();
  await firstImg.evaluate((image) => image.decode());
  await page
    .getByRole('group', { name: 'Comparison view', exact: true })
    .getByRole('button', { name: 'Side by side', exact: true })
    .click();
  await page.locator('.fgr-compare-drawing').first().waitFor();
}

async function verifyMagazine(page) {
  await verifyHero(page);
  const views = page.getByRole('group', { name: 'Diagram view' });
  for (const name of ['Source', 'SVG', 'Both']) {
    await views.getByRole('button', { name, exact: true }).click();
    assert.equal(await page.locator('#example .fgr-drawing').count(), name === 'Source' ? 0 : 1);
    assert.equal(await page.locator('#example .fgr-source').count(), name === 'SVG' ? 0 : 1);
  }
  // The install command stands in the opening and again at the end.
  for (const where of ['.fgr-hero-install', '#install']) {
    await page.locator(where).getByRole('button', { name: 'CLI' }).click();
    assert.equal(
      await page.locator(`${where} .mono-command code`).textContent(),
      'cargo install --locked ferrigura-cli'
    );
    assert.equal(
      await page.locator(where).getByRole('button', { name: 'Copy command' }).count(),
      1
    );
  }
}

/** The opening shows real output above the fold, at one readable scale, and each fact leads to the section that proves it. */
async function verifyHero(page) {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.evaluate(() => globalThis.scrollTo({ top: 0, behavior: 'instant' }));
  assert.equal(await page.locator('.fgr-hero h1').count(), 1);
  const drawings = page.locator('.fgr-hero-figure img');
  assert.deepEqual(
    await drawings.evaluateAll((images) => images.map((image) => image.getAttribute('src'))),
    [
      '/renderer-comparison/delivery-cycle-mermaid13.svg',
      '/renderer-comparison/delivery-cycle-ferrigura.svg',
    ]
  );
  for (const drawing of await drawings.all()) {
    await drawing.evaluate((image) => image.decode());
    const box = await drawing.boundingBox();
    assert(box && box.y + box.height <= 900, 'The opening drawings fall below the first screen');
  }
  await verifyHeroScale(page, drawings);
  const facts = await page
    .locator('.fgr-facts a')
    .evaluateAll((links) => links.map((link) => link.getAttribute('href')));
  assert.equal(facts.length, 4);
  for (const href of facts)
    assert.equal(await page.locator(href).count(), 1, `${href} leads nowhere`);
  const photo = page.locator('.fgr-close-photo');
  await photo.evaluate(async (image) => {
    image.loading = 'eager';
    await image.decode();
  });
}

/**
 * Both opening drawings share one scale, never above 1:1, and large enough to read: at least
 * 0.9 on a wide screen and 0.65 on a phone, where Mermaid's strip may scroll inside its sheet.
 */
async function verifyHeroScale(page, drawings) {
  for (const [width, least] of [
    [1440, 0.9],
    [390, 0.65],
  ]) {
    await page.setViewportSize({ width, height: 900 });
    const scales = await drawings.evaluateAll((images) =>
      images.map(
        (image) => image.getBoundingClientRect().width / Number(image.getAttribute('width'))
      )
    );
    assert(
      Math.max(...scales) - Math.min(...scales) < 0.005,
      `The opening drawings differ in scale at ${width} px: ${scales.join(', ')}`
    );
    assert(
      scales[0] >= least && scales[0] <= 1,
      `The opening drawings are drawn at ${scales[0].toFixed(2)} at ${width} px`
    );
  }
  await page.setViewportSize({ width: 1440, height: 900 });
}

async function checkCycle(page) {
  const cycle = page.locator('.fgr-cycle').first();
  const pictures = cycle.locator('img');
  assert.equal(await pictures.count(), 6);
  for (const picture of await pictures.all()) {
    await picture.scrollIntoViewIfNeeded();
    await picture.evaluate((image) => image.decode());
  }
  const size = cycle.getByRole('checkbox');
  const width = () => pictures.first().evaluate((image) => image.getBoundingClientRect().width);
  assert((await width()) < 390);
  await size.check();
  assert((await width()) > 390);
  await size.uncheck();
  assert.equal(
    await pictures.last().getAttribute('src'),
    '/renderer-comparison/delivery-cycle-ferrigura.svg'
  );
}

async function openLayouts(page, origin) {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(new URL('/comparisons/feedback-loops/', origin).href, { waitUntil: 'load' });
  await checkCycle(page);
  await page.goto(new URL('/', origin).href, { waitUntil: 'load' });
  const homeComparison = page.locator('#layout-engines');
  const pictures = homeComparison.locator('img');
  assert.equal(await pictures.count(), 2);
  for (const picture of await pictures.all()) {
    await picture.scrollIntoViewIfNeeded();
    await picture.evaluate((image) => image.decode());
  }
  await homeComparison.getByRole('link', { name: 'ELK and TALA compared' }).click();
  await page.waitForURL('**/comparisons/elk-and-tala/');
}

async function verifyLayouts(page, origin) {
  await openLayouts(page, origin);
  const drawings = page.locator('.fgr-layout-drawing');
  await drawings.first().waitFor();
  assert.equal(await drawings.count(), 18, 'Nine examples must each have two SVGs');
  for (const drawing of await drawings.all()) {
    await drawing.scrollIntoViewIfNeeded();
    await drawing.evaluate((image) => image.decode());
    assert((await drawing.evaluate((image) => image.naturalWidth)) > 0, 'An SVG is missing');
  }
  assert.deepEqual(
    await page
      .getByRole('img', { name: /TALA in Rust/ })
      .evaluateAll((images) => images.map((image) => image.getAttribute('src')).sort()),
    [
      '/layout-comparison/delivery-cycle-tala.svg',
      '/layout-comparison/library-architecture-tala.svg',
      '/layout-comparison/native-boundary-tala.svg',
      '/layout-comparison/native-loop-tala.svg',
      '/layout-comparison/native-parallel-tala.svg',
      '/layout-comparison/observatory-services-tala.svg',
      '/layout-comparison/publishing-flow-tala.svg',
      '/layout-comparison/service-mesh-tala.svg',
      '/layout-comparison/workshop-edges-tala.svg',
    ]
  );
  await verifyLayoutSource(page, origin);
}

async function verifyLayoutSource(page, origin) {
  const first = page.locator('.fgr-layout-pair').first();
  await first.locator('summary').focus();
  await page.keyboard.press('Enter');
  const source = first.getByRole('link', { name: 'Open the Mermaid source file' });
  await source.waitFor();
  const response = await page.request.get(new URL(await source.getAttribute('href'), origin).href);
  assert(response.ok(), 'Mermaid input is not available');
  const text = await response.text();
  assert(text.startsWith('flowchart'), 'The file must contain the original Mermaid input');
}

/** Below 961px the homepage folds its links into the header menu, which Escape closes. */
async function verifyHeaderMenu(page, origin) {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(new URL('/', origin).href, { waitUntil: 'load' });
  const button = page.locator(selectors.headerMenu);
  await button.click();
  const link = page.locator('.mono-menu').getByRole('link', { name: 'Diagram types', exact: true });
  await link.waitFor();
  const bounds = await link.boundingBox();
  assert(
    bounds && bounds.x >= 0 && bounds.x + bounds.width <= 390,
    'Menu link leaves the viewport'
  );
  await page.keyboard.press('Escape');
  await link.waitFor({ state: 'hidden' });
  assert(
    await button.evaluate((element) => element === document.activeElement),
    'Header menu focus was not restored'
  );
}
async function verifyNavigation(page, origin) {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(new URL('/guide/getting-started/', origin).href, { waitUntil: 'load' });
  await page.getByRole('heading', { name: 'Getting started', level: 1, exact: true }).waitFor();
  const menu = page.locator(selectors.menu);
  await focusMenuByKeyboard(page, menu);
  await page.keyboard.press('Enter');
  await page.getByRole('dialog').waitFor();
  await page.keyboard.press('Escape');
  await page.getByRole('dialog').waitFor({ state: 'detached' });
  assert(
    await menu.evaluate((element) => element === document.activeElement),
    'Menu focus was not restored'
  );
  await page.keyboard.press('Enter');
  await page
    .getByRole('dialog')
    .getByRole('link', { name: 'Getting started', exact: true })
    .click();
  await page.waitForURL((url) => url.pathname.startsWith('/guide/getting-started'));
  await page.getByRole('dialog').waitFor({ state: 'detached' });
  await verifyLandscape(page, origin);
}
async function focusMenuByKeyboard(page, menu) {
  let reached = false;
  for (let i = 0; i < 40; i++) {
    await page.keyboard.press('Tab');
    if (await menu.evaluate((element) => element === document.activeElement)) {
      reached = true;
      break;
    }
  }
  assert(reached, 'Keyboard navigation does not reach the menu');
}
async function verifyLandscape(page, origin) {
  await page.setViewportSize({ width: 844, height: 390 });
  await page.goto(new URL('/reference/rust/', origin).href, { waitUntil: 'load' });
  const table = page
    .locator('div[role="region"][tabindex="0"]')
    .filter({ has: page.locator('table') })
    .first();
  await table.focus();
  assert(
    await table.evaluate((element) => element === document.activeElement),
    'Markdown tables are not keyboard focusable'
  );
  await page.locator(selectors.menu).focus();
  await page.keyboard.press('Enter');
  const lastLink = page.getByRole('dialog').getByRole('link').last();
  await lastLink.focus();
  const bounds = await lastLink.boundingBox();
  assert(
    bounds && bounds.y >= 0 && bounds.y + bounds.height <= 390,
    'Landscape menu link leaves the viewport'
  );
  await page.keyboard.press('Escape');
}
async function verifySearch(page, origin) {
  for (const width of [320, 1440]) {
    await page.setViewportSize({ width, height: 900 });
    // Search lives in the documentation header; the homepage keeps its own links.
    await page.goto(new URL('/guide/getting-started/', origin).href, { waitUntil: 'load' });
    const search = page.locator(selectors.search);
    await search
      .locator('kbd')
      .first()
      .evaluate((element) => {
        element.textContent = 'Ctrl';
      });
    await search.hover();
    const hint = await search.locator('span[aria-hidden="true"]').boundingBox();
    assert(hint && hint.x >= 0 && hint.x + hint.width <= width, 'Search hint leaves the viewport');
    await search.click();
    const dialog = page.getByRole('dialog');
    await dialog.locator('input').fill('supplying local fonts');
    await dialog.locator('a[href*="/reference/rust"]').first().waitFor();
    await page.keyboard.press('Escape');
    await dialog.waitFor({ state: 'detached' });
    assert(
      await search.evaluate((element) => element === document.activeElement),
      'Search focus was not restored'
    );
  }
}
async function capture(page, origin) {
  await mkdir(join(tmpdir(), 'ferrigura-review'), { recursive: true });
  for (const [path, label] of [
    ['/', 'home'],
    ['/guide/getting-started/', 'guide'],
    ['/reference/rust/', 'reference'],
    ['/diagrams/overview/', 'evidence'],
  ]) {
    for (const width of [390, 1440]) {
      await page.setViewportSize({ width, height: 1000 });
      await page.goto(new URL(path, origin).href, { waitUntil: 'load' });
      await page.screenshot({
        path: join(tmpdir(), `ferrigura-review/${label}-${width}.png`),
        fullPage: true,
      });
    }
  }
}

async function verifyViewport({ page, pageFile, viewport, origin }) {
  await page.setViewportSize({ width: viewport.width, height: viewport.height });
  await page.goto(new URL(pagePath(pageFile), origin).href, { waitUntil: 'load' });
  const layout = await page.evaluate(() => ({
    width: globalThis.document.documentElement.clientWidth,
    pageWidth: Math.max(
      globalThis.document.documentElement.scrollWidth,
      globalThis.document.body.scrollWidth
    ),
  }));
  assert(
    layout.pageWidth <= layout.width + 1,
    `${pageFile} has horizontal page overflow at ${viewport.name} width ${viewport.width}px: ${layout.pageWidth}px`
  );

  await verifyHeader(page, pageFile, viewport);
  if (
    [
      'index.html',
      'guide/getting-started/index.html',
      'reference/rust/index.html',
      'diagrams/overview/index.html',
    ].includes(pageFile)
  )
    await verifyAccessibility(page, pageFile, viewport);
  console.log(`Verified ${pageFile} at ${viewport.name} (${viewport.width}px).`);
}
/** Links on desktop; below 961px the homepage's header menu or the documentation drawer. */
async function verifyHeader(page, pageFile, viewport) {
  const home = pageFile === 'index.html';
  const navVisible = await page.locator(selectors.nav).isVisible();
  const headerMenuVisible = await page.locator(selectors.headerMenu).isVisible();
  const drawerVisible = home ? false : await page.locator(selectors.menu).isVisible();
  if (!home) {
    assert(
      await page.locator(selectors.search).isVisible(),
      'Documentation pages should keep search visible at each checked viewport'
    );
  }
  // Documentation pages fold the header's links into Ardo's menu where Ardo's
  // sidebar folds away.
  if (viewport.width >= (home ? 961 : 1024)) {
    assert(navVisible, `${pageFile} hides the header links at ${viewport.name} width`);
    assert(!headerMenuVisible, `${pageFile} shows the header menu at ${viewport.name} width`);
    // The documentation drawer stands in for the sidebar until the sidebar fits.
    if (viewport.name === 'desktop')
      assert(!drawerVisible, `${pageFile} shows the documentation drawer on desktop`);
  } else {
    assert(!navVisible, `${pageFile} shows the header links at ${viewport.name} width`);
    assert(
      home ? headerMenuVisible : drawerVisible && !headerMenuVisible,
      `${pageFile} shows the wrong menu at ${viewport.name} width`
    );
  }
}
async function verifyAccessibility(page, pageFile, viewport) {
  await page.addScriptTag({ content: axeSource });
  const results = await page.evaluate(async () =>
    globalThis.axe.run(globalThis.document, {
      runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'] },
    })
  );
  if (results.violations.length === 0) return;
  const details = results.violations
    .map((violation) => {
      const targets = violation.nodes
        .map((node) => `  ${node.target.join(', ')}: ${node.failureSummary}`)
        .join('\n');
      return `${violation.id} (${violation.impact}): ${violation.help}\n${targets}`;
    })
    .join('\n');
  throw new Error(`Accessibility violations on ${pageFile} at ${viewport.name} width:\n${details}`);
}
