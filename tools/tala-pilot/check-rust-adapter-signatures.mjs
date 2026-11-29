// SPDX-License-Identifier: MPL-2.0

import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

import { sourceSignatureCases, verifySourceSignatures } from './check-rust-source-signatures.mjs';

const missingFirstGraph = /argument #1 of type `&Graph` is missing/;
const graphExpected = /expected `&Graph`, found `Option<_>`/;

// Each rejected call changes only the argument under test from a valid public call.
const cases = {
  board_context: {
    valid: ['current_board.continue_board(previous_board, Cancellation::None)'],
    invalid: [
      [
        'current_board.continue_board(previous_board, None)',
        'E0308',
        /expected `Cancellation<'_>`, found `Option<_>`/,
      ],
      [
        'current_board.continue_board(previous_board)',
        'E0061',
        /argument #2 of type `[^\n`]*Cancellation<'_>` is missing/,
      ],
    ],
  },
  layout_context: {
    valid: ['layout_with_options(graph, None, options, || false)'],
    invalid: [
      [
        'layout_with_options(graph, None, options, None)',
        'E0277',
        /expected an? `Fn\(\)` closure, found `Option<_>`/,
      ],
      ['layout_with_options(graph, None, options)', 'E0061', /argument #4 is missing/],
    ],
  },
  route_context: {
    valid: ['route_edges(graph, positioned, requested, Cancellation::None)'],
    invalid: [
      [
        'route_edges(graph, positioned, requested, None)',
        'E0308',
        /expected `Cancellation<'_>`, found `Option<_>`/,
      ],
      [
        'route_edges(graph, positioned, requested)',
        'E0061',
        /argument #4 of type `[^\n`]*Cancellation<'_>` is missing/,
      ],
    ],
  },
  layout_graph: {
    valid: ['layout(graph)', 'layout_with_options(graph, None, options, || false)'],
    invalid: [
      ['layout(None)', 'E0308', graphExpected],
      ['layout()', 'E0061', missingFirstGraph],
      ['layout_with_options(None, None, options, || false)', 'E0308', graphExpected],
      ['layout_with_options(None, options, || false)', 'E0061', missingFirstGraph],
    ],
  },
  route_graph: {
    valid: ['route_edges(graph, positioned, requested, Cancellation::None)'],
    invalid: [
      ['route_edges(None, positioned, requested, Cancellation::None)', 'E0308', graphExpected],
      ['route_edges(positioned, requested, Cancellation::None)', 'E0061', missingFirstGraph],
    ],
  },
};

export const adapterSignatureCases = Object.freeze([
  ...Object.keys(cases),
  ...sourceSignatureCases,
]);

const preamble = [
  'use ferrigura_tala::{layout, layout_with_options, route_edges, Edge, Graph, Options, PositionedLayout};',
  'use ferrigura_tala::limits::Cancellation;',
  'use ferrigura_tala::source_engine::AuthoredPositionedGraph;',
  'pub fn probe(graph: &Graph, positioned: &mut PositionedLayout, requested: &[&Edge], options: &Options, previous_board: &AuthoredPositionedGraph, current_board: &mut AuthoredPositionedGraph) {',
];

export function verifyAdapterSignatures(root, names) {
  for (const name of names)
    assert(adapterSignatureCases.includes(name), `Unknown adapter signature proof: ${name}`);
  const publicNames = names.filter((name) => Object.hasOwn(cases, name));
  const sourceNames = names.filter((name) => sourceSignatureCases.includes(name));
  assert(names.length > 0, 'Select at least one adapter signature proof.');

  const compiler = process.env.RUSTC || 'rustc';
  const options = { cwd: root, encoding: 'utf8', maxBuffer: 16 * 1024 * 1024 };
  const compilerVersion = execFileSync(compiler, ['-vV'], options);
  const host = /^host: (\S+)$/m.exec(compilerVersion)?.[1];
  assert(host, 'The Rust compiler must report its host target.');
  const build = execFileSync(
    'cargo',
    [
      'check',
      '--locked',
      '-p',
      'ferrigura-tala',
      '--lib',
      '--target',
      host,
      '--message-format=json',
    ],
    options
  );
  const artifacts = jsonLines(build).filter((message) => message.reason === 'compiler-artifact');
  const libraries = artifacts
    .filter((message) => message.target.name === 'ferrigura_tala')
    .flatMap((message) => message.filenames)
    .filter((file) => file.endsWith('.rmeta'));
  assert.equal(libraries.length, 1, 'Expected metadata for the real ferrigura-tala library.');
  const [library] = libraries;
  // Cargo can store metadata in deps/ or a separate build output per crate.
  // The explicit target directory separates target libraries from host build dependencies.
  const libraryPath = library.split(sep);
  const targetIndex = libraryPath.lastIndexOf(host);
  assert(targetIndex >= 0, 'Expected metadata under the explicit Cargo target directory.');
  const targetOutput = libraryPath.slice(0, targetIndex + 1).join(sep) + sep;
  const dependencies = [
    ...new Set(artifacts.flatMap(({ filenames }) => filenames.map(dirname))),
  ].flatMap((directory) => ['-L', `dependency=${directory}`]);

  const scratch = mkdtempSync(join(tmpdir(), 'tala-rust-adapter-signatures-'));
  try {
    const compile = (name, calls) => {
      const path = join(scratch, `${name}.rs`);
      writeFileSync(
        path,
        [...preamble, ...calls.map((call) => `    let _ = ${call};`), '}', ''].join('\n')
      );
      const result = spawnSync(
        compiler,
        [
          '--edition',
          '2024',
          '--crate-type',
          'lib',
          '--emit',
          'metadata',
          '--error-format=json',
          '--target',
          host,
          '--extern',
          `ferrigura_tala=${library}`,
          ...dependencies,
          '--out-dir',
          scratch,
          path,
        ],
        options
      );
      assert.ifError(result.error);
      assert.equal(result.signal, null, `Rust compiler was interrupted for ${name}`);
      return { path, ...result };
    };

    const controls = [...new Set(publicNames.flatMap((name) => cases[name].valid))];
    if (controls.length > 0) {
      const positive = compile('positive', controls);
      assert.equal(positive.status, 0, `Valid adapter calls did not compile:\n${positive.stderr}`);
    }

    let count = 0;
    for (const name of publicNames) {
      for (const [index, [call, code, reason]] of cases[name].invalid.entries()) {
        const negative = compile(`${name}_${index}`, [call]);
        assert.equal(
          negative.status,
          1,
          `Expected compiler rejection of ${call}:\n${negative.stderr}`
        );
        // rustc emits a final spanless summary in addition to the actual error.
        const errors = jsonLines(negative.stderr).filter(
          (message) => message.level === 'error' && (message.code || message.spans.length > 0)
        );
        assert.deepEqual(
          errors.map((message) => message.code?.code),
          [code],
          negative.stderr
        );
        const [error] = errors;
        assert(
          error.spans.some(
            (span) =>
              span.is_primary &&
              span.file_name === negative.path &&
              span.line_start === preamble.length + 1
          ),
          negative.stderr
        );
        assert.match(
          [error.message, ...error.spans.map((span) => span.label)].join('\n'),
          reason,
          negative.stderr
        );
        count++;
      }
    }
    const source = verifySourceSignatures(root, sourceNames, {
      scratch,
      compiler,
      host,
      artifacts,
      targetOutput,
      dependencies,
      options,
    });
    return { controls: controls.length + source.controls, rejections: count + source.rejections };
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

function jsonLines(output) {
  return output
    .trim()
    .split('\n')
    .filter(Boolean)
    .map((line) => JSON.parse(line));
}

if (import.meta.main) {
  const root = fileURLToPath(new URL('../../', import.meta.url));
  const { controls, rejections } = verifyAdapterSignatures(root, adapterSignatureCases);
  console.log(`Verified ${rejections} compiler rejections and ${controls} valid adapter calls.`);
}
