# Changelog

All notable changes to this crate are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the crate uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- Include an import revision in the cache key so older development
  sidecars cannot return stale blend weights after extrapolation changes.
- Cache format 2 retains geometric transforms and incomplete binding information for pose sampling. Rebuild older sidecars from the original FBX.
- Sample world-space control points with `Scene::deformed_positions` and
  `DeformError`. Apply blend shapes before linear, rigid, dual-quaternion
  or per-point blended skinning. Try the rotating pivot with
  `cargo run --example skin_pose` or open Twist and Sail in the Inspector.

- Read constraint targets, weights, axis masks, offsets and animation
  bindings using `constraints::read`. Evaluate supported FBX 7.x constraints
  and bake local transforms at chosen times using `constraints::Solver`.
  The normal scene evaluator and sidecar cache keep their existing behavior.
- Solve full-axis aim and two- or three-segment single-chain IK with
  `constraints::Solver`. Run `cargo run --example constraints -- --bake --arm`
  to sample a pointer tracking the tip of an animated arm.
- Browse the Inspector hierarchy, select an instance, highlight its material
  slots and scrub rigid animation. The new Turbine sample includes two clips.
  The offline ZIP contains a standalone HTML file and an optional local launcher.

- Tessellate untrimmed NURBS and uncapped polynomial patches into indexed
  geometry and sample NURBS curves. The new `nurbs` module reads a syntax
  document independently of scene conversion. Run `cargo run --example nurbs`
  for a generated OBJ. The ordinary loader also reports `Geometry/Patch` in
  `Scene::unsupported`.

- Add a WebAssembly example with a local file picker, mesh preview, worker
  import, animation sampling and Chromium tests. The browser dependencies
  live in a separate example workspace.
- Add `cache` and `Scene::write_cache` for a versioned, disposable binary
  sidecar (`fbx-rs-scene-cache/2`) of a loaded scene. `cache::read` returns the
  scene only when the key (format version, crate version, load options, limits
  and a caller-supplied digest of the source file) matches byte for byte. Any
  other key is a typed miss, and truncated or malformed bytes are `Corrupt`.
  Reads are bounded by `Limits::max_allocation`. Writing a read scene back
  reproduces the sidecar bit for bit. Existing 0.1.4 development sidecars
  miss on the crate version and must be rebuilt from source.
- Add `Scene::import_report()` to inspect the axis and unit conversion applied
  (source and target axes and units, geometry scale, root rotation, mirror
  axis), generated scale helper nodes, baked geometric transforms, per-mesh
  degenerate triangles, boundary and non-manifold edges, skipped point and
  line faces, generated normals and missing UVs, and material texture links
  with embedded, file name and unresolved flags.
- Add the optional `meshoptimizer` feature (off by default) with
  `Mesh::to_meshopt()` for validated 32-bit positions, normals, UVs and signed
  tangents, welded where every emitted attribute is bitwise equal, with
  degenerate triangles dropped and the triangle list grouped by material
  slot. Views for meshoptimizer-rs 0.2 positions and attributes, and the
  `meshopt_lod` example (attribute-aware simplification on an FBX file).
- Report inconsistent or non-finite mesh data through `MeshDataError` and
  `Error::MeshData`.

### Changed

- Speed up first loads of binary rigs. Read standard animation keys
  and XYZ channel defaults without reconstructing temporary objects.
  Reuse a bounded amount of decompressed animation data during a load.
  Identical compressed key arrays can reuse validated bytes. Standard XYZ
  defaults go directly into the animation property table.
  Mesh extraction also reuses the validated object order. The public scene
  and cache format stay the same.
- Lower peak memory of `load` on node-heavy files. Element connections are
  kept in one shared table, element keys are formatted on demand, and the DOM
  and node projections are freed as soon as publication no longer reads them.
- Improve loading speed. Each property list is decoded once
  per load and later reads copy it. Template defaults used by animation
  evaluation are stored once per template instead of once per object. ASCII
  integers and short decimals skip the general number parser when the result
  is provably identical. Binary words are read as fixed-width integers. One
  decompressor is reused per document.
