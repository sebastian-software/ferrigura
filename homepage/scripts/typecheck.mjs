// Typechecks the site under its own strict options. ferramenta-family ships TypeScript sources
// written without `exactOptionalPropertyTypes`, and `skipLibCheck` covers declaration files only,
// so that option's two diagnostics are set aside there. Everything else fails the check, in the
// package's sources as well as in the site's.
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('..', import.meta.url));
const { status, stdout, stderr } = spawnSync(
  'pnpm',
  ['exec', 'tsc', '--noEmit', '--pretty', 'false'],
  { cwd: root, encoding: 'utf8' }
);

/** A diagnostic with the indented lines that explain it. */
const diagnostics = stdout.split(/\n(?=\S)/).filter((entry) => entry.trim() !== '');
const inPackage =
  /^node_modules\/\S*ferramenta-family\/src\/[\w./-]+\(\d+,\d+\): error TS(?:2375|2379):[^\n]*exactOptionalPropertyTypes/;
const setAside = diagnostics.filter((entry) => inPackage.test(entry));
const failures = diagnostics.filter((entry) => !inPackage.test(entry));

if (failures.length > 0 || stderr !== '' || (status !== 0 && setAside.length === 0)) {
  console.error([...failures, stderr].join('\n'));
  process.exitCode = 1;
} else {
  console.log(
    `The site typechecks. ${setAside.length} exactOptionalPropertyTypes diagnostics in ferramenta-family's sources were set aside.`
  );
}
