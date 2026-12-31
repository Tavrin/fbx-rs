# Converting FBX surfaces and curves

[Runnable OBJ example](../examples/nurbs.rs) · [Rust tests](../tests/nurbs.rs) · [Source](../src/nurbs.rs)

The `nurbs` module in 0.1.6-dev reads a document from `syntax::parse`. Choose
the readers independently. They preserve file order, source object names
and the linked model names and IDs in connection order. Model links can
be empty, for example on a curve used to trim another surface.

| FBX object | Reader | Output |
|---|---|---|
| `NurbsSurface` | `nurbs::surfaces` | A control net and two knot vectors. `tessellate([u, v], &limits)` returns indexed triangles, normals and UVs. |
| `Patch` | `nurbs::patches` | A polynomial control net with equivalent B-spline bases. Uses the same mesh API. |
| `NurbsCurve` | `nurbs::curves` | A curve with a basis, dimension and weighted control points. `tessellate(n, &limits)` returns ordered points. |

## Coordinates and instances

Coordinates stay in the file's original geometry space. A control point stores
Cartesian XYZ followed by its weight. U varies fastest in a surface net.
Apply the weight once when evaluating. The sampler does this for you.
The OBJ example exports each source net once without transforms, materials,
deformation, animation or skinning.

For an FBX 7.x converter, match `surface.models()` to `scene.nodes()` by
`source_id`, then read the node's `materials()` and geometry transform. Apply
the file-to-scene axis and unit conversion to the source samples as well.
Take account of any mirrored axis when choosing winding. Transform normals
with the inverse transpose and renormalize them. For 6.x name connections,
use the raw names in `Object::name`, which can include a namespace or binary
class suffix. No numeric ID is fabricated.

Ordinary `load` and cache reads retain the existing scene representation.
`Scene::unsupported()` still reports these geometries, including `Patch`,
under `CurveOrSurfaceGeometry`. The original source or syntax tree is needed
for opt-in extraction. Keep the document alive while using the borrowed
object names.

## Sampling

- Native NURBS accept orders 2 through 16 and finite, positive weights.
  Control counts, knot order and multiplicity, parameter domain and
  wrapped support are validated. A full-multiplicity interior break needs
  separate nets. A surface connected to `TrimNurbsSurface` reports
  `is_trimmed()` and rejects tessellation with `Error::Trimmed`.
- Each requested subdivision count is per nonempty knot span. A four-span
  U axis sampled at eight steps yields 32 cells and 33 UV columns. A
  wrapped seam shares positions and normals across two UV coordinates.
  Constant clamped edges become poles. Their adjacent cells contribute
  one triangle each. Closed polylines repeat the first point at the end.
- For native NURBS the UVs are the original parameters. The triangle
  winding follows U × V and the normals are area-weighted over the adjacent
  grid faces. `FlipNormals` reverses the normals while keeping the winding.
- Uncapped `Linear` and uniform cubic `BSpline` Patch axes may be open or
  closed. Cubic `Bezier` axes must be open with `3n+1` control points.
  Patch UVs run from zero to one. Winding and derivative normals follow
  V × U. The steps suggested by `surface.step()` include three authored
  intervals per cubic Bézier segment. Other bases, caps and unsupported
  closures return `Error::UnsupportedPatch`.
- Choose your own counts for bounded imports. The file's `Step` suggestion is
  applied only if you pass it. `nurbs::Limits` checks controls and allocation
  per extraction. Tessellation separately checks subdivision count, vertices,
  triangle capacity, allocation and work before reserving output. Set
  `syntax::Limits` independently and account for retained meshes across calls.
  A singular normal or a collapsed grid can return `Error::Degenerate`.
  Try finer sampling if the coarse grid collapses a curved section.

## Reproducing the numerical checks

The reference programs are development tools. Neither enters the Rust
dependency graph. Use trusted, local test files. The [pinned ufbx 0.23.1
sources](../reference/pins.json) come from the Rust `ufbx` 0.11.5 package.
Set `UFBX` to the folder containing `ufbx.c` and `ufbx.h` and `FIXTURES` to
the selected [ufbx fixtures](https://github.com/ufbx/ufbx/tree/26a482ae66871d7de36eb722aa060bce95bce274/data).
Keep scratch output outside the checkout.

```sh
cargo build --locked -p fbx-rs --example nurbs
target=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
example="$target/debug/examples/nurbs"
scratch=$(mktemp -d)
cc -std=c99 -I"$UFBX" "$UFBX/ufbx.c" reference/nurbs_probe.c -lm -o "$scratch/probe"
python3 reference/compare_nurbs.py "$example" "$scratch/probe" \
  "$FIXTURES"/maya_nurbs_surface_plane_{6100,7500}_{ascii,binary}.fbx \
  "$FIXTURES"/maya_nurbs_surface_sphere_{6100_binary,7500_ascii}.fbx \
  "$FIXTURES"/maya_nurbs_low_sphere_7500_ascii.fbx \
  "$FIXTURES"/max_nurbs_curve_rational_7500_ascii.fbx \
  "$FIXTURES"/maya_nurbs_curve_{form_7700,linear_6100,multiplicity_7500}_ascii.fbx
```

At four subdivisions per span, the seven surface files produced 5,952
triangles with identical UVs and order. The largest absolute position
component difference was below 4.5e-16 and the largest normal component
difference below 3.8e-15. The six curves in four files produced 170 points,
including closures, within 1.5e-14 per coordinate. These are measurements on
the selected files. Other near-tied diagonals can triangulate differently.

For Patch, the [comparison script](../reference/compare_patch.py) accepts
one static geometry per file. Use the centimetre-space cylinder from the
[Autodesk ExportScene01 sample](https://download.autodesk.com/global/docs/fbxsdk2012/en_us/files/GUID-618465BC-5060-406C-9E83-097430B2C3A-23.htm)
and the [FBX2glTF 0.9.7 converter](https://github.com/facebookincubator/FBX2glTF/releases/tag/v0.9.7).
The script accounts for the converter's metres and flipped V coordinate.

```sh
"$example" "$FIXTURES/ExportScene01.fbx" > "$scratch/patch.obj"
FBX2glTF -i "$FIXTURES/ExportScene01.fbx" -o "$scratch/patch"
python3 reference/compare_patch.py "$scratch/patch.obj" "$scratch/patch_out/patch.gltf"
```

Two exports of the same SDK cylinder each gave 289 vertices and 512
triangles. Six additional control grids exercised linear and cubic
B-spline axes, open and closed, and one or two open cubic Bézier segments.
Across these inputs, component differences were below 2.4e-6 source units,
3e-8 for normals and 4e-8 for UVs. The checks cover sampled attributes,
triangle counts and parameter-space winding. They do not compare diagonal
selection, animation, skinning, units of arbitrary scenes or material fidelity.
