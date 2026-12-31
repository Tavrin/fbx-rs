# fbx-rs

[![Try it in your browser](https://raw.githubusercontent.com/Tavrin/fbx-rs/main/examples/browser/try.svg)](https://tavrin.github.io/fbx-rs/)
[Download the public offline inspector](https://tavrin.github.io/fbx-rs/FBX-Inspector.zip) · [Build this version](examples/browser/README.md)

Load FBX scenes in pure Rust for a game importer, an asset inspector or an
animation tool. An owned `Scene` gives you meshes, materials, lights, cameras,
skins, blend shapes and animation. Use the same loader in native Rust and a browser worker.
[Build the development Inspector](examples/browser/README.md) to search the
hierarchy, isolate a mesh instance, highlight its material slots and preview
rigid, skinned and blend-shape animation. Choose **Twist** to compare linear,
dual-quaternion and blended skinning on one animation. Open the generated `FBX-Inspector.html` directly in a modern
browser. Files stay local and the Inspector works offline.

| Task | Start with |
|---|---|
| [Load a file and count triangles](#load-a-scene) | `load`, `Scene::nodes`, `Node::mesh`, `Mesh::triangles` |
| [Load a browser File or Blob](examples/browser/README.md) | `readScene(file)`, `wasm32-unknown-unknown`, module worker |
| [Check a file before importing](#file-compatibility) | `syntax::supported_version`, `syntax::parse` |
| [Handle partial conversions and limits](#warnings-and-limits) | `Scene::warnings`, `Scene::unsupported`, `load_with_limits` |
| [Read materials and metadata](#materials-and-metadata) | `Material::source_property`, `Scene::evaluate_property` |
| [Read weights or sample a pose](#reading-skins-and-animation) | `Mesh::skin_deformers`, `Scene::evaluate`, `Scene::deformed_positions`, `Scene::bake_animation` |
| [Read and sample FBX constraints](docs/CONSTRAINTS.md) | `constraints::read`, `Solver::evaluate` and `Solver::bake` (0.1.6-dev) |
| [Convert NURBS and patches to triangles](#nurbs-surfaces-patches-and-curves) | `nurbs::surfaces`, `nurbs::patches` and `nurbs::curves` (0.1.6-dev) |
| [Select a fallback by version](#version-fallback) | `load_detailed` and `Error::UnsupportedVersion` (0.1.5) |
| [Inspect conversions, cache a scene or build LODs](#development-branch) | `Scene::import_report`, `cache::read`, `Mesh::to_meshopt` (0.1.6-dev) |

## Install

```toml
[dependencies]
fbx-rs = "0.1.4"
```

See the [published API](https://docs.rs/fbx-rs/0.1.4/fbx_rs/).
Examples marked 0.1.5 or 0.1.6-dev use unreleased APIs. To try them, use
`fbx-rs = { path = "../fbx-rs" }` with this checkout.
[llms.txt](llms.txt) maps tasks to source files, examples and tests.

## Development branch

The following APIs are available in 0.1.6-dev.

- Inspect coordinate conversion, generated helpers, mesh issues and texture
  links with `scene.import_report()?`.
- Cache repeated imports with [`cache::CacheKey::new`](src/cache.rs),
  `scene.write_cache` and `cache::read`. Supply a digest of the source bytes
  and the same options and limits. The key also includes the crate version.
  Sidecars from 0.1.4 builds return `ReadError::Miss(MissReason::Key)`.
  Reload the original FBX and replace the sidecar on a miss.
- Enable the optional `meshoptimizer` feature for `Mesh::to_meshopt`. It
  validates finite attributes, welds identical corners and groups triangles
  by material slot. Try [the LOD example](examples/meshopt_lod.rs) with
  `cargo run --example meshopt_lod --features meshoptimizer -- model.fbx`.

For animated binary FBX, `load` reads common key arrays directly and
reuses decompressed values during import. It works on the first load,
before a sidecar exists. See [loading animated scenes](docs/LOAD-PERFORMANCE.md#loading-animated-scenes)
for the supported layouts, memory budget and comparison method.

## Load a scene

```no_run
use fbx_rs::{load, LoadOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bytes = std::fs::read("model.fbx")?;
    let scene = load(&bytes, &LoadOptions::default())?;
    for warning in scene.warnings() {
        eprintln!("{warning}");
    }
    for item in scene.unsupported() {
        eprintln!("Skipped {:?}", item.kind);
    }
    for node in scene.nodes() {
        if let Some(index) = node.mesh() {
            let mesh = &scene.meshes()[index];
            println!("{} has {} triangles", node.name(), mesh.triangles().len() / 3);
        }
    }
    Ok(())
}
```

Each triangle contains three **polygon-corner indices**. For corner `i`,
`mesh.positions().indices()[i]` selects a control point in
`mesh.positions().values()`. To preserve seams, read `mesh.positions().get(i)`
and `set.uv().get(i)` at the same corner for each set in `mesh.uv_sets()`.
`mesh.faces()` also includes faces with fewer than three corners. List order
follows the [crate's ordering rules](https://docs.rs/fbx-rs/0.1.4/fbx_rs/#order-of-the-lists).

When a mesh has no authored normals, `load` generates them from the face
and edge smoothing information. Check `mesh.generated_normals()` for the
source of the data. To compare importers on these assets, enable normal
generation, coordinate conversion and triangulation in both and time the
whole operation. A parser-only time leaves those steps out.

Use `node.geometry_to_world().transform_point(position)` for a point on
a mesh instance. For a sampled pose, use the corresponding evaluated node’s
`geometry_to_world` matrix. Use `node_to_world` for the node itself and its
children. **In 0.1.5** — Two nodes sharing one mesh can now have distinct
geometric offsets. The loader keeps those transforms on the attachments,
so the nodes can share a vertex buffer.

The default import uses right-handed Y-up coordinates and metres. Other target
axes or units return `Error::UnsupportedOptions`.

## File compatibility

The reader accepts ASCII and both binary byte orders. To check a known version
number, call `fbx_rs::syntax::supported_version(version)`. For a file, inspect
`scene.settings()` for `version()`, `is_ascii()` and `creator()` after loading.
[probe_syntax.rs](examples/probe_syntax.rs) shows how to read the node and
property tree with `syntax::parse` independently of scene conversion.

| FBX document version | Reader |
|---|---|
| 5800–6999 (5.8 and 6.x) | Supported |
| 7000–7099 (7.0) | Unsupported |
| 7100–7700 (7.1 through 7.7) | Supported |
| Below 5800 or above 7700 | Unsupported |

A leading ASCII version comment takes precedence over `FBXHeaderExtension`.
A legacy binary container numbered 3000 can declare a 5800 document.
See [legacy FBX](docs/LEGACY.md) for old headers and name-based bindings.

**In 0.1.5** — The ASCII reader handles LF, CRLF and CR record separators.
An empty legacy `Normals:` list counts as missing normals. Check
`mesh.generated_normals()` to identify generated data. The reader also
retains MotionBuilder timeline tracks with an implicit editor root.
For 5.8 files, [inline materials](docs/LEGACY.md#inline-materials-in-fbx-58)
keep their model-local slots, including unused slots and repeated names.

## NURBS surfaces, patches and curves

As of 0.1.6-dev, convert FBX control nets to indexed triangles, normals
and UVs in pure Rust. Try the [OBJ example](examples/nurbs.rs) on a generated
quarter cylinder, then set the number of segments per knot span on a file.

```sh
cargo run --example nurbs > quarter.obj
cargo run --example nurbs -- model.fbx 8 > geometry.obj
```

```no_run
# fn main() -> Result<(), Box<dyn std::error::Error>> {
use fbx_rs::{nurbs, syntax};

let bytes = std::fs::read("model.fbx")?;
let doc = syntax::parse(&bytes, &syntax::Limits::default())
    .map_err(|error| format!("{error:?}"))?;
let limits = nurbs::Limits::default();
for surface in nurbs::surfaces(&doc, &limits)? {
    if surface.is_trimmed() {
        continue;
    }
    let mesh = surface.tessellate([8, 4], &limits)?;
    for [a, b, c] in mesh.triangles {
        let points = [a, b, c].map(|i| mesh.positions[i as usize]);
        println!("{points:?}");
    }
}
# Ok(()) }
```

Use `nurbs::patches` for polynomial surfaces and `nurbs::curves` for rails
or paths. All three readers operate independently on one parsed document.
Each mesh index selects a position, normal and UV. Each curve returns an
ordered polyline. Set `nurbs::Limits` to bound memory, detail and work.

These objects stay in source geometry space. Apply coordinate conversion and
instance transforms when joining them with a loaded scene. The scene and its
cache keep their existing mesh lists. See [surface conventions and checks](docs/NURBS.md)
for supported Patch types, knot parameters, seam handling and trim diagnostics.

## Constraints and sampled motion

Use [the constraints example](examples/constraints.rs) to inspect driven nodes,
targets, weights and offsets. Add `--bake` to sample supported position,
rotation, scale, parent, aim and single-chain IK constraints as local
transforms. Try `--bake --arm` to see an animated handle move a two-segment
arm while a pointer tracks the tip.

```sh
cargo run --example constraints -- --bake
cargo run --example constraints -- --bake --arm
cargo run --example constraints -- scene.fbx
```

Read the graph from `syntax::parse` with `constraints::read`. Bind it to a
scene loaded from the same bytes with `constraints::Solver::new`. The
[constraint guide](docs/CONSTRAINTS.md) explains the coordinate conventions,
which rigs can be sampled and how to handle other rules.

## Warnings and limits

Check `scene.warnings()` even on success. A malformed layer can leave an empty
mesh with a conversion warning. `scene.unsupported()` identifies objects such
as NURBS geometry, caches, constraints and audio that the ordinary loader
leaves out. The separate `nurbs` and `constraints` readers work from the
syntax document and keep the default scene and cache behavior unchanged.

For untrusted input, use `load_with_limits(&bytes, &options, &limits)`. Set
`Limits::max_input_bytes` and `max_allocation` to fit your application. An
oversized input returns `Error::InputTooLarge`. For `Error::LimitExceeded(limit)`,
`limit.field()` identifies the setting. The defaults accommodate large scenes.

**In 0.1.5** — Mesh conversion propagates allocation and resource refusals
as errors. Treat these separately from recoverable geometry warnings.

## Materials and metadata

Use `material.features()` for material settings and
`material.source_property(b"Opacity")` for the authored value with template
fallback. `material.textures()` includes unmapped attachments.
`Texture::layers()` preserves blend modes and alpha. `file_textures()` lists
unique file texture indices. Paths are returned as written. Your application
handles external files and image decoding.

For face `i` on a mesh with materials, `mesh.face_material()[i]` gives the
slot. Use `mesh.materials()[slot as usize]` to index `scene.materials()`.
For example, `material.fbx_map("diffuse_color")` returns the diffuse map.

For an object with a numeric source ID, use
`scene.evaluate_property(None, id, b"Area", 0.0)?`. The returned `value_str`
and `value_blob` are byte vectors. For a `String` or `KString` property,
`std::str::from_utf8(&value.value_blob)` distinguishes empty text from an
unknown encoding.

**In 0.1.5** — Plain string values retain their original bytes in
`value_blob`. Valid UTF-8 is also available in `value_str`. A path written
in a legacy code page can load with an empty `value_str`. Decode the raw
bytes yourself if you know the exporter’s encoding. Property identifiers
and type labels still require ASCII. Qualified `KString` names require
UTF-8 and preserve the NUL and SOH separator between name and class.

A `Blob` property with a matching 32-bit byte count and a single raw
`BinaryData` field exposes its bytes in `value_blob`. Split or nested
payloads remain unsupported.

## Reading skins and animation

Skin influences are indexed by control point. Each range contains all stored
weights without normalization or a cap on influences. Mesh positions stay
undeformed. Use `Scene::deformed_positions` to sample a mesh instance in world space.
Animation time is in seconds. Use `None` for the default stack or `Some(index)`
to select a take.

```rust
# fn read_skin_and_animation(scene: &fbx_rs::Scene) -> Result<(), fbx_rs::Error> {
for mesh in scene.meshes() {
    for &index in mesh.skin_deformers() {
        let skin = &scene.skin_deformers()[index];
        for (vertex, range) in skin.vertices.iter().enumerate() {
            for influence in &skin.weights[range.weight_begin..range.weight_begin + range.num_weights] {
                let cluster = &scene.skin_clusters()[skin.clusters[influence.cluster_index]];
                println!("vertex {vertex}: bone {:?}, weight {}", cluster.bone_node, influence.weight);
            }
        }
    }
}
let pose = scene.evaluate(None, 0.5)?;
for (node, evaluated) in scene.nodes().iter().zip(&pose.nodes) {
    println!("{} at 0.5 seconds: {:?}", node.name(), evaluated.node_to_world);
}
# Ok(())
# }
```

To extract posed triangles, sample once per frame and reuse that pose for all
instances. The result is in control-point order. Each polygon corner indexes
this array through `mesh.positions().indices()`.

```rust
# fn sample(scene: &fbx_rs::Scene) -> Result<(), Box<dyn std::error::Error>> {
let pose = scene.evaluate(None, 0.5)?;
for (index, node) in scene.nodes().iter().enumerate() {
    if let Some(mesh) = node.mesh() {
        let world = scene.deformed_positions(index, &pose)?;
        for &point in scene.meshes()[mesh].positions().indices() {
            let [x, y, z] = world[point as usize];
            println!("{x} {y} {z}");
        }
    }
}
# Ok(()) }
```

Blend shapes and their in-between targets run before linear, rigid,
dual-quaternion or blended skinning. The sampler normalizes influences
and applies the per-point dual-quaternion blend factor. Unweighted points
follow the instance. Use the result directly without a second world transform.

Try `cargo run --example skin_pose` for an animated pivot, or append
`-- scene.fbx 0.5` to sample your own asset. See the [skinning guide](docs/SKINNING.md)
for scale handling, sparse blend factors, error cases and Maya checks.

Use `Scene::animation_stacks`, `animation_layers`, `animation_values` and
`animation_curves` to inspect authored data. `evaluate_binding` also works
for legacy targets without numeric IDs and generated scaling helpers.

`scene.bake_animation(None, &fbx_rs::BakeOptions::default())` produces
independently reduced translation, quaternion, scale and numeric property
channels. The default candidate-key cap is 16 million. `trim_start_time`
shifts keys using FBX ticks while playback bounds keep the original range.
See [bake_dump.rs](examples/bake_dump.rs) for a loop over all stacks.

## Version fallback

`load` and `load_with_limits` return `Error::Parse` for unsupported versions.
Version 0.1.5 adds `load_detailed` with
the same arguments as `load_with_limits`. Route only
`Error::UnsupportedVersion` to a version fallback. A recognized version
does not validate the rest of the file. Apply equivalent limits in the
fallback importer.

```rust
use fbx_rs::{load_detailed, Error, Limits, LoadOptions};
let bytes = b"FBXHeaderExtension: { FBXVersion: 7000\n}\n";
match load_detailed(bytes, &LoadOptions::default(), &Limits::default()) {
    Err(Error::UnsupportedVersion { version }) => println!("Try a reader for {version}"),
    Err(error) => return Err(error),
    Ok(scene) => println!("Loaded FBX {}", scene.settings().version()),
}
# Ok::<(), Error>(())
```

## Verification

The [verification report](docs/VERIFICATION.md) records comparisons with
[ufbx](https://github.com/ufbx/ufbx) 0.23.1 under the same import options.
It covers 340 files including 24 legacy inputs, seven additional legacy
fixtures and 48 bake comparisons. See the report for the exact comparison
rules, known differences, untested camera and light modes and fuzz coverage.
The [changelog](CHANGELOG.md) lists subsequent fixes.

Historical measurements from before animation evaluation used 316 files.
A full `load`, including triangulation, executed about 2.2 times the
instructions of a ufbx load with the same options. Peak process memory
per file was at most 4.4 MiB for fbx-rs and 3.4 MiB for ufbx on that corpus.

## Licence

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option. Parts of the conversion logic are
ported from ufbx (MIT). See [THIRD-PARTY.md](THIRD-PARTY.md).

Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in this crate by you, as defined in the Apache-2.0
license, shall be dual licensed as above, without any additional terms or
conditions.
