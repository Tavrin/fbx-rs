# Read and sample FBX constraints

Choose the result your converter needs.

| Output | Entry point |
| --- | --- |
| Source relationships including aim and IK | `constraints::read` |
| A pose with supported rules applied, including updated skin matrices | `Solver::evaluate` |
| An array of local transforms for an animation asset | `Solver::bake` |

For a working example, run these from the repository root.

```sh
cargo run --example constraints
cargo run --example constraints -- --bake
cargo run --example constraints -- --bake --arm
cargo run --example constraints -- model.fbx
cargo run --example constraints -- --bake model.fbx
```

The built-in camera follows a mount at (2, 3, 4) centimeters with a 15 degree
rotation offset. The default load converts the position to (0.02, 0.03, 0.04)
meters. With `--arm`, the [animated example](../tests/fixtures/constraint-arm.fbx)
moves an IK handle from (1, 4, 0) to (3, 4, 0) meters over one second.
Two joints steer the tip to the handle. A separate pointer turns to face
the solved tip. The example prints the local translation, quaternion and
scale of each node at 0, 0.5 and 1 second.

The last two commands read your own file. Inspect the graph before
choosing which rules to bake.

## Read the graph

`constraints::read` borrows the syntax document. It preserves file order,
target order, raw byte names, object IDs, offsets, axis masks and connections
to animation curve nodes. FBX 6.x and 7.x can place the constrained object
on opposite sides of a connection. Read `driven` to get the same role in
either format. `driven_binding` preserves the original binding name. A missing link stays absent. An unknown rule keeps its
header subtype and receives `Kind::Other`.

Source names can contain arbitrary bytes. Use `String::from_utf8_lossy` only
for display. Join to `Scene::nodes` by numeric source ID on FBX 7.x. A
nonempty `Type` child selects the constraint kind before the header subtype.
Local properties override the template for that kind. Ordinary FBX weights
are percentages in the file. Values 100 and 200 become 1 and 2, so the
second target contributes twice as much. IK pole weights keep their raw
values. Offsets are in source coordinates and Euler angles use degrees.

## Convert to an animation asset

Use the same file for the document and the scene. The solver checks IDs
against the scene, but unrelated files can reuse the same IDs. Ordinary
`Scene::evaluate` and `Scene::bake_animation` leave the rules unapplied.
Import the source document separately even when reusing a cached scene.

```rust
use fbx_rs::{constraints, load, syntax, Transform};

fn local_frames(bytes: &[u8], times: &[f64])
    -> Result<(usize, Vec<Transform>), Box<dyn std::error::Error>>
{
    let doc = syntax::parse(bytes, &Default::default())
        .map_err(|e| format!("FBX syntax error {e:?}"))?;
    let rules = constraints::read(&doc, &Default::default())?;
    let scene = load(bytes, &Default::default())?;
    let solver = constraints::Solver::new(&scene, &rules)?;
    let stride = scene.nodes().len();
    Ok((stride, solver.bake(None, times)?))
}
```

Supply finite, strictly increasing times in seconds. `None` selects the
default stack. To choose another, pass `Some(index)` from
`Scene::animation_stacks`. Use `frames.chunks_exact(stride)` to read
frames. Each frame includes the synthetic root and uses `Scene::nodes`
order. Rotations use quaternion components [x, y, z, w]. Consecutive
quaternions are sign-aligned. Save your sample times alongside the frames.

For live preview, reuse the solver and call `solver.evaluate(None, t)?`.
This updates the dependencies in order, so a descendant can serve as the
target of another constraint. Scene animation runs before the rules.

## Supported rig conventions

| Kind | Solver behavior |
| --- | --- |
| Position | Weighted world positions plus a world translation offset. Translation axes select local channels. |
| Rotation | One target, all three axes and a postmultiplied XYZ rotation offset. |
| Parent | One target, target-local translation and XYZ rotation offsets. The driven scale stays unchanged. |
| Scale | One target with a multiplicative scale offset and local axis mask. |
| Aim | Weighted target position, local aim and up vectors, and an XYZ rotation offset applied after alignment. |
| Single-chain IK | A first joint, end joint, effector and pole direction or pole object. Solves two or three segments. |

