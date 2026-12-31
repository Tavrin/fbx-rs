//! Directional constraints solve on the already sampled node transforms.
//! All positions are in converted scene units. Direction vectors are unitless.

use super::{apply_local, blend_rotation, decompose, positive, Driver, SolveError};
use crate::scene_node::{self as sn, mul_quat, quat_rotate_vec3 as rotate, Quat, Vec3};
use crate::{EvaluatedScene, Matrix, Transform};

#[derive(Clone, Copy)]
pub(super) enum Direction {
    None,
    Aim {
        up_node: Option<usize>,
    },
    Ik {
        effector: usize,
        hinge: usize,
        distal: Option<usize>,
        end: usize,
    },
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn length([x, y, z]: Vec3) -> f64 {
    x.hypot(y).hypot(z)
}

fn unit(v: Vec3) -> Option<Vec3> {
    let n = length(v);
    positive(n).then(|| v.map(|x| x / n))
}

fn inverse([x, y, z, w]: Quat) -> Quat {
    [-x, -y, -z, w]
}

fn normalize(q: Quat) -> Option<Quat> {
    let n = q.iter().map(|x| x * x).sum::<f64>().sqrt();
    positive(n).then(|| q.map(|v| v / n))
}

// Inputs are normalized before crossing, so the cutoff is angular.
fn normal(a: Vec3, b: Vec3) -> Option<Vec3> {
    let n = cross(a, b);
    let norm = length(n);
    (norm > 1e-10).then(|| n.map(|v| v / norm))
}

// Construct an orthonormal, right-handed frame. The first direction is
// exact. The second specifies only the twist about that direction.
fn frame(first: Vec3, second: Vec3) -> Option<Quat> {
    let x = unit(first)?;
    let z = normal(x, unit(second)?)?;
    let y = cross(z, x);
    let mut m = sn::IDENTITY_MATRIX;
    m[..3].copy_from_slice(&x);
    m[3..6].copy_from_slice(&y);
    m[6..9].copy_from_slice(&z);
    normalize(sn::matrix_to_transform(&m).rotation)
}

// A straight authored chain has no bend normal. Transport its sampled twist
// by the shortest swing. A half-turn has no unique axis in this case.
fn swing(from: Vec3, to: Vec3) -> Option<Quat> {
    let [x, y, z] = cross(from, to);
    let w = 1.0 + dot(from, to);
    if w < 1e-12 {
        return None;
    }
    normalize([x, y, z, w])
}

fn uniform(scale: Vec3) -> bool {
    scale
        .into_iter()
        .all(|s| positive(s) && (s - scale[0]).abs() <= 1e-10 * s)
}

impl Driver<'_> {
    pub(super) fn solve_direction(
        &self,
        pose: &mut EvaluatedScene,
        i: usize,
        parent: Matrix,
    ) -> Result<Transform, SolveError> {
        let c = self.constraint;
        let id = c.object.source_id.ok_or(SolveError::MissingObject)?;
        let degenerate = |reason| SolveError::Degenerate { id, reason };
        let basis = decompose(parent, true).ok_or(SolveError::Transform { node: i })?;
        let mut local = pose.nodes[i].local_transform;
        if !local.scale.into_iter().all(positive) {
            return Err(SolveError::Transform { node: i });
        }
        let origin = parent.transform_point(local.translation);
        let goal = match self.direction {
            Direction::Aim { up_node } => {
                let up = match (c.world_up_type, up_node) {
                    (Some(0), None) => [0., 1., 0.],
                    (Some(1), Some(up)) => sub(pose.nodes[up].node_to_world.column(3), origin),
                    (Some(2), Some(up)) => {
                        let orientation = decompose(pose.nodes[up].node_to_world, false)
                            .ok_or(SolveError::Transform { node: up })?;
                        rotate(orientation.rotation, c.world_up_vector)
                    }
                    (Some(3), None) => c.world_up_vector,
                    _ => return Err(degenerate("missing aim up reference")),
                };
                let source = frame(c.aim_vector, c.up_vector)
                    .ok_or_else(|| degenerate("invalid local aim and up vectors"))?;
                let aim = sub(self.target_position(pose), origin);
                let world = frame(aim, up)
                    .ok_or_else(|| degenerate("coincident or parallel aim and up directions"))?;
                let alignment = mul_quat(world, inverse(source));
                let relative = mul_quat(inverse(basis.rotation), alignment);
                mul_quat(relative, sn::euler_to_quat(c.offset.rotation, 0))
            }
            Direction::Ik {
                effector,
                hinge,
                distal,
                end,
            } => {
                let mut elbow = pose.nodes[hinge].local_transform;
                for joint in [Some(i), Some(hinge), distal, Some(end)]
                    .into_iter()
                    .flatten()
                {
                    if !uniform(pose.nodes[joint].local_transform.scale) {
                        return Err(SolveError::Transform { node: joint });
                    }
                }
                let tip = pose.nodes[end].local_transform.translation;
                let tip_axis = unit(tip).ok_or_else(|| degenerate("zero end segment"))?;
                // For three segments retain the final bend, collapsing its
                // two downstream links to a chord in the hinge frame.
                let chord = if let Some(joint) = distal {
                    let child = &pose.nodes[joint];
                    let direction = unit(child.local_transform.translation)
                        .ok_or_else(|| degenerate("zero distal segment"))?;
                    if dot(direction, rotate(child.local_transform.rotation, tip_axis))
                        <= -1.0 + 1e-12
                    {
                        return Err(degenerate("folded distal links"));
                    }
                    child.node_to_parent.transform_point(tip)
                } else {
                    tip
                };
                let a = unit(elbow.translation).ok_or_else(|| degenerate("zero first segment"))?;
                let b = rotate(
                    elbow.rotation,
                    unit(chord).ok_or_else(|| degenerate("zero hinge chord"))?,
                );
                let original_normal = normal(a, b);
                if let Some(joint) = distal {
                    let v = rotate(
                        elbow.rotation,
                        pose.nodes[joint].local_transform.translation,
                    );
                    let axis = unit(v).ok_or_else(|| degenerate("zero distal segment"))?;
                    let planar = match original_normal {
                        Some(n) => dot(n, axis).abs() <= 1e-8,
                        None => normal(a, axis).is_none(),
                    };
                    if !planar {
                        return Err(degenerate("nonplanar three-segment chain"));
                    }
                }
                let reach = sub(pose.nodes[effector].node_to_world.column(3), origin);
                let pole = if c.pole_vector_type == Some(1) {
                    sub(self.target_position(pose), origin)
                } else {
                    c.pole_vector
                };
                let to_parent = inverse(basis.rotation);
                let shoulder_scale = basis.scale[0] * local.scale[0];
                let lengths = [
                    length(elbow.translation) * shoulder_scale,
                    length(chord) * shoulder_scale * elbow.scale[0],
                ];
                let solution = triangle(
                    rotate(to_parent, reach),
                    rotate(to_parent, pole),
                    lengths,
                    id,
                )?;

                let (q, goal) = solution.orientations(
                    id,
                    local.rotation,
                    elbow.rotation,
                    a,
                    b,
                    original_normal,
                )?;
                elbow.rotation = blend_rotation(elbow.rotation, goal, c.weight);
                // The hierarchy edge visits the hinge later. Publish its
                // new local matrix now so descendants consume it exactly once.
                apply_local(pose, hinge, elbow);
                q
            }
            Direction::None => return Err(SolveError::MissingObject),
        };
        let goal = normalize(goal).ok_or_else(|| degenerate("invalid joint rotation"))?;
        local.rotation = blend_rotation(local.rotation, goal, c.weight);
        Ok(local)
    }
}

