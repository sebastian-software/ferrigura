// Runs a read-only observer test in a pinned Go TALA package.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

export async function observeSourceTest(
  checkout,
  { observer, observerPackage, packageName, testPattern, sourceHooks = {} }
) {
  assert(checkout, 'Pass the pinned D2 checkout.');
  const root = resolve(checkout);
  const build = await readFile(new URL('reference/build.sh', import.meta.url), 'utf8');
  const pin = /^pin=([a-f0-9]{40})$/m.exec(build)?.[1];
  assert(pin, 'The Go reference must declare a D2 pin.');
  const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000, cwd: root };
  assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], options).trim(), pin);

  const temp = await mkdtemp(join(tmpdir(), 'tala-source-go-observation-'));
  try {
    const overlay = join(temp, 'overlay.json');
    const test = join(temp, 'trace_test.go');
    const target = packageName
      ? `d2layouts/d2talalayout/internal/${packageName}`
      : 'd2layouts/d2talalayout';
    const observerUrl = new URL(observer, import.meta.url);
    if (observerPackage) {
      const original = await readFile(observerUrl, 'utf8');
      assert.match(observerPackage, /^[a-zA-Z_]\w*$/);
      assert.match(original, /^package [a-zA-Z_]\w*$/m);
      await writeFile(
        test,
        original.replace(/^package [a-zA-Z_]\w*$/m, `package ${observerPackage}`)
      );
    } else {
      await copyFile(observerUrl, test);
    }
    const replacements = { [join(root, target, 'ferrigura_observer_test.go')]: test };
    for (const [name, hook] of Object.entries(sourceHooks)) {
      const original = join(root, target, name);
      const instrumented = join(temp, name);
      await writeFile(instrumented, hook(await readFile(original, 'utf8')));
      replacements[original] = instrumented;
    }
    await writeFile(overlay, JSON.stringify({ Replace: replacements }));
    const output = execFileSync(
      'go',
      [
        'test',
        '-mod=readonly',
        '-count=1',
        `-overlay=${overlay}`,
        '-run',
        testPattern,
        '-v',
        `./${target}`,
      ],
      { ...options, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
    );
    return output.split('\n');
  } finally {
    await rm(temp, { recursive: true, force: true });
  }
}