- The load optimizations used 23.6% fewer instructions on the fixed corpus
  before the 0.1.5 compatibility changes. See
  [the performance report](docs/LOAD-PERFORMANCE.md) for stage attribution,
  reference comparisons and remaining performance limits.

### Fixed

- Extrapolate blend shapes through the base mesh when a channel crosses
  zero and its targets all lie on one side. This preserves negative
  shape weights in Maya and Blender animations.

## [0.1.5] - 2026-12-30

### Added

- `load_detailed` reports `Error::UnsupportedVersion { version }` for recognized
  unsupported input versions. Existing loaders retain their parse errors.

### Changed

- Generate missing normals with one in-place edge sort and a linear pass
  to restore corner order. This removes the second sort, its temporary
  storage and a copy of the position indices.

### Fixed

- Preserve per-instance geometry transforms for shared meshes in the
  loaded scene and evaluated poses. Child nodes inherit the node transform
  without the attachment offset.
- Import inline materials from pre-6.0 models with their local face slots,
  authored colors, shininess and shader names. Keep `Alpha` and `Reflectivity`
  accessible through `Material::source_property`.
- Ignore placeholder vertices on typed legacy models such as MotionBuilder
  camera switchers. A plain model can still carry an inline mesh.
- Keep MotionBuilder timeline tracks when their editor root is implicit.
  The missing editor link is omitted from the scene graph.
- Load plain `String` and `KString` paths in unknown encodings. Keep
  non-UTF-8 bytes in `value_blob` and leave `value_str` empty.
- Read length-checked single-field binary metadata and UTF-8 string values
  from Revit and MotionBuilder files. Preserve qualified object names.
- Accept empty legacy normal lists from Blender and keep creator metadata
  consistent across line endings.
- Read ASCII records with CR, LF or CRLF line endings, including comments
  and child blocks on a separate line. Preserve line breaks inside strings.
- Ignore nested ASCII metadata named `FBXHeaderExtension`. In old binary
  containers, read the logical version from its own integer field only,
  including 16-bit integers. Empty fields can no longer borrow a sibling value.
- Reject impossible binary property counts and truncated ASCII array lengths
  before reserving their buffers. Check the property limit before ASCII arrays.
- Sort baked properties in place without allocator scratch, preserving object
  and property order.
- Propagate allocation and resource-limit refusals from mesh conversion instead
  of returning a scene with an empty mesh. Invalid geometry still loads with
  conversion warnings. See `load` and `Scene::warnings`.

## [0.1.4] - 2026-11-01

### Added

- Add `Scene::element_count()`, an exact O(1) canonical-element total after
  synthesis, including opaque kinds and generated helper/blend-shape objects.

### Changed

- Reduce load memory by retaining validated binary animation-curve and value
  source ranges, restoring one object at a time, packing binary connections,
  reusing the compact DOM child index, storing node transforms and adjustments
  sparsely, reserving exact element/connection capacities, and permuting
  elements in place. Custom curve children retain the complete syntax subtree.
- Share the `Limits::max_allocation` buffer envelope across load phases, with
  charge/refund accounting for scratch buffers and restored data. Document
  conservative charges and the input/allocator/process-memory exclusions.

## [0.1.3] - 2026-10-31

### Added

- Add legacy FBX construction for name-based connections, embedded model
  attributes, Properties60, Takes and heterogeneous animation keys, older
  geometry layouts and both binary byte orders. Qualification is recorded in
  `docs/VERIFICATION.md`; the construction rules are in `docs/LEGACY.md`.
- Add a full-scene corpus comparison with strict typed list order, per-file
  receipts and proved retained-DOM mutation checks, plus authored legacy
  regression fixtures and reproducible fuzz seeds.

### Fixed