struct Triangle {
    first: Vec3,
    second: Vec3,
    normal: Vec3,
}

impl Triangle {
    fn orientations(
        &self,
        id: i64,
        root: Quat,
        hinge: Quat,
        a: Vec3,
        b: Vec3,
        original_normal: Option<Vec3>,
    ) -> Result<(Quat, Quat), SolveError> {
        let degenerate = |reason| SolveError::Degenerate { id, reason };
        // Match bend planes where the sampled chain has one.
        // Transporting the hinge normal preserves the sampled roll
        // and keeps the optional distal links in the pole plane.
        let q = if let Some(n) = original_normal {
            let from = frame(a, n).ok_or_else(|| degenerate("invalid authored bend"))?;
            let to =
                frame(self.first, self.normal).ok_or_else(|| degenerate("invalid solved bend"))?;
            mul_quat(to, inverse(from))
        } else {
            let swing = swing(rotate(root, a), self.first)
                .ok_or_else(|| degenerate("ambiguous first joint half-turn"))?;
            mul_quat(swing, root)
        };
        let desired = rotate(inverse(q), self.second);
        let delta = if let Some(n) = original_normal {
            let before = frame(b, n).ok_or_else(|| degenerate("invalid authored hinge"))?;
            let after = frame(desired, n).ok_or_else(|| degenerate("invalid solved hinge"))?;
            mul_quat(after, inverse(before))
        } else {
            swing(b, desired).ok_or_else(|| degenerate("ambiguous hinge half-turn"))?
        };
        let goal = normalize(mul_quat(delta, hinge))
            .ok_or_else(|| degenerate("invalid hinge rotation"))?;

        Ok((q, goal))
    }
}

fn triangle(
    reach: Vec3,
    pole: Vec3,
    [first, second]: [f64; 2],
    id: i64,
) -> Result<Triangle, SolveError> {
    let bad = |reason| SolveError::Degenerate { id, reason };
    let axis = unit(reach).ok_or_else(|| bad("effector at first joint"))?;
    let pole = unit(pole).ok_or_else(|| bad("missing pole direction"))?;
    let normal = normal(pole, axis).ok_or_else(|| bad("pole parallel to effector"))?;
    let side = cross(axis, normal);
    let distance = length(reach);
    // Normalize lengths before the law of cosines. Reject ill-conditioned
    // triangles instead of introducing a scale-dependent length threshold.
    let scale = distance.max(first).max(second);
    let [a, b, d] = [first, second, distance].map(|s| s / scale);
    if ![a, b, d].into_iter().all(|s| s.is_finite() && s > 1e-12) {
        return Err(bad("singular chain lengths"));
    }
    if d > a + b + 1e-12 || d < (a - b).abs() - 1e-12 {
        return Err(SolveError::Unreachable { id });
    }
    let along = 0.5 * (d + (a - b) * (a + b) / d);
    let height = ((a - along) * (a + along)).max(0.0).sqrt();
    let upper = std::array::from_fn(|j| axis[j] * along + side[j] * height);
    let lower = std::array::from_fn(|j| axis[j] * (d - along) - side[j] * height);
    Ok(Triangle {
        first: unit(upper).ok_or_else(|| bad("undefined first segment"))?,
        second: unit(lower).ok_or_else(|| bad("undefined end segment"))?,
        normal,
    })
}
