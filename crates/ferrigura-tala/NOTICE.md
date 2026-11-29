# Third-party notice

This crate contains a Rust translation of portions of D2's TALA layout
engine, copyright 2022 Terrastruct Inc., under the Mozilla Public License
2.0. The upstream source is D2 v0.10.0 at
`b463ea5d47272f4da6e1e08012dbb15a6a4dbcde`.
[Source](https://github.com/d2lang/d2/tree/b463ea5d47272f4da6e1e08012dbb15a6a4dbcde/d2layouts/d2talalayout) ·
[Upstream license](https://github.com/d2lang/d2/blob/b463ea5d47272f4da6e1e08012dbb15a6a4dbcde/LICENSE.txt).

## D2 source correspondence

Each entry pairs the Rust files with their upstream Go sources.

- `src/balance.rs`
  - `d2layouts/d2talalayout/internal/routing/{postprocess,balance_route_guard,tuning}.go`, `lib/geo/segment.go`
- `src/balance/crossings.rs`
  - `d2layouts/d2talalayout/internal/routing/{balance_crossings,cost,geometry,balance_order_test}.go`
- `src/connected.rs`
  - `d2layouts/d2talalayout/internal/layoutgraph/{graph,geometry_policy}.go`, `internal/placement/{compaction,gapreduction,stages}.go`, `internal/placementcost/geometry.go`, `internal/routing/postprocess.go`, `internal/labeling/placement.go`, `d2layouts/d2talalayout/patch.go`, `lib/label/label.go`
- `src/connected/parallel.rs`
  - `d2layouts/d2talalayout/internal/placement/stages.go`, `internal/routing/{coordinator,postprocess}.go`, `lib/label/label.go`
- `src/flat.rs`
  - `d2layouts/d2talalayout/{layout,result}.go`, `internal/engine/pipeline.go`
- `src/hierarchy.rs`
  - `d2layouts/d2talalayout/internal/layoutgraph/{node,graph}.go`, `internal/packing/guard.go`
- `src/hierarchy/boundary.rs`
  - `d2layouts/d2talalayout/internal/layoutgraph/{hierarchy_access,graph,node}.go`, `internal/placement/{node_placement,compaction,gapreduction}.go`, `internal/routing/postprocess.go`
- `src/hierarchy/siblings.rs`
  - `d2layouts/d2talalayout/internal/placement/node_placement.go`, `internal/packing/{combine,binpack,guard}.go`, `internal/layoutgraph/{node,graph}.go`
- `src/initialize.rs`
  - `d2layouts/d2talalayout/internal/placement/{initialize,metrics,sizeless_optimizer}.go`, `internal/layoutgraph/{node,graph}.go`, `internal/placementcost/{edge_length,geometry}.go`, `lib/geo/math.go`
- `src/labeling*`
  - `d2layouts/d2talalayout/internal/labeling/{model,placement,guard,edge_placement,refine_test}.go`
- `src/layout_graph.rs`
  - `d2layouts/d2talalayout/{adapter,adapter_validate,adapter_test,limits}.go`, `internal/layoutgraph/{graph,edge,node}.go`, `internal/placement/node_placement.go`, `internal/limits/work.go`, `d2graph/d2graph.go`
- `src/layout_graph/ancestry*`
  - `d2layouts/d2talalayout/internal/layoutgraph/{layout,node,topology_preflight}.go`
- `src/layout_graph/reachability*`
  - `d2layouts/d2talalayout/internal/layoutgraph/{graph,node}.go`
- `src/layout_graph/geometry*`
  - `d2layouts/d2talalayout/internal/layoutgraph/{node,segment_crossing}.go`, `internal/placementcost/{graph,poll}.go`, `lib/geo/math.go`
- `src/layout_graph/cluster_workspace.rs`
  - `d2layouts/d2talalayout/internal/grouping/{clusters,clusters_test}.go`, `internal/layoutgraph/{cluster,edge,graph}.go`
- `src/layout_graph/cluster_workspace/cleanup.rs`
  - `d2layouts/d2talalayout/internal/grouping/lifecycle.go`, `internal/layoutgraph/{cluster,edge,group_geometry}.go`
- `src/layout_graph/source_views/cluster_lifecycle.rs`
  - `d2layouts/d2talalayout/internal/grouping/lifecycle.go`, `internal/layoutgraph/{cluster,edge,sequence}.go`
- `src/layout_graph/ordinary_placement.rs`
  - `d2layouts/d2talalayout/internal/placement/{node_placement,stages}.go`, `internal/layoutgraph/{graph,node}.go`
- `src/layout_graph/ordinary_placement/candidate.rs`
  - `d2layouts/d2talalayout/{layout,result}.go`, `internal/engine/pipeline.go`, `internal/quality/{labels,scoring}.go`
- `src/layout_graph/ordinary_trees*`
  - `d2layouts/d2talalayout/internal/trees/{geometry,layout,traversal,placement_correctness_test,placement_test}.go`, `internal/layoutgraph/{geometry_policy,node,transaction}.go`
- `src/layout_graph/hierarchy_preprocess.rs`
  - `d2layouts/d2talalayout/internal/hierarchy/{eligibility,discovery}.go`, `internal/layoutgraph/layout.go`
- `src/layout_graph/leaf_clusters*`
  - `d2layouts/d2talalayout/internal/grouping/{clusters,cluster_discovery,clusters_test}.go`
- `src/layout_graph/prescale.rs`
  - `d2layouts/d2talalayout/internal/placement/stages.go`, `internal/placementcost/geometry.go`
- `src/layout_graph/source_views/transpose.rs`
  - `d2layouts/d2talalayout/internal/placement/transpose.go`
- `src/layout_graph/source_views/balance_symmetry.rs`
  - `d2layouts/d2talalayout/internal/placement/symmetry.go`
- `src/layout_graph/source_views/compaction*`
  - `d2layouts/d2talalayout/internal/placement/{compaction,compaction_schedule,moves}.go`
- `src/layout_graph/source_views/{optimizer_geometry,optimizer_image}.rs`
  - `d2layouts/d2talalayout/internal/placement/{optimization_guard,optimizer_score_memo}.go`
- `src/layout_graph/source_views/swap_nodes*`, `src/source_engine/swap.rs`
  - `d2layouts/d2talalayout/internal/placement/{direct,stages,swap,swap_neighbourhood_test}.go`
- `src/layout_graph/source_views/snapshot/placement_transaction/memo.rs`
  - `d2layouts/d2talalayout/internal/layoutgraph/container_memo.go`
- `src/layout_graph/source_views/scoring{.rs,/columns.rs,/positioned.rs,/prepare.rs,/routes.rs,/sizeless.rs}`, `src/layout_graph/scoring_hash.rs`
  - `d2layouts/d2talalayout/internal/placementcost/{axis,edge_length,edge_length_fanout,geometry,graph,obstruction_bounds,symmetry}.go`, `internal/layoutgraph/{edge,graph}.go`
- `src/layout_graph/source_views/scoring/flow.rs`
  - `d2layouts/d2talalayout/internal/placementcost/flow_continuity.go`
- `src/layout_graph/source_views/scoring/symmetry{.rs,/pairs.rs}`
  - `d2layouts/d2talalayout/internal/placementcost/{symmetry,obstruction_bounds}.go`
- `src/source_engine/{placement_controller.rs,placement_scope.rs,placement_scope/maintenance.rs}`
  - `d2layouts/d2talalayout/internal/placement/{node_placement,stages}.go`
- `src/layout_graph/source_views/align.rs`
  - `d2layouts/d2talalayout/internal/placement/{alignment,stages,metrics}.go`
- `src/layout_graph/source_views/equidistance.rs`
  - `d2layouts/d2talalayout/internal/placement/equidistance.go`
- `src/layout_graph/source_hierarchy*`
  - `d2layouts/d2talalayout/internal/hierarchy/{eligibility,discovery,placement,crossing,sifting,brandes_kopf}.go`, `internal/layoutgraph/{graph,node}.go`, `lib/shape`
- `src/source_engine/step_grouping*`, `src/layout_graph/source_views/step_adapter.rs`
  - `d2layouts/d2talalayout/adapter.go`, `internal/grouping/{sequences,step_paths}.go`
- `src/layout_graph/source_views/graph_json*`
  - `d2layouts/d2talalayout/internal/graphjson/{codec,preflight}.go`
- `src/layout_graph/source_views/ancestry.rs`
  - `d2layouts/d2talalayout/internal/layoutgraph/{graph,layout}.go`
- `src/layout_graph/source_views/cluster_optimization*`
  - `d2layouts/d2talalayout/internal/placement/{cluster_connections,cluster_optimization}.go`, `internal/grouping/clusters.go`, `internal/layoutgraph/cluster.go`
- `src/layout_graph/source_views/{container_padding,frame_fit,shape_fit}.rs`
  - `d2layouts/d2talalayout/internal/layoutgraph/{graph,node}.go`, `lib/shape`
- `src/layout_graph/source_views/gap_normalization*`, `shape_fit/inner.rs`
  - `d2layouts/d2talalayout/internal/placement/{gapreduction,gap_noop_replay,stages}.go`, `internal/layoutgraph/{geometry_image,node}.go`, `lib/shape`
- `src/layout_graph/source_views/packing*`
  - `d2layouts/d2talalayout/internal/packing`, `internal/layoutgraph/{graph,transaction}.go`
- `src/layout_graph/source_views/{label_geometry,label_placement,positioned_preflight}*`
  - `d2layouts/d2talalayout/internal/{labeling,labelgeom,nodeshape,layoutgraph}`, `lib/{geo,label,shape}`
- `src/layout_graph/topology/authored*`, `src/source_engine/{authored_objects,authored_edges}*`
  - `d2layouts/d2talalayout/{adapter,adapter_test,adapter_validate,transaction_test}.go`, `d2target/d2target.go`
- `src/positioned_routes*`, `src/layout_graph/source_views/route_stage/{positioned_coordinator,ovg/existing_routes}*`
  - `d2layouts/d2talalayout/{adapter,adapter_test,reroute_label_geometry_test}.go`, `internal/routing/{coordinator,standalone_router,ovg_resource_test,ovg_edge_router}.go`
- `src/source_engine/incoming_graph_tests*`
  - `d2layouts/d2talalayout/internal/engine/{binpack_aspect_ratio_test,binpack_correctness_test,cancellation_test,pipeline_correctness_test,sequence_integration_test}.go`, `d2layouts/d2talalayout/internal/testdata/layout/{large_nested,larger_tree,sequence,simple_container_hierarchy}`
- `src/layout_graph/source_views/coordinate_stages*`
  - `d2layouts/d2talalayout/internal/engine/pipeline.go`, `internal/placement/stages.go`, `lib/{geo,label}`
- `src/source_engine/projection*`
  - `d2layouts/d2talalayout/{patch,result_validate}.go`
- `src/layout_graph/{route_jitter,source_views/dejitter}.rs`
  - `d2layouts/d2talalayout/internal/placement/{dejitter,tuning}.go`
- `src/layout_graph/route_port.rs`
  - `d2layouts/d2talalayout/internal/routing/swap_ports.go`
- `src/layout_graph/source_views/route_stage*`
  - `d2layouts/d2talalayout/internal/routing/{cluster_route_guard,coordinator,cost,edge_simplify,fan_ports,route_stage_guard,standalone_route_guard,swap_ports,tunnel,work}.go`, `lib/geo/point.go`
- `src/layout_graph/source_views/combine*`
  - `d2layouts/d2talalayout/internal/packing/{combine,combine_snapshot,guard,score}.go`, `internal/layoutgraph/{graph,edge,topology_preflight}.go`, `internal/labelgeom/arrowhead.go`, `lib/{geo,label}`, `d2target/d2target.go`
- `src/layout_graph/source_trees*`
  - `d2layouts/d2talalayout/internal/trees/{layout,preprocess_helpers,types,domain_test}.go`, `internal/layoutgraph/{node,tree,tree_access}.go`
- `src/layout_graph/tree_preprocess.rs`
  - `d2layouts/d2talalayout/internal/trees/{layout,preprocess_helpers,types,domain_test}.go`, `internal/layoutgraph/{graph,tree}.go`
- `src/limits*`
  - `d2layouts/d2talalayout/internal/limits/{optimization,work}.go`
- `src/normalize.rs`
  - `d2layouts/d2talalayout/internal/placement/stages.go`
- `src/ovg_seed*`
  - `d2layouts/d2talalayout/internal/routing/{coordinator,cost,geometry,ovg,ovg_fastpath,ovg_node,ovg_resource,ovg_edge_router,ovg_crossing_index,priority_queue,route,slingshot,swap_ports,tunnel,tunnel_test,ovg_test,turns,nudge_channels,shortcut_routes}.go`, `internal/nodeshape/{policy,shape,snappoints,table}.go`, `internal/layoutgraph/{geometry_policy,node}.go`
- `src/layout_graph/ordinary_placement/dejitter.rs`
  - `d2layouts/d2talalayout/internal/{engine/pipeline,placement/dejitter}.go`
- `src/ovg_seed/flat_search/cluster_branching*`
  - `d2layouts/d2talalayout/internal/routing/{cluster_route_guard,cost,cost_test,edge_postprocess_test,postprocess,tuning}.go`
- `src/ovg_seed/flat_search/cluster_search.rs`
  - `d2layouts/d2talalayout/internal/routing/{ovg_edge_router,slingshot}.go`
- `src/ovg_seed/tree_routes*`
  - `d2layouts/d2talalayout/internal/routing/{coordinator,ovg,ovg_test,tree_routes,tuning}.go`
- `src/placement.rs`
  - `d2layouts/d2talalayout/internal/packing/{combine,binpack,bounds,score,guard}.go`, `internal/layoutgraph/node.go`, `internal/placement/{node_placement,stages,tuning}.go`
- `src/placement/repack*`
  - `d2layouts/d2talalayout/internal/packing/{binpack,bounds,guard,score}.go`
- `src/placement/routed_container*`
  - `d2layouts/d2talalayout/internal/packing/{routed_container,binpack,guard}.go`
- `src/placement/routed_inventory.rs`
  - `d2layouts/d2talalayout/internal/packing/guard.go`
- `src/placement_axes*`
  - `d2layouts/d2talalayout/{placement_axes,direction_agreement}.go`
- `src/quality*`
  - `d2layouts/d2talalayout/internal/quality/{scoring,crossings,labels,evaluation_guard,scoring_test}.go`, `internal/layoutgraph/{graph,node,edge}.go`, `internal/labeling/placement.go`, `internal/limits/work.go`
- `src/quality/inspection.rs`
  - `d2layouts/d2talalayout/internal/quality/{inspection,inspection_geometry,inspection_labels}.go`
- `src/route_output.rs`
  - `d2layouts/d2talalayout/{patch,result_validate}.go`, `d2target/d2target.go`, `lib/label/label.go`, `lib/geo/{math,point,route,vector}.go`
- `src/routing.rs`
  - `d2layouts/d2talalayout/internal/loops/loops.go`, `internal/nodeshape/snappoints.go`, `internal/layoutgraph/node.go`, `internal/placement/stages.go`, `d2layouts/d2talalayout/patch.go`, `lib/label/label.go`, `lib/geo/route.go`
- `src/seed_selection*`
  - `d2layouts/d2talalayout/{layout,result,result_validate,seeds_sched,seeds_nosched,adapter_test,candidate_test,refinement_test,result_test,seed_selection_test}.go`, `d2renderers/d2fonts/d2fonts_common.go`
- `src/simplify.rs`
  - `d2layouts/d2talalayout/internal/routing/{edge_simplify,geometry,edge_simplify_safety_test}.go`, `internal/layoutgraph/node.go`
- `src/sizeless*`
  - `d2layouts/d2talalayout/internal/placement/{alignment,centered_neighbors_test,compaction,dejitter,dejitter_test,direct,extracted_kernels_test,equidistance,gapreduction,metrics,moves,node_placement,optimization_guard,optimizer_move,sized_optimizer,sized_optimizer_test,sizeless_optimizer,sizeless_optimizer_test,stages,swap,symmetry,transpose,transpose_test,tuning,types}.go`, `internal/packing/combine.go`, `internal/layoutgraph/{graph,node,geometry_policy,segment_crossing}.go`, `internal/hierarchy/{discovery,placement}.go`, `internal/proximity/hubs.go`, `internal/placementcost/{axis,edge_length,flow_continuity,flow_continuity_test,geometry,graph,symmetry,symmetry_test}.go`, `lib/geo/orientation.go`
- `src/sizeless/refinement/clusters.rs`
  - `d2layouts/d2talalayout/internal/placement/{cluster_connections,cluster_optimization,cluster_optimization_atomicity_test,cluster_optimization_test}.go`, `internal/grouping/clusters.go`, `internal/layoutgraph/cluster.go`
- `src/sizeless/sized_candidates/adjustments.rs`
  - `d2layouts/d2talalayout/internal/placement/{sized_optimizer,transpose}.go`, `internal/layoutgraph/transaction.go`
- `src/sizeless/sized_cost/clusters.rs`
  - `d2layouts/d2talalayout/internal/placementcost/{cluster,edge_length}.go`
- `src/sizeless/sized_cost/label_counts*`
  - `d2layouts/d2talalayout/internal/placementcost/edge_length.go`
- `src/sizeless/sized_cost/obstruction*`
  - `d2layouts/d2talalayout/internal/placementcost/obstruction_bounds.go`
- `src/stress_initialize.rs`
  - `d2layouts/d2talalayout/internal/placement/stress_initialize.go`
- `src/labeling/ordinary/node_captions.rs`
  - `d2layouts/d2talalayout/internal/labeling/{model,placement}.go`, `lib/label/label.go`
- `src/ovg_seed/flat_search/{detours,fan_lanes,labeled_lanes,selected_labels}*`
  - `d2layouts/d2talalayout/selected_routes.go`, `internal/routing/{ordinary_detours,ordinary_fan_lanes,labeled_lanes,selected_label_clearance}.go`
- `src/compound.rs`
  - `d2layouts/d2talalayout/internal/engine/pipeline.go`, `internal/routing/graph_stage.go`
- `src/layout_graph/compound_placement*`
  - `d2layouts/d2talalayout/internal/placement/node_placement.go`, `internal/layoutgraph/{graph,layout,node}.go`, `internal/proximity/{common_uncle,common_uncle_test,proximity_test}.go`
- `src/layout_graph/compound_placement/orientation.rs`
  - `d2layouts/d2talalayout/internal/placement/direct.go`
- `src/ovg_seed/ports*`
  - `d2layouts/d2talalayout/internal/nodeshape/{policy,shape,snappoints,table}.go`, `internal/layoutgraph/node.go`, `lib/shape/{shape_step,shape_cylinder}.go`
- `src/ovg_seed/flat_search/shape_trace*`
  - `d2layouts/d2talalayout/internal/routing/trace.go`, `lib/shape/{shape,outline,shape_diamond,shape_hexagon,shape_circle,shape_oval,shape_cylinder,shape_step}.go`, `lib/svg/path.go`
- `src/balance/fixed_ports*`
  - `d2layouts/d2talalayout/internal/routing/{postprocess,port_interior_balance,edge_simplify}.go`, `internal/quality/{inspection,inspection_geometry,crossings}.go`
- `src/routing/shaped_loops.rs`
  - `d2layouts/d2talalayout/internal/loops/loops.go`, `internal/routing/trace.go`
- `src/ovg_seed/flat_search/reorder_duplicates.rs`
  - `d2layouts/d2talalayout/internal/routing/{coordinator,reorder_duplicates_test}.go`

## Go standard library

The scaled hypotenuse arithmetic in `src/layout_graph/source_views/scoring/flow.rs`
follows Go 1.27.4 `math.Hypot`, copyright 2010 The Go Authors, under
[BSD-3-Clause](LICENSE-GO). [Go source](https://go.googlesource.com/go/+/refs/tags/go1.27.4/src/math/hypot.go).

`src/go_sort/stable.rs` adapts Go 1.27.4's
`src/slices/zsortanyfunc.go`, copyright 2022 The Go Authors, under
[BSD-3-Clause](LICENSE-GO).

`src/ovg_seed/flat_search/reorder_duplicates/go_sort.rs` adapts Go 1.27.4's
`sort.Slice` implementation for duplicate-route ordering, copyright 2022 The Go
Authors, under BSD-3-Clause. [Go sorting source](https://go.googlesource.com/go/+/refs/tags/go1.27.4/src/sort/zsortfunc.go) ·
[LICENSE-GO](LICENSE-GO).

`src/go_rand/fixture_pcg.rs` adapts Go 1.27.4’s `math/rand/v2` for test fixtures.
Copyright 2009, 2023 The Go Authors, under [BSD-3-Clause](LICENSE-GO).
[Go source](https://go.googlesource.com/go/+/refs/tags/go1.27.4/src/math/rand/v2/).

`src/go_rand/fixture_legacy*` adapts the seeded test-fixture stream from
Go 1.27.4 `math/rand`, copyright 2009 The Go Authors, under
[BSD-3-Clause](LICENSE-GO). [Go source](https://go.googlesource.com/go/+/refs/tags/go1.27.4/src/math/rand/).

The scanned pointer-slice capacity arithmetic in
`src/layout_graph/source_views/route_stage/point_capacity.rs` follows Go 1.27.4
`src/runtime/{slice,msize}.go` and `src/internal/runtime/gc/{malloc,sizeclasses}.go`.
See [LICENSE-GO](LICENSE-GO).

The oval sizing math in `src/layout_graph/source_views/shape_fit/go_math.rs`
adapts Go 1.27.4 `math/{atan,atan2,sin}.go`, copyright 2009 and 2011 The Go
Authors, under [BSD-3-Clause](LICENSE-GO). The approximations and coefficients
originate in the Cephes Math Library Release 2.8, copyright 1984, 1987, 1989,
1992, 2000 Stephen L. Moshier, available for free use without support or guarantee.
[Go source](https://go.googlesource.com/go/+/refs/tags/go1.27.4/src/math/) ·
[Cephes source](https://www.netlib.org/cephes/).

The authored CSS alpha parser follows the parsing grammar of
mazznoer/csscolorparser 0.2.0, copyright (c) 2020 Nor Khasyatillah, under
the MIT license in `LICENSE-CSSCOLORPARSER`.