- Finish legacy loading with multiline key arrays, raw persistence names,
  camera switcher attributes, creation-ordered children, connection-ordered
  texture slots and exact signed-zero animation bounds. All 24 legacy corpus
  files and seven authored fixtures pass the full comparison, including order;
  the 316 modern files and 48 baked streams remain equal.
- Triangulate converted mesh positions and corner winding, preserving ufbx's
  diagonal rounding, ear selection and triangle order after axis/unit conversion.
- Resolve Arnold and OSL standard surface shader bindings into public PBR maps,
  including semantic texture attachments, values and material features.
- Preserve Arnold procedural-texture input file links, baked geometric-property
  resets and display-layer records in the canonical comparison.

## [0.1.2] - 2026-10-31

### Added

- Make every allocation on the default loading and evaluation paths fallible,
  including converter graphs, geometry, materials, deformers and ordered
  property indexes. Allocator refusal returns typed `Error::Allocation`.
  Real allocator sweeps cover ASCII/compressed binary load, evaluation, bake
  and error reporting; see `docs/VERIFICATION.md` for the contract boundary.
- Materials retain computed feature flags, authored/template source properties,
  and every texture attachment. Textures expose ordered layers and flattened
  file-texture links.
- `Scene::bake_animation()` adds bounded, independently reduced transform and
  property channels, tick-based start trimming and original stack durations.
  Baked streams match ufbx on the tested inputs and option sets; see the
  verification notes.
- `Limit` and `Error::LimitExceeded(Limit)`: a refusal caused by a `Limits`
  field now names that field (`Limit::field()`) instead of a free-text message.
  `Error::InputTooLarge` still reports `max_input_bytes`.
- `Limits` gains `max_meshes`, `max_layers`, `max_face_vertices` and
  `max_triangulation_work`. They were fixed constants on the load path, so every
  limit that can reject a file is now a `Limits` field.

### Changed

- Raised the `Limits` defaults so production-size exports load: `max_input_bytes`
  1 GiB (was 256 MiB), `max_nodes` 16,777,216 (was 1,048,576), `max_properties`
  33,554,432 (was 4,194,304), `max_array_elements` 134,217,728 (was
  67,108,864), `max_decompressed_bytes` 1 GiB (was 256 MiB), `max_allocation`
  4 GiB on 64-bit targets (was 512 MiB), `max_objects` 4,194,304,
  `max_connections` 8,388,608. A 355 MiB scene with 7.5 million DOM nodes loads
  in 16 s with a peak resident size of 3.8 GiB; the two Bistro interiors (40 and
  46 MiB) peak at 487 and 553 MiB. Peak resident size on the production files
  measured 10.9 to 12.2 times the input size, and each conversion stage charges
  at most `max_allocation`. Lower the fields for untrusted input.
  `Limits` has new fields, so struct-literal construction without
  `..Limits::default()` no longer compiles.
- `Limits::max_array_elements` is documented as the total over every array in
  the document, which is what the parser has always enforced.

### Fixed

- A layer element with a mapping mode the reader does not know, such as
  `ByControlPoint` on a normal layer, no longer fails the whole mesh. ufbx 0.23.1
  has no `ByControlPoint` alias: `ufbxi_read_vertex_element` accepts only
  `ByPolygonVertex`, `ByVertex`/`ByVertice`, `ByPolygon` and `AllSame`
  (ufbx.c:12797 and 12872) and ignores any other mapping with a warning
  (ufbx.c:12850 and 12903, `ufbxi_warn_polygon_mapping`), so the layer element is
  dropped and the mesh loads. fbx-rs now does the same for normals, tangents, UV
  sets, colors, materials and smoothing.
- A layer element whose `ReferenceInformationType` is not `Direct`, `Index` or
  `IndexToDirect` no longer fails the whole mesh, and a missing label no longer
  does either. ufbx 0.23.1 never reads the label (the string does not occur in
  ufbx.c): `ufbxi_read_vertex_element` indexes a layer exactly when the layer
  has an index array (ufbx.c:12743). fbx-rs does the same for a missing or
  unrecognised label; a recognised label keeps its existing meaning.
