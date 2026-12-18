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
  await verifyMagazine(page);
  await verifyLayouts(page, origin);
  await verifyCompareSlider(page, origin);
  await verifySliderTouch(browser, origin);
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
    'Verified all pages at eight widths, diagram choices and files, ELK/TALA comparisons, both menus, search, focus return, reduced motion and runtime errors.'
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
async function verifyMagazine(page) {
  const sources = await page.locator('.mono-photograph').evaluateAll(async (photos) =>
    Promise.all(
      photos.map(async (photo) => {
        photo.loading = 'eager';
        await photo.decode();
        return photo.currentSrc;
      })
    )
  );
  assert.equal(sources.length, 5);
  assert.equal(new Set(sources).size, 5);
  await verifyBanner(page, sources);
  const views = page.getByRole('group', { name: 'Diagram view' });
  for (const name of ['Source', 'SVG', 'Both']) {
    await views.getByRole('button', { name, exact: true }).click();
    assert.equal(await page.locator('#example .fgr-drawing').count(), name === 'Source' ? 0 : 1);
    assert.equal(await page.locator('#example .fgr-source').count(), name === 'SVG' ? 0 : 1);
  }
  await page.locator('#install').getByRole('button', { name: 'CLI' }).click();
  assert.equal(
    await page.locator('#install .mono-command code').textContent(),
    'cargo install --locked ferrigura-cli'
  );
}

/** The opening photograph is the banner, with the heading on its left side and the figures below. */
async function verifyBanner(page, sources) {
  const opening = page.locator('.mono-banner img.mono-banner-photo');
  assert.equal(await opening.count(), 1);
  assert.equal(await opening.evaluate((image) => image.closest('a, button') === null), true);
  const banner = await opening.evaluate(async (image) => {
    await image.decode();
    return image.currentSrc;
  });
  assert(!sources.includes(banner), 'The banner repeats a chapter photograph');
  assert.equal(await page.locator('.mono-banner .mono-banner-copy h1').count(), 1);
  // Each figure under the banner leads to the chapter that proves it.
  const figures = await page
    .locator('.mono-hero-after .mono-hero-figures a')
    .evaluateAll((links) => links.map((link) => link.getAttribute('href')));
  assert.equal(figures.length, 4);
  for (const href of figures)
    assert.equal(await page.locator(`.mono-chapter${href}`).count(), 1, `${href} is no chapter`);
}

async function checkCycle(homeComparison) {
  const cycle = homeComparison.locator('.fgr-cycle');
  const pictures = cycle.locator('img');
  assert.equal(await pictures.count(), 3);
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
  await page.goto(new URL('/', origin).href, { waitUntil: 'load' });
  const homeComparison = page.locator('#layout-engines');
  await checkCycle(homeComparison);
  await homeComparison.getByRole('link', { name: 'Compare ELK and TALA' }).click();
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

/**
 * The side-by-side page: both drawings line up under the divider, and the
 * keyboard and a click move it.
 */
async function verifyCompareSlider(page, origin) {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(new URL('/comparisons/side-by-side/', origin).href, { waitUntil: 'load' });
  assert.equal(await page.locator('.fgr-side').count(), 9, 'The page needs nine figures');
  await verifyComparisonFonts(page);
  await verifyComparisonLabels(page);
  const slider = page.locator('.fgr-compare').nth(3);
  await slider.scrollIntoViewIfNeeded();
  await verifyAlignment(slider);
  const handle = slider.getByRole('slider');
  await handle.focus();
  await page.keyboard.press('ArrowLeft');
  await verifySliderFocus(slider);
  assert.equal(await handle.getAttribute('aria-valuenow'), '48', 'The arrow keys do not move it');
  assert.match(
    await handle.getAttribute('aria-label'),
    /left of the divider.*right of it/,
    'The slider must name both drawings'
  );
  await verifySliderClick(page, slider, handle);
}

async function verifySliderFocus(slider) {
  const outline = await slider
    .locator('.__rcs-handle-button')
    .evaluate((element) => getComputedStyle(element).outlineStyle);
  assert.notEqual(outline, 'none', 'Keyboard focus must be visible on the grip');
}

async function verifySliderClick(page, slider, handle) {
  const stage = await slider.locator('.fgr-compare-stage').boundingBox();
  await page.mouse.click(stage.x + stage.width * 0.2, stage.y + stage.height / 2);
  const value = Number(await handle.getAttribute('aria-valuenow'));
  assert(Math.abs(value - 20) <= 2, `A click at 20% puts the divider at ${value}%`);
}

/** A touch on the visible grip moves the divider and its clipping edge. */
async function verifySliderTouch(browser, origin) {
  const context = await browser.newContext({
    viewport: { width: 390, height: 844 },
    hasTouch: true,
    isMobile: true,
  });
  try {
    const page = await context.newPage();
    await page.goto(new URL('/comparisons/side-by-side/', origin).href, { waitUntil: 'load' });
    const slider = page.locator('.fgr-compare').first();
    await slider.scrollIntoViewIfNeeded();
    const handle = slider.getByRole('slider');
    await dragSliderTouch(context, page, slider);
    const value = Number(await handle.getAttribute('aria-valuenow'));
    assert(value > 50, `Touch drag did not move the divider: ${value}`);
    const clip = await slider
      .locator('[data-rcs-item="itemOne"]')
      .evaluate((element) => getComputedStyle(element).clipPath);
    const clippedAt = Number(/clamp\([^,]+,\s*([\d.]+)%/.exec(clip)?.[1]);
    assert(Math.abs(clippedAt - value) < 1, `The first drawing is clipped as ${clip}`);
  } finally {
    await context.close();
  }
}

async function dragSliderTouch(context, page, slider) {
  const grip = await slider.locator('.__rcs-handle-button').boundingBox();
  assert(grip, 'The touch grip must have a box');
  const x = grip.x + grip.width / 2;
  const y = grip.y + grip.height / 2;
  const client = await context.newCDPSession(page);
  await client.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] });
  await client.send('Input.dispatchTouchEvent', {
    type: 'touchMove',
    touchPoints: [{ x: x + 50, y }],
  });
  await client.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
}

