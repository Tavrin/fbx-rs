# Legacy FBX construction

## Inspect an older export

Use `scene.settings().version()` for the logical document version.
For takes without numeric source IDs, pass a binding from
`scene.animation_layers()[i].bindings` to `scene.evaluate_binding(None, binding, time)`.
Check `scene.warnings()` and `scene.unsupported()` after conversion.

Version 0.1.5 adds the following compatibility fixes.

- A CR, LF or CRLF can separate records. A comma on the following line
  continues the current property list. Quoted strings keep their line breaks.
- Ignore placeholder vertices on typed legacy models such as MotionBuilder
  camera switchers. A plain model can still carry an inline mesh.
- An empty `Normals:` list in a legacy Blender export allows normals to be
  generated. For edge-only geometry check `mesh.faces()` because
  `mesh.triangles()` can be empty. See [the normal tests](../tests/legacy_normals.rs).
- MotionBuilder tracks can point to an implicit `Timeline::Edit root`.
  The importer retains the track and omits that missing editor link.
  The record still counts towards `max_connections`.
- To select a reader by version, see the [fallback example](../README.md#version-fallback).

### Inline materials in FBX 5.8

Some 3ds Max exporters put `Material` records directly under a root-level
`Model`. Since 0.1.5 these definitions populate the node and mesh material
lists in declaration order. Slots are local to each model, even if names
repeat. Inline definitions have no numeric source ID.

`MaterialAssignation` selects the mapping. For `ByPolygon`, entry `i` of
`Materials` selects a zero-based slot for face `i`. `AllSame` uses the first
entry for every face. Missing or out-of-range entries select slot zero.
Extra entries beyond the final face are ignored.

The material maps use `AmbientColor`, `DiffuseColor`, `SpecularColor`,
`EmissiveColor` and `Shininess`. Use `Material::shading_model()` for the
authored shader name. `Material::source_property` retains `Alpha` and
`Reflectivity` as scalars for the application to interpret.
See [the generated slot tests](../tests/inline_materials.rs).

## Construction rules

The source reference is ufbx 0.23.1, hash-pinned in
[`reference/pins.json`](../reference/pins.json). The implementation preserves
source DOM nodes and translates the older scene layout into the existing scene
model. It applies the same import options as the 7.x path.

- **Names and connections.** `ufbxi_read_object` and `ufbxi_read_connections`
  use complete type/name strings before version 7000, including the reversed
  `Name\0\x01Type` binary spelling. `Model::Scene` denotes the implicit root.
  The Rust index uses bounded, sorted borrowed-name lookups rather than exposing
  generated numeric identifiers as authored IDs. Optional public source IDs
  are `None`; integer-only animation and unsupported-record ID fields use zero
  when the source format has no numeric ID. `Scene::evaluate_binding` evaluates
  a legacy animation target through its retained binding;
  `Scene::evaluate_property` requires an authored numeric source ID.
- **Model attributes.** `ufbxi_read_synthetic_attribute` creates the embedded
  mesh, camera, light, bone or empty before reading its model. Properties in
  `ufbxi_node_prop_names`, and user properties, stay on the model; the others
  belong to the attribute. Property connections and skin connections are
  redirected to the attribute as in `ufbxi_resolve_connections`. A
  `CameraSwitcher` model creates a camera-switcher attribute, rather than an
  unknown element, as in `ufbxi_read_synthetic_attribute`. Sibling nodes,
  including explicit root children, follow creation order after helper priority
  (`ufbxi_cmp_node_less`).
- **ASCII tokens and retained strings.** `ufbxi_ascii_next_token` skips
  whitespace before values, so a `Key:` array may start on the following line;
  a following name token still starts a new node when the value list is empty.
  `ufbxi_is_raw_string` retains the raw `SceneInfo` name under
  `SceneGenericPersistence` without creating a UTF-8 string view.
- **Takes.** `ufbxi_read_take` generates a stack and `BaseLayer` per take and
  synthesizes local/reference time properties. `ufbxi_read_take_prop_channel`
  flattens `Transform/T`, `/R`, `/S` to local translation, rotation and scaling.
  Component defaults survive even when they have no curve.
- **Keys.** `ufbxi_read_take_anim_channel` interprets the heterogeneous `Key`
  array: times, values, interpolation characters, slope modes and weight modes.
  Missing or non-positive `KeyVer` selects 4004 before version 6000 and 4005
  from version 6000, matching the reference fallback.
  It carries incoming slopes/weights to the next key, calculates automatic
  slopes with the same rules as the reference, and retains single-precision
  tangent handles. Curve bounds use `ufbxi_min_real`/`ufbxi_max_real` operand
  order: minimum keeps the second operand on equality, maximum the first,
  including their signed-zero bits. Legacy canonical sampling uses seconds neighbours and
  segment fractions; tick neighbours require an authored integer `KeyTime`
  array, as in `reference/canon.c:add_curve_samples`.
- **Properties and defaults.** `ufbxi_read_properties` prefers `Properties70`,
  then reads `Properties60` with its shorter property header. Templates remain
  a separate defaults chain. `ufbxi_read_legacy_settings` supplies frame rate
  properties from older settings blocks.
- **Geometry and deformers.** The 6.x path reads model-local layer elements
  through the same conversion as separate geometries. Nested `Shape` records
  create blend deformers, channels and targets as in
  `ufbxi_read_synthetic_blend_shapes`; pose references use names. The 5.8 root
  layout follows `ufbxi_read_legacy_model` and `ufbxi_read_legacy_mesh`, including
  scalar arrays, normal mapping and `GeometryUVInfo`.
- **Texture layers.** `ufbxi_read_mesh` records legacy texture-slot layers.
  `ufbxi_finalize_scene` resolves those slots through mesh/instance texture
  connections and patches otherwise untextured materials in material/property/slot
  order. `ufbxi_cmp_connection_less` stably groups connections by endpoint and
  property; `ufbxi_fetch_dst_elements` keeps the resulting source sequence.
  Texture slot numbers index that connection order, which can differ from
  texture object creation order. The authored connection records remain intact.
- **Reported axes.** `ufbxi_update_scene_settings` reconstructs source axes
  from `CoordAxis`, `UpAxis`, `FrontAxis` and their signs. Public scene settings
  report the converted target axes instead; the comparator requires an exact
  property-based proof for this documented distinction.
- **Versions.** `ufbxi_read_header_extension` reconciles old binary container
  versions with the declared pre-6000 document version. A physical 3000
  container declaring 5800 is supported; a logical document older than 5800
  remains rejected.
- **Byte order.** Binary headers, scalar words and compressed/uncompressed
  array words use the declared byte order. Old heterogeneous key arrays use
  the same scalar decoder; no little-endian assumption is introduced.

The bounded conversion and fixtures are in `src/legacy.rs`,
`src/scene_animation.rs` and `tests/fbx6.rs`. `fuzz/make_legacy_seeds.py` generates
self-authored seeds for both byte orders, compressed geometry, mixed key
storage and the old root layout. Fuzz campaigns are a separate pre-release step.

`reference/compare_corpus.py` compares validated full streams, including
animation, deformers, evaluated samples and the `order` section, and separately
checks the public scene. Each receipt retains the input hash, producer exit
codes, exact first differences and the proof for every accepted retained-DOM
mutation. See [VERIFICATION.md](VERIFICATION.md) for qualification results.
