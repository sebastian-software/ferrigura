import { mkdir, readFile, readdir, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { chromium } from 'playwright';
import { report } from './report.mjs';

const [beforeDir, afterDir, outputDir, ...extra] = process.argv.slice(2);
if (!beforeDir || !afterDir || !outputDir || extra.length) {
  throw new Error('Usage: node visual/compare.mjs <before> <after> <output>');
}

async function svgFiles(dir) {
  const entries = await readdir(dir, { withFileTypes: true });
  const files = entries.filter((entry) => entry.name.endsWith('.svg'));
  for (const file of files) {
    if (!file.isFile() || !/^[a-z0-9][a-z0-9-]*-(light|dark)\.svg$/.test(file.name)) {
      throw new Error(`Invalid SVG input in ${dir}: ${file.name}`);
    }
  }
  return files.map((file) => file.name).sort();
}

const [beforeFiles, afterFiles] = await Promise.all([svgFiles(beforeDir), svgFiles(afterDir)]);
for (const name of new Set([...beforeFiles, ...afterFiles])) {
  if (!beforeFiles.includes(name)) throw new Error(`Missing baseline SVG: ${name}`);
  if (!afterFiles.includes(name)) throw new Error(`Missing candidate SVG: ${name}`);
}
if (!beforeFiles.length) throw new Error('No SVG inputs found');

await mkdir(outputDir, { recursive: true });
const browser = await chromium.launch({ args: ['--disable-gpu', '--force-color-profile=srgb'] });
const comparisons = [];
try {
  const page = await browser.newPage({ offline: true, viewport: { width: 1440, height: 900 } });
  await page.evaluate(() => {
    document.body.style.margin = '0';
  });
  for (const file of beforeFiles) {
    const name = file.slice(0, -4);
    const [before, after] = await Promise.all([
      readFile(join(beforeDir, file), 'utf8'),
      readFile(join(afterDir, file), 'utf8'),
    ]);
    const result = await page
      .evaluate(
        async ({ before, after, dark }) => {
          async function load(svg) {
            // Parse dimensions in an inert XML document. The actual render uses SVG image mode,
            // where Chromium disables scripts, interaction, and external resource loading.
            const root = new DOMParser().parseFromString(svg, 'image/svg+xml').documentElement;
            if (root.localName !== 'svg' || root.namespaceURI !== 'http://www.w3.org/2000/svg') {
              throw new Error('Invalid SVG document');
            }
            const image = new Image();
            image.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
            await image.decode();

            // Let Chromium resolve responsive dimensions. Only size properties go
            // into the live page, never the source markup or its stylesheets.
            const probe = document.createElementNS(root.namespaceURI, 'svg');
            for (const attr of ['viewBox', 'width', 'height', 'preserveAspectRatio']) {
              if (root.hasAttribute(attr)) probe.setAttribute(attr, root.getAttribute(attr));
            }
            for (const property of ['width', 'height', 'max-width', 'max-height']) {
              probe.style.setProperty(property, root.style.getPropertyValue(property));
            }
            document.body.replaceChildren(probe);
            const { width, height } = probe.getBoundingClientRect();
            if (!(width > 0 && height > 0)) throw new Error('Invalid SVG dimensions');
            return { image, width: Math.ceil(width), height: Math.ceil(height) };
          }

          const [baseline, candidate] = await Promise.all([load(before), load(after)]);
          const width = Math.max(baseline.width, candidate.width);
          const height = Math.max(baseline.height, candidate.height);
          const total = width * height;
          if (
            !Number.isSafeInteger(total) ||
            total > 8_000_000 ||
            width > 16_384 ||
            height > 16_384
          ) {
            throw new Error(`Comparison canvas exceeds the size limit: ${width} × ${height}`);
          }

          function rasterize(source) {
            const canvas = document.createElement('canvas');
            canvas.width = width;
            canvas.height = height;
            const context = canvas.getContext('2d', { alpha: false });
            if (!context) throw new Error('Could not create comparison canvas');
            context.fillStyle = dark ? '#161b22' : '#ffffff';
            context.fillRect(0, 0, width, height);
            if (source) context.drawImage(source.image, 0, 0, source.width, source.height);
            return { canvas, context, pixels: context.getImageData(0, 0, width, height) };
          }

          const a = rasterize(baseline);
          const b = rasterize(candidate);
          const diff = rasterize();
          let changed = 0;
          for (let y = 0; y < height; y++) {
            for (let x = 0; x < width; x++) {
              const offset = (y * width + x) * 4;
              const inBaseline = x < baseline.width && y < baseline.height;
              const inCandidate = x < candidate.width && y < candidate.height;
              if (
                inBaseline !== inCandidate ||
                a.pixels.data[offset] !== b.pixels.data[offset] ||
                a.pixels.data[offset + 1] !== b.pixels.data[offset + 1] ||
                a.pixels.data[offset + 2] !== b.pixels.data[offset + 2]
              ) {
                changed++;
                diff.pixels.data[offset] = 255;
                diff.pixels.data[offset + 1] = 0;
                diff.pixels.data[offset + 2] = 112;
              } else {
                for (let channel = 0; channel < 3; channel++) {
                  diff.pixels.data[offset + channel] =
                    0.25 * b.pixels.data[offset + channel] +
                    0.75 * diff.pixels.data[offset + channel];
                }
              }
            }
          }
          function png(canvas) {
            const data = canvas.toDataURL();
            if (!data.startsWith('data:image/png;base64,')) throw new Error('Could not encode PNG');
            return data;
          }

          let images = {};
          if (changed) {
            diff.context.putImageData(diff.pixels, 0, 0);
            images = { baseline: png(a.canvas), candidate: png(b.canvas), diff: png(diff.canvas) };
          }
          return {
            changed,
            total,
            baseline: { width: baseline.width, height: baseline.height },
            candidate: { width: candidate.width, height: candidate.height },
            images,
          };
        },
        { before, after, dark: name.endsWith('-dark') }
      )
      .catch((error) => {
        throw new Error(`Could not compare ${file}`, { cause: error });
      });

    const { images, ...comparison } = result;
    await Promise.all(
      Object.entries(images).map(([kind, data]) =>
        writeFile(join(outputDir, `${name}-${kind}.png`), Buffer.from(data.split(',')[1], 'base64'))
      )
    );
    comparisons.push({ name, ...comparison });
  }
} finally {
  await browser.close();
}

const summary = {
  changed: comparisons.reduce((sum, item) => sum + item.changed, 0),
  total: comparisons.reduce((sum, item) => sum + item.total, 0),
  comparisons,
};
await Promise.all([
  writeFile(join(outputDir, 'summary.json'), JSON.stringify(summary, null, 2) + '\n'),
  writeFile(join(outputDir, 'index.html'), report(summary)),
]);
console.log(
  `${summary.changed} / ${summary.total} pixels changed across ${comparisons.length} comparisons`
);