The solver accepts FBX 7.x numeric IDs, ordinary translation, rotation and
scale transforms, unchanged axes and static rule properties. It applies the
scene's unit conversion. Overall weights in [0, 1] blend with the animated
pose. Target weights must be nonnegative and have a positive sum.

## Aim

All three rotation axes must be enabled. The solver aligns `AimVector`
with the direction from the driven origin to the weighted target point.
It then aligns the projected `UpVector` with the projected up reference.
Use an explicit `WorldUpType` and the matching reference.

| WorldUpType | Reference |
| --- | --- |
| 0 | Scene up (+Y). |
| 1 | Direction from the driven origin to the world-up object's origin. |
| 2 | `WorldUpVector` rotated by the world-up object's orientation. |
| 3 | `WorldUpVector` in scene coordinates. |

Supply a world-up object only for types 1 and 2. Type 4 (no up reference)
needs a twist convention across samples, which this evaluator does not provide.
The local and world frames both require two nonzero, nonparallel directions.

## Single-chain inverse kinematics

The first joint and its immediate child rotate. The end joint follows the
effector position. With `PoleVectorType` 0, supply a world direction in
`PoleVector`. With type 1, connect one `Pole Vector Object`. Its position
relative to the first joint selects the side toward which the chain bends.
The end joint keeps its sampled local orientation. This solve preserves
all joint translations and scales.

Two segments give an analytic triangle. A planar three-segment chain has
an extra degree of freedom. The solver holds the last sampled bend fixed
and treats the final two segments as a single chord for the triangle.
This convention preserves authored motion at the last bend and narrows
the reachable range. A straight sampled chain uses the shortest swing
to retain the original twist. For a bent chain the sampled bend plane
rotates into the plane defined by the effector and pole.

At full weight the tip reaches the effector. Smaller weights blend the two
solved local rotations with the sampled rotations. Use positive uniform
scales and keep every joint on the path free of competing constraints.
An effector or pole below the first joint would introduce a cycle.

## Handle unsupported samples

Aim and IK allow static joint pre- and post-rotations. They require a
uniformly scaled driven parent and full rotation axes. `SolveError::Degenerate`
identifies undefined frames, including a pole parallel to the effector,
zero-length links and ambiguous straight-chain half-turns. An effector
outside the reachable range yields `SolveError::Unreachable`. A failed
sample returns an error for the whole bake.

For each driven node choose at most one active rule. Animated
constraint properties, spherical or animated rotation order, unsupported
pivots, scale helpers, singular transforms and incompatible scale
inheritance require special handling. Use
`SolveError` to report an unsupported rig or dependency cycle. If a
converter deliberately handles only part of the graph, pass those rules
explicitly and tell the caller which ones were omitted. Exporting baked
animation from the authoring tool is another option.

Parsing, reading the constraint graph and loading the scene each have
separate budgets. Retaining them together increases peak memory. A bake
also bounds frame count and work. For long clips, request smaller groups
of samples and align quaternion signs across group boundaries if needed.

## Reproduce the exporter checks

The [aim and IK tests](../tests/constraint_direction.rs) include generated
rigs and an optional check against the two encodings of the Maya constraint
zoo. Point the environment variable at the
[ufbx data directory](https://github.com/ufbx/ufbx/tree/26a482ae66871d7de36eb722aa060bce95bce274/data)
containing `maya_constraint_zoo_7500_ascii.fbx` and
`maya_constraint_zoo_7500_binary.fbx`.

```sh
FBX_RS_MAYA_CONSTRAINT_ZOO_DIR=/path/to/ufbx/data \
  cargo test -p fbx-rs --test constraint_direction -- --nocapture
```

The check selects the full-axis aim and IK rules separately, compares the
aim matrix with the authored pose, checks tip distance to the effector
and verifies the last local bend. It also checks that a second aim with
a disabled axis is rejected. These files supply static reference poses.
The animated arm example exercises sampling over time.

[Reader tests](../tests/constraints.rs) · [Solver tests](../tests/constraint_solver.rs) · [Example](../examples/constraints.rs)
