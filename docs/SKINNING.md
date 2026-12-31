# Sample an FBX skin in Rust

Use `Scene::deformed_positions` to get world-space control points from an
evaluated pose. It works with linear, rigid, dual-quaternion and blended
skins. Blend shapes run first. The same pose can drive all mesh instances.

## Try a rotating joint

```sh
cargo run --example skin_pose
cargo run --example skin_pose -- scene.fbx 0.5
```

The [example](../examples/skin_pose.rs) prints up to four world positions
per mesh. With no arguments, it animates the [included pivot](../tests/fixtures/dq-pivot.fbx).
Two equally weighted bones share a pivot at (1, 2, 0) meters. One stays
still and the other turns 180 degrees in one second.

At the end of the turn, linear skinning puts the first point on the pivot.
Dual-quaternion skinning rotates it by 90 degrees to (3, 2, 0) while keeping
its radius. Its blend factor of 0.25 moves it a quarter of the way from
the linear result to the dual-quaternion result.

| Point | Blend factor | Start in meters | End in meters |
| --- | --- | --- | --- |
| 0 | 0.25 | (1, 0, 0) | (1.5, 2, 0) |
| 1 | 0 | (0, 1, 0) | (1, 2, 0) |
| 2 | 1 | (0, 0, 1) | (3, 1, 1) |
| 3 | Unweighted | (11, 1, 1) | (11, 1, 1) |

## Use a sampled pose

```rust
use fbx_rs::Scene;

fn sample(scene: &Scene, time: f64) -> Result<(), Box<dyn std::error::Error>> {
    let pose = scene.evaluate(None, time)?;
    for (node, instance) in scene.nodes().iter().enumerate() {
        let Some(mesh) = instance.mesh() else { continue };
        let points = scene.deformed_positions(node, &pose)?;
        let corners = scene.meshes()[mesh].positions().indices();
        for &control in corners {
            let xyz = points[control as usize];
            // Supply xyz directly to a world-space vertex stream.
            println!("{xyz:?}");
        }
    }
    Ok(())
}
```

Time is in seconds. Use `Some(stack_index)` to select a take. For rigs with
supported constraints, a pose from [`constraints::Solver::evaluate`](CONSTRAINTS.md)
also carries the updated skin matrices. Keep the scene that produced the
pose. Matching array lengths cannot distinguish unrelated rigs.

The output is one position per control point. Use the mesh's position
indices to expand points into polygon corners and its triangle indices
to select corners. Applying the mesh node transform again moves weighted
points twice. Unweighted points already include the instance's geometry
transform. This API returns positions only. Recompute the normals you need
from the posed surface.

## Weights, offsets and scale

1. The loader retains each point's influences in descending weight order.
   `SkinVertex::weight_begin` and `num_weights` identify its range within
   `SkinDeformer::weights`. Resolve a local cluster index through
   `SkinDeformer::clusters` before indexing `pose.skin_matrices`.
2. The sampler adds sparse shape offsets in geometry space. When a geometric
   transform was baked at load time its linear part transforms the offsets.
   Translation applies only to the base points. A channel can cross zero
   even when all shape targets lie on one side. With targets at 50% and
   100%, a weight of −25% subtracts half the first target's offset.
   This rule applies to stored weights and animation curves.
3. Linear and rigid skins average the transformed positions. Positive
   influences are normalized at evaluation time without a fixed count cap.
4. Dual-quaternion skinning combines rotation and translation. Both quaternion
   parts use the same sign relative to the strongest bone. This keeps
   equivalent rotations from canceling. The sampler decomposes each required
   cluster matrix once per call. It averages signed X, Y and Z scales
   separately and applies them before rotation. A reflected basis carries
   the negative sign on X. The dual-quaternion contribution projects shear
   onto translation, rotation and scale. The linear contribution keeps the
   original matrix.
5. The per-point `SkinVertex::dq_weight` interpolates the two world positions.
   Zero selects linear and one selects dual quaternion. Sparse FBX `Indexes`
   and `BlendWeights` are already paired by the loader. An omitted entry
   defaults to zero for a blended skin and one for a dual-quaternion skin.

## Handling input errors

A mesh may have a single skin with complete bone bindings. Shared skinned
meshes, instance-specific deformers on shared geometry, multiple skins,
negative bone influences and dual-quaternion blend factors outside [0, 1]
return an error. A singular cluster matrix cannot determine a dual-quaternion orientation.
It remains usable for a purely linear contribution. Non-finite results also
return an error.

Output points and temporary cluster storage share the scene's allocation
limit within a call. Each call permits up to 32 million visits to deformer
data. Reuse an evaluated pose across meshes to avoid resampling animation.

## Reproduce the checks

```sh
cargo test -p fbx-rs --test deformed_positions --test dq_skinning
```

These [tests](../tests/dq_skinning.rs) run with the included fixtures. To
also exercise Maya exports, set `FBX_RS_DQ_RIG_DIR` to the
[ufbx data directory](https://github.com/ufbx/ufbx/tree/26a482ae66871d7de36eb722aa060bce95bce274/data)
and run the tests with `-- --nocapture`.

The extra checks compare both 44-point `maya_dual_quaternion` rigs with
a geometric solution for their 170-degree turn, with and without scale.
They also compare the 674 points of `maya_dq_weights` in the FBX 7500 ASCII
and binary exports at three times.

### Compare animated positions against ufbx

From a repository checkout, pass one or more trusted files to the
[standalone comparison program](../reference/pose-compare/src/main.rs).
The reference uses the `ufbx` 0.11.5 binding and needs a C compiler.
The library and the Inspector remain pure Rust.

```sh
cargo run --release --locked --manifest-path reference/pose-compare/Cargo.toml -- \
    tests/fixtures/dq-pivot.fbx
```

To try more cases, use the Maya files above and the Blender barbarian,
Maya blend in-between and Maya game sausage combined examples from the
[reference data](https://github.com/ufbx/ufbx/tree/29903ab594e6c569e41ec1bf683aff23a5356116/data).

Each `evaluated` record lists file, stack index, time in seconds, number
of points compared, unmatched or unsupported instances, points farther
than 10⁻⁶ m and maximum distance in metres. The program samples all stacks
at 0%, 12.5%, 32.5%, 50%, 75% and 100% of duration. An empty span uses
0, 0.25, 0.5 and 1 second. A file without stacks uses the default pose track.
It matches mesh nodes by name and point count, breaking ties by node index.
It compares referenced control points in world space with Y up, after
converting to metres. It exits unsuccessfully on mismatches, skipped
instances or a run with no compared points. This check covers sampled
positions. Normals, tangents and intermediate times need separate checks.

### Sampled coverage

One development run compared 27 files with deformers across 113 animation
stacks and 686 sampled poses, including two files without animation stacks.
It covered Maya dual-quaternion and blended rigs in ASCII and binary files,
motion with scale, a 76-clip character, negative morph weights, the pivot
fixture and the Inspector's Sail and Twist. No instances were skipped.
All 1,822,058 referenced positions were within 10⁻⁶ m of the reference.
The largest observed distance was 2.67 × 10⁻¹⁵ m. Some inputs are local
fixtures, so the exact count depends on your files.
