import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import test from 'node:test';

// Rustdoc includes the facade README verbatim. Neither docs.rs nor npm serves the checkout.
const root = new URL('../../', import.meta.url);
const readmes = readdirSync(new URL('crates/', root), { withFileTypes: true })
  .filter((entry) => entry.isDirectory())
  .map((entry) => `crates/${entry.name}/README.md`);
readmes.push('node/ferrigura/README.md');

for (const path of readmes) {
  test(`${path} links work outside the repository`, () => {
    const markdown = readFileSync(new URL(path, root), 'utf8');
    // Check inline links, images and reference definitions. Same-page anchors are local.
    const links = /(?:\]\(\s*|^ {0,3}\[[^\]\n]+\]:\s*)<?([^>\s)]+)/gm;
    for (const [, destination] of markdown.matchAll(links)) {
      assert.match(
        destination,
        /^(?:https?:\/\/|#)/,
        `${path}: use an absolute URL for ${destination}`
      );
    }
  });
}
