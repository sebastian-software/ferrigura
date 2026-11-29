// SPDX-License-Identifier: MPL-2.0

import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import {
  copyFileSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { dirname, join } from 'node:path';

const contextExpected = /expected `Cancellation<'_>`, found `Option<_>`/;
const sharedGraphExpected = /expected `&GraphArena`, found `Option<_>`/;
const exclusiveGraphExpected = /expected `&mut GraphArena`, found `Option<_>`/;
const workGuardExpected = /expected `&mut WorkGuard<'_>`, found `Option<_>`/;
const point = 'crate::Point { x: 0.0, y: 0.0 }';

const sourceViews = 'crate::layout_graph::source_views';
const horizontalAxis = `${sourceViews}::compaction::CompactionAxis::Horizontal`;
const forwardGap = `${sourceViews}::gap_normalization::GapDirection::Forward`;
const reduceGap = (axis, direction) =>
  `arena.reduce_source_gap(0, ${sourceViews}::gap_normalization::GapReduction { axis: ${axis}, direction: ${direction}, recover_symmetry: false }, Cancellation::None, work)`;

const cases = {
  // These are the two stale backing patterns found by D2's Go source scan.
  source_evaluation_order: [
    {
      owner: 'lib.rs',
      valid: '{ arena.compute_cell_size(view); &arena.ordered_graph.nodes[0] }',
      invalid: '&arena.ordered_graph.nodes[{ arena.compute_cell_size(view); 0 }]',
      code: 'E0502',
      reason: /cannot borrow .* as mutable because it is also borrowed as immutable/,
    },
    {
      owner: 'lib.rs',
      valid: '{ arena.compute_cell_size(view); arena.ordered_graph.roots.push(0) }',
      invalid: 'arena.ordered_graph.roots.push({ arena.compute_cell_size(view); 0 })',
      code: 'E0499',
      reason: /cannot borrow .* as mutable more than once at a time/,
    },
  ],
  source_container_child_presence: [
    {
      owner: 'lib.rs',
      valid: 'arena.containers_mut(view).insert(None, vec![0])',
      invalid: 'arena.containers_mut(view).insert(None, vec![None])',
      reason: /expected `usize`, found `Option<_>`/,
    },
  ],
  // The original rejects invalid discriminants and nil edge records at runtime.
  // Both states are excluded from the corresponding safe Rust operations.
  source_axis_reversal: [
    {
      owner: 'lib.rs',
      valid: `${horizontalAxis}.opposite()`,
      invalid: `${sourceViews}::compaction::CompactionAxis::opposite(0_u8)`,
      reason: /expected `CompactionAxis`, found `u8`/,
    },
    {
      owner: 'lib.rs',
      valid: `${forwardGap}.opposite()`,
      invalid: `${sourceViews}::gap_normalization::GapDirection::opposite(0_u8)`,
      reason: /expected `GapDirection`, found `u8`/,
    },
  ],
  source_pack_edge_presence: [
    {
      owner: 'lib.rs',
      valid: 'arena.ordered_graph.edges.push(arena.ordered_graph.edges[0].clone())',
      invalid: 'arena.ordered_graph.edges.push(None)',
      reason: /expected `LayoutEdge`, found `Option<_>`/,
    },
  ],
  source_reset_cluster_presence: [
    {
      owner: 'lib.rs',
      valid: `arena.clusters_mut(view).insert(0, ${sourceViews}::ClusterId(0))`,
      invalid: `arena.clusters_mut(view).insert(None, ${sourceViews}::ClusterId(0))`,
      reason: /expected `usize`, found `Option<_>`/,
    },
    {
      owner: 'lib.rs',
      valid: `arena.clusters_mut(view).insert(0, ${sourceViews}::ClusterId(0))`,
      invalid: 'arena.clusters_mut(view).insert(0, None)',
      reason: /expected `ClusterId`, found `Option<_>`/,
    },
    {
      owner: 'lib.rs',
      valid: 'arena.view_mut(view).nodes.push(0)',
      invalid: 'arena.view_mut(view).nodes.push(None)',
      reason: /expected `usize`, found `Option<_>`/,
    },
    {
      owner: 'lib.rs',
      valid: 'arena.containers_mut(view).insert(None, Vec::new())',
      invalid: 'arena.containers_mut(view).insert(None, None)',
      reason: /expected `Vec<usize>`, found `Option<_>`/,
    },
    {
      owner: 'lib.rs',
      valid: 'arena.cluster_records[0].nodes.push(0)',
      invalid: 'arena.cluster_records[0].nodes.push(None)',
      reason: /expected `usize`, found `Option<_>`/,
    },
    {
      owner: 'lib.rs',
      valid: 'arena.node_state[0].nears.insert(0)',
      invalid: 'arena.node_state[0].nears.insert(None)',
      reason: /expected `usize`, found `Option<_>`/,
    },
    {
      owner: 'lib.rs',
      valid: 'arena.node_state[0].nears = std::collections::HashSet::new()',
      invalid: 'arena.node_state[0].nears = None',
      reason: /expected `HashSet<usize>`, found `Option<_>`/,
    },
    {
      owner: 'lib.rs',
      valid: `arena.cluster_records[0].abductions.push(${sourceViews}::SourceEdgeAbduction { identity: ${sourceViews}::SourceEdgeAbduction::new_identity(), edge: 0, original_from: None, original_to: None, current_from: None, current_to: None })`,
      invalid: 'arena.cluster_records[0].abductions.push(None)',
      reason: /expected `SourceEdgeAbduction`, found `Option<_>`/,
    },
    {
      owner: 'lib.rs',
      valid: 'arena.cluster_records[0].abductions[0].edge = 0',
      invalid: 'arena.cluster_records[0].abductions[0].edge = None',
      reason: /expected `usize`, found `Option<_>`/,
    },
  ],
  source_compaction_options: [
    {
      owner: 'lib.rs',
      valid:
        'arena.compact_source_transition(view, crate::layout_graph::source_views::compaction::CompactionAxis::Horizontal, false, 1.0, Cancellation::None)',
      invalid: 'arena.compact_source_transition(view, None, false, 1.0, Cancellation::None)',
      reason: /expected `CompactionAxis`, found `Option<_>`/,
    },
    {
      owner: 'lib.rs',
      valid:
        'arena.compact_source_transition(view, crate::layout_graph::source_views::compaction::CompactionAxis::Horizontal, false, 1.0, Cancellation::None)',
      invalid:
        'arena.compact_source_transition(view, crate::layout_graph::source_views::compaction::CompactionAxis::Horizontal, false, None, Cancellation::None)',
      reason: /expected `f64`, found `Option<_>`/,
    },
  ],
  source_gap_preflight: [
    {
      owner: 'lib.rs',
      valid: 'arena.normalize_source_gaps_in_request(view, Cancellation::None, work)',
      invalid: 'arena.normalize_source_gaps_in_request(view, None, work)',
      reason: contextExpected,
    },
    {
      owner: 'lib.rs',
      valid: 'GraphArena::normalize_source_gaps_in_request(arena, view, Cancellation::None, work)',
      invalid: 'GraphArena::normalize_source_gaps_in_request(None, view, Cancellation::None, work)',
      reason: exclusiveGraphExpected,
    },
  ],
  source_gap_options: [
    {
      owner: 'lib.rs',
      valid: reduceGap(horizontalAxis, forwardGap),
      invalid: reduceGap('None', forwardGap),
      reason: /expected `CompactionAxis`, found `Option<_>`/,
    },
    {
      owner: 'lib.rs',
      valid: reduceGap(horizontalAxis, forwardGap),
      invalid: reduceGap(horizontalAxis, 'None'),
      reason: /expected `GapDirection`, found `Option<_>`/,
    },
  ],
  source_join_guarded_inputs: [
    {
      owner: 'lib.rs',
      valid: 'arena.distance_islands(view, 1.0, work)',
      invalid: 'arena.distance_islands(view, 1.0, None)',
      reason: workGuardExpected,
    },
    {
      owner: 'lib.rs',
      valid: 'arena.source_center_with_work_guard(&[], work)',
      invalid: 'arena.source_center_with_work_guard(&[], None)',
      reason: workGuardExpected,
    },
    {
      owner: 'lib.rs',
      valid: 'arena.source_bounds_with_work_guard(&[], work)',
      invalid: 'arena.source_bounds_with_work_guard(&[], None)',
      reason: workGuardExpected,
    },
    {
      owner: 'lib.rs',
      valid: `arena.would_overlap_with_work_guard(view, 0, ${point}, &[], work)`,
      invalid: `arena.would_overlap_with_work_guard(view, 0, ${point}, &[], None)`,
      reason: workGuardExpected,
    },
    {
      owner: 'lib.rs',
      valid: `arena.would_overlap_with_work_guard(view, 0, ${point}, &[], work)`,
      invalid: `arena.would_overlap_with_work_guard(view, None, ${point}, &[], work)`,
      reason: /expected `usize`, found `Option<_>`/,
    },
    {
      owner: 'lib.rs',
      valid: `arena.would_overlap_with_work_guard(view, 0, ${point}, &[], work)`,
      invalid: 'arena.would_overlap_with_work_guard(view, 0, None, &[], work)',
      reason: /expected `Point`, found `Option<_>`/,
    },
  ],
  source_label_context: [
    {
      owner: 'lib.rs',
      valid: 'arena.source_place_labels(view, Cancellation::None)',
      invalid: 'arena.source_place_labels(view, None)',
      reason: contextExpected,
    },
    {
      owner: 'lib.rs',
      valid: 'arena.source_place_new_edge_labels(view, &[], Cancellation::None)',
      invalid: 'arena.source_place_new_edge_labels(view, &[], None)',
      reason: contextExpected,
    },
  ],
  source_ownership_graph: [
    {
      owner: 'lib.rs',
      valid: 'GraphArena::snapshot_node_graph_ownership(arena, view, Cancellation::None)',
      invalid: 'GraphArena::snapshot_node_graph_ownership(None, view, Cancellation::None)',
      reason: sharedGraphExpected,
    },
  ],
  source_place_graph: [
    {
      owner: 'source_engine.rs',
      valid: 'super::placement_controller::place(arena, view, 1, None, Cancellation::None, work)',
      invalid: 'super::placement_controller::place(None, view, 1, None, Cancellation::None, work)',
      reason: exclusiveGraphExpected,
    },
  ],
};

export const sourceSignatureCases = Object.freeze(Object.keys(cases));

export function verifySourceSignatures(root, names, build) {
  if (!names.length) return { controls: 0, rejections: 0 };
  const probes = names.flatMap((name) => cases[name]);
  const crateDirectory = join(root, 'crates/ferrigura-tala');
  const source = join(crateDirectory, 'src');
  const owners = [...new Set(probes.map(({ owner }) => owner))];
  const { scratch, compiler, host, artifacts, targetDependencies, dependencies, options } = build;
  const overlayCrate = join(scratch, 'source');
  const overlay = join(overlayCrate, 'src');
  mkdirSync(overlay, { recursive: true });
  for (const entry of readdirSync(crateDirectory)) {
    if (entry !== 'src') symlinkSync(join(crateDirectory, entry), join(overlayCrate, entry));
  }
  for (const entry of readdirSync(source)) {
    if (owners.includes(entry)) continue;
    const original = join(source, entry);
    const destination = join(overlay, entry);
    if (entry === 'lib.rs') copyFileSync(original, destination);
    else symlinkSync(original, destination);
  }
  const packages = JSON.parse(
    execFileSync('cargo', ['metadata', '--locked', '--no-deps', '--format-version=1'], options)
  ).packages;
  const crate = packages.find(({ name }) => name === 'ferrigura-tala');
  assert(crate, 'The compiler must check the actual TALA source crate.');
  const externs = crate.dependencies
    .filter(({ kind, optional }) => kind === null && !optional)
    .flatMap(({ name, rename }) => {
      const target = name.replaceAll('-', '_');
      const metadata = artifacts
        .filter(({ target: artifact, profile }) => artifact.name === target && !profile.test)
        .flatMap(({ filenames }) => filenames)
        .filter((file) => file.endsWith('.rmeta') && dirname(file) === targetDependencies);
      assert.equal(metadata.length, 1, `Expected the actual ${name} dependency metadata.`);
      return ['--extern', `${(rename ?? target).replaceAll('-', '_')}=${metadata[0]}`];
    });
  function compile(kind, selected = probes) {
    const callSites = [];
    for (const owner of owners) {
      const probeName = `signature-${owner}`;
      const path = join(overlay, probeName);
      const lines = [
        'use crate::layout_graph::source_views::{GraphArena, ViewId};',
        'use crate::limits::{Cancellation, WorkGuard};',
        '#[allow(dead_code, unused_variables)]',
        "fn check(arena: &mut GraphArena, view: ViewId, work: &mut WorkGuard<'_>) {",
      ];
      for (const probe of selected.filter((probe) => probe.owner === owner)) {
        callSites.push({ path, line: lines.length + 1, ...probe });
        lines.push(`    let _ = ${probe[kind]};`);
      }
      writeFileSync(path, [...lines, '}', ''].join('\n'));
      const native = readFileSync(join(source, owner), 'utf8');
      writeFileSync(
        join(overlay, owner),
        `${native}\n#[path = "${probeName}"]\nmod _source_signature_check;\n`
      );
    }
    const result = spawnSync(
      compiler,
      [
        '--edition',
        crate.edition,
        '--crate-name',
        'ferrigura_tala',
        '--crate-type',
        'lib',
        '--target',
        host,
        '--emit',
        'metadata',
        '--error-format=json',
        '--out-dir',
        scratch,
        ...dependencies,
        ...externs,
        join(overlay, 'lib.rs'),
      ],
      options
    );
    assert.ifError(result.error);
    assert.equal(
      result.signal,
      null,
      'Rust compiler interrupted during the source signature check.'
    );
    return { callSites, ...result };
  }

  const positive = compile('valid');
  assert.equal(
    positive.status,
    0,
    `Valid calls to the crate-private TALA entries did not compile:\n${positive.stderr}`
  );
  // A type error prevents rustc from reaching the borrow checker. Keep the
  // rejection families separate so every original diagnostic is observed.
  const families = new Map();
  for (const probe of probes) {
    const code = probe.code ?? 'E0308';
    if (!families.has(code)) families.set(code, []);
    families.get(code).push(probe);
  }
  let rejections = 0;
  for (const [code, family] of families) {
    const negative = compile('invalid', family);
    assert.equal(
      negative.status,
      1,
      `Expected invalid ${code} source probes to be rejected:
${negative.stderr}`
    );
    const diagnostics = negative.stderr
      .trim()
      .split('\n')
      .filter(Boolean)
      .map((line) => JSON.parse(line))
      .filter(({ level, code, spans }) => level === 'error' && (code || spans.length > 0));
    assert.equal(diagnostics.length, family.length, negative.stderr);
    for (const { path, line, reason, invalid } of negative.callSites) {
      const matching = diagnostics.filter(({ spans }) =>
        spans.some((span) => span.is_primary && span.file_name === path && span.line_start === line)
      );
      assert.equal(
        matching.length,
        1,
        `Missing exact diagnostic for ${invalid}:
${negative.stderr}`
      );
      const [diagnostic] = matching;
      assert.equal(diagnostic.code?.code, code, negative.stderr);
      assert.match(
        [diagnostic.message, ...diagnostic.spans.map(({ label }) => label)].join('\n'),
        reason,
        negative.stderr
      );
    }
    rejections += diagnostics.length;
  }
  return { controls: probes.length, rejections };
}