/** Shared SVG edge-label backgrounds mask lines in every graph specimen. */
async function verifyComparisonLabels(page) {
  for (const type of ['flowchart', 'class', 'state', 'er']) {
    const backgrounds = await page
      .locator(`#ferrigura-${type} .edgeLabel rect.background[width]`)
      .evaluateAll((rectangles) =>
        rectangles.map((rectangle) => ({
          opacity: getComputedStyle(rectangle).opacity,
          fillOpacity: getComputedStyle(rectangle).fillOpacity,
          fill: getComputedStyle(rectangle).fill,
        }))
      );
    assert(backgrounds.length > 0, `${type} needs edge labels`);
    for (const background of backgrounds) {
      assert.equal(background.opacity, '1', `${type} labels must mask their lines`);
      assert.equal(background.fillOpacity, '1', `${type} labels must keep the theme fill`);
      assert.notEqual(background.fill, 'none', `${type} labels need a background`);
    }
  }
}

/** Standalone subsets and regular flowchart text stay active in the inline comparison. */
async function verifyComparisonFonts(page) {
  await page.evaluate(() => document.fonts.ready);
  const fonts = await page
    .locator('.fgr-side')
    .nth(1)
    .locator(
      '[data-rcs-item="itemOne"] text.actor, [data-rcs-item="itemOne"] text.noteText, [data-rcs-item="itemOne"] text.messageText'
    )
    .evaluateAll((texts) => texts.map((text) => getComputedStyle(text).fontFamily));
  assert(
    fonts.length > 0 && fonts.every((family) => family.includes('fg-')),
    'Sequence labels must use the embedded font'
  );
  for (const layer of ['[data-rcs-item="itemOne"]', '[data-rcs-item="itemTwo"]']) {
    const weight = await page
      .locator('.fgr-side')
      .first()
      .locator(`${layer} text`)
      .filter({ hasText: 'Tests pass?' })
      .evaluate(
        (text) => getComputedStyle(text.querySelector('.text-inner-tspan') ?? text).fontWeight
      );
    assert.equal(weight, '400', 'Both flowcharts use regular text');
  }
}

/** Both SVGs take the same box under the divider. */
async function verifyAlignment(slider) {
  const first = await slider.locator('.fgr-compare-layer svg').first().boundingBox();
  const second = await slider.locator('.fgr-compare-layer svg').last().boundingBox();
  assert(first && second, 'A side-by-side drawing has no box');
  for (const key of ['x', 'y', 'width', 'height'])
    assert(Math.abs(first[key] - second[key]) < 1, `The two drawings do not line up (${key})`);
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