- Triangulation no longer charges the allocation budget quadratically: a mesh of
  160,000 quads was refused under a 4 GiB `max_allocation` because every polygon
  grew the output by exactly its own size and the budget charges the vector's
  whole old capacity on each growth. The output now grows geometrically.
- Reading the properties of one object cost time proportional to the whole
  document (a 7.5 million node file took longer than 20 minutes). A per-document
  index of children makes it proportional to the object's own nodes; output is
  unchanged on the corpus.
- Every `Scene` list now has the order ufbx 0.23.1 exposes, and the order is
  documented as part of the public contract (crate documentation, "Order of the
  lists"). Objects keep file order instead of source-ID order (`materials`,
  `meshes`, `textures`, `cameras`, `lights`, bones, deformers, poses and the
  animation stacks, layers, values and curves), and `nodes` are sorted by depth,
  parent position, scale helpers first, then file position. Node indices in
  `evaluate`, `evaluate_transform` and `BakedNode::node` follow the new order.
  This changes the indices of existing scenes: stored indices from 0.1.1 do not
  carry over.
- `bake_animation` now matches ufbx for scale helpers: baking a helper also
  bakes its otherwise unanimated sibling nodes, dependants are resampled at the
  helper's baked keys and evaluated from them, nodes are baked in node order and
  baked properties are ordered by object.

- A node with no parent connection is a child of the root, as in ufbx
  (`ufbxi_finalize_scene`, ufbx.c:18938): its descendants were one level too
  shallow, so `Scene::nodes()` could list them before shallower nodes. Found by
  the `load` fuzz target.

### Verification

- `fbx-parity dump-scene --max-output 0`, `fbx-parity sections` and
  `reference/compare_large.py` compare whole canonical streams of production-size
  files section by section (the 8 GiB output cap no longer stops the Bistro
  interiors); see `docs/VERIFICATION.md`. They exposed that the canonical dump
  walked animation curves, evaluated nodes, skins and morph channels in the
  public list order instead of the canonical element order of `reference/canon.c`;
  the public lists were already correct, so only the parity dump changes.
- The canonical stream ends with an `order` section recording each typed list,
  and `reference/compare_order.py` and `reference/compare_bake.py` compare list
  and bake order. The earlier "316/316 bit-exact" claim compared values by
  identity only; see `docs/VERIFICATION.md` for what it did and did not cover.

## [0.1.1] - 2026-10-30

### Added

- Bones, bind/rest poses, skin deformers and clusters with all control-point
  weights, skinning methods and dual-quaternion blend factors.
- Blend-shape channels with sparse position/normal offsets and in-between targets.
- Animation stacks, layers, property bindings and curves with constant, linear
  and weighted cubic interpolation, tangent reconstruction and extrapolation.
- Scene, transform and property evaluation, including blend-shape weights and
  skin matrices.

### Changed

- Bound deformer and animation allocations, traversal and sorting work;
  index connection, pose, cluster and mesh lookups.

### Fixed

- Reject oversized sparse indices, invalid or missing pose IDs, malformed
  deformer counts, unsorted or nonfinite curve times, invalid curve attribute
  counts and excessive key counts.
- Preserve unknown source axes when global axis properties are absent.

### Deliberate differences from ufbx

- Keep Blender per-offset weights in the same order as sorted sparse offsets,
  preserving each weight's association with its vertex.
- Reject animation-connection cycles, including disconnected cycles and self-links.

[Unreleased]: https://github.com/Tavrin/fbx-rs/compare/v0.1.5...HEAD
[0.1.5]: https://github.com/Tavrin/fbx-rs/compare/v0.1.4...v0.1.5
[0.1.4]: https://github.com/Tavrin/fbx-rs/compare/v0.1.3...v0.1.4
[0.1.3]: https://github.com/Tavrin/fbx-rs/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/Tavrin/fbx-rs/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/Tavrin/fbx-rs/compare/v0.1.0...v0.1.1
