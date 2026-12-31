use super::{Constraint, Kind, Object, Offset};
use crate::api_alloc::Budget;
use crate::scene_node as sn;
use crate::{EvaluatedScene, Matrix, Scene, Transform, UnsupportedKind};

mod direction;
use direction::Direction;

/// Failure during constraint binding, pose evaluation or sampled baking.
#[derive(Debug)]
#[non_exhaustive]
pub enum SolveError {
    /// An ID is missing, ambiguous or absent from the scene.
    MissingObject,
    /// An active constraint cannot be represented by this solver.
    Unsupported {
        /// FBX constraint ID.
        id: i64,
        /// Which part of the constraint is unsupported.
        reason: &'static str,
    },
    /// A sampled direction, orientation or bend plane cannot be defined.
    Degenerate {
        /// FBX constraint ID.
        id: i64,
        /// Which direction or frame was indeterminate.
        reason: &'static str,
    },
    /// The sampled effector cannot be reached without stretching or changing
    /// the preserved final bend of a three-segment chain.
    Unreachable {
        /// FBX constraint ID.
        id: i64,
    },
    /// A target depends directly or indirectly on its driven node.
    Cycle,
    /// The sampled transform is singular, sheared or otherwise unsupported.
    Transform {
        /// Index into the scene's nodes.
        node: usize,
    },
    /// Sample times must be finite and strictly increasing.
    SampleTimes,
    /// Too many frames or total work items in a sampled bake.
    SampleLimit,
    /// Scene animation evaluation or storage reservation failed.
    Scene(crate::Error),
}

impl From<crate::Error> for SolveError {
    fn from(error: crate::Error) -> Self {
        Self::Scene(error)
    }
}

impl std::fmt::Display for SolveError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingObject => out.write_str("missing or ambiguous constraint or model ID"),
            Self::Unsupported { id, reason } => {
                write!(out, "unsupported constraint {id}: {reason}")
            }
            Self::Degenerate { id, reason } => write!(out, "degenerate constraint {id}: {reason}"),
            Self::Unreachable { id } => write!(out, "unreachable IK effector for constraint {id}"),
            Self::Cycle => out.write_str("cycle between constraints and scene hierarchy"),
            Self::Transform { node } => write!(out, "unsupported sampled transform of node {node}"),
            Self::SampleTimes => out.write_str("expected increasing finite sample times"),
            Self::SampleLimit => out.write_str("constraint sample limit exceeded"),
            Self::Scene(error) => error.fmt(out),
        }
    }
}

impl std::error::Error for SolveError {}

struct Driver<'a> {
    constraint: &'a Constraint<'a>,
    direction: Direction,
    // Positive weight targets, normalized to sum to one.
    sources: Vec<(usize, f64)>,
}

/// Opt-in, reusable pose evaluator for a selected set of FBX 7.x constraints.
///
/// Obtain the constraints with [`read`](super::read) from the **same file**
/// as the scene. The solver matches numeric IDs and accepts a subset, so an
/// importer can explicitly select which constraints to apply. ID membership
/// cannot distinguish different files which reuse the same IDs.
///
/// Supported channels
///
/// - Position uses a weighted world-space mean plus a world-space translation
///   offset. Position and scale axis masks operate in the driven local frame.
/// - Rotation follows one target with an XYZ Euler offset postmultiplied onto
///   the target's orientation. All three rotation axes must be enabled.
/// - Parent follows one target with target-local translation and XYZ rotation
///   offsets. Parent constraints do not change scale.
/// - Scale follows one target with a multiplicative scale offset.
/// - Aim aligns local aim and up vectors to a weighted world position and a
///   scene, object, rotated-object or vector up reference (types 0 through
///   3). The XYZ rotation offset follows the alignment.
/// - Single-chain IK rotates the first joint and the next hinge toward the
///   effector. Supply two or three segments and a pole vector (type 0) or
///   pole object (type 1). Three-segment chains must be planar. The last
///   sampled bend is retained. Unreachable targets return an error.
///
/// Overall weights from 0 to 1 blend with the animated local pose. Rotation
/// uses shortest-arc spherical interpolation. Target weights must be
/// nonnegative. Offsets in file units use the scene's unit conversion.
///
/// Requires unchanged axes, ordinary TRS endpoints without pivots or scale
/// helpers, one active constraint per driven node and static constraint
/// properties. Endpoints and ancestors must have static Euler rotation
/// orders. Rotation and scale require positive unsheared target frames
/// and uniformly scaled driven parents. Aim and IK accept static joint
/// pre/post rotations. IK requires uniform positive scales, all rotation
/// axes enabled, and no competing rules on the chain.
/// [`Scene::evaluate`] and [`Scene::bake_animation`] remain unconstrained.
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let bytes = br#"; FBX 7.4.0 project file
/// # Objects: {
/// #  Model: 1, "Model::A", "Null" {}
/// #  Model: 2, "Model::B", "Null" {}
/// #  Constraint: 3, "Constraint::Follow", "Position From Positions" {}
/// # }
/// # Connections: {
/// #  C: "OO",1,0
/// #  C: "OO",2,0
/// #  C: "OP",1,3,"Source"
/// #  C: "OP",2,3,"Constrained Object"
/// # }
/// # "#;
/// use fbx_rs::{constraints, load, syntax};
/// let scene = load(bytes, &Default::default())?;
/// let doc = syntax::parse(bytes, &Default::default())
///     .map_err(|e| format!("FBX syntax error {e:?}"))?;
/// let rules = constraints::read(&doc, &Default::default())?;
/// let solver = constraints::Solver::new(&scene, &rules)?;
/// let pose = solver.evaluate(None, 0.0)?;
/// let frames = solver.bake(None, &[0.0, 0.5, 1.0])?;
/// for frame in frames.chunks_exact(scene.nodes().len()) {
///     // Export one local transform per scene node.
///     assert_eq!(frame.len(), pose.nodes.len());
/// }
/// # Ok(()) }
/// ```
pub struct Solver<'scene, 'rules> {
    scene: &'scene Scene,
    drivers: Vec<Option<Driver<'rules>>>,
    order: Vec<usize>,
    sources: usize,
}

impl<'scene, 'rules> Solver<'scene, 'rules> {
    /// Validate the requested rules and order nodes by hierarchy and target
    /// dependencies. Inactive and zero-weight static rules have no effect.
    pub fn new(
        scene: &'scene Scene,
        rules: &'rules [Constraint<'rules>],
    ) -> Result<Self, SolveError> {
        let budget = Budget::new(scene.animation.allocation_limit);
        let count = scene.nodes.len();
        let mut ids = budget.collect(
            scene
                .nodes
                .iter()
                .enumerate()
                .filter_map(|(i, n)| n.source_id().map(|id| (id, i))),
        )?;
        ids.sort_unstable();
        if ids.windows(2).any(|p| p[0].0 == p[1].0) {
            return Err(SolveError::MissingObject);
        }
        let mut known = budget.collect(
            scene
                .unsupported()
                .iter()
                .filter(|o| o.kind == UnsupportedKind::Constraint)
                .map(|o| o.source_id),
        )?;
        known.sort_unstable();
        let mut drivers = budget.collect((0..count).map(|_| None))?;
        let mut edges = budget.collect(
            scene
                .nodes
                .iter()
                .enumerate()
                .filter_map(|(i, n)| n.parent().map(|p| (p, i))),
        )?;
        // Scene indices are parent-first. Cache the whole chain's eligibility
        // once so shared ancestors cost no extra walks per constraint.
        let mut euler_chain = budget.filled(count, true)?;
        for (i, n) in scene.animation.nodes.iter().enumerate() {
            euler_chain[i] = n.parent.is_none_or(|p| euler_chain[p])
                && (0..=5).contains(&n.rotation_order)
                && scene
                    .animation
                    .stored_property(n.element, b"RotationOrder")
                    .is_none_or(|v| v.flags & 0xa000 == 0 && (0..=5).contains(&v.value_int));
        }
        let mut claimed = budget.filled(count, false)?;
        let mut sources = 0;
        for c in rules {
            let id = c.object.source_id.ok_or(SolveError::MissingObject)?;
            if known.binary_search(&id).is_err() {
                return Err(SolveError::MissingObject);
            }
            let unsupported = |reason| SolveError::Unsupported { id, reason };
            if !c.animation.is_empty() {
                return Err(unsupported("animated constraint properties"));
            }
            if !c.active || c.weight == 0.0 {
                continue;
            }
            let space = scene.bakes.space;
            if space.axes_converted()
                || space.mirror_axis.is_some()
                || space.root_rotation != sn::IDENTITY_QUAT
                || !positive(space.geometry_scale)
            {
                return Err(unsupported("axis conversion or invalid units"));
            }
            validate(c).map_err(unsupported)?;
            let directional = matches!(c.kind, Kind::Aim | Kind::SingleChainIk);
            let check_node = |i: usize| {
                if !euler_chain[i] {
                    return Err(unsupported(
                        "unsupported or animated rotation order in model chain",
                    ));
                }
                if i == 0 || !ordinary(scene, i, directional) {
                    return Err(unsupported("pivot, transform adjustment or scale helper"));
                }
                Ok(i)
            };
            let resolve = |o: Object<'_>| {
                let key = o.source_id.ok_or(SolveError::MissingObject)?;
                let k = ids
                    .binary_search_by_key(&key, |p| p.0)
                    .map_err(|_| SolveError::MissingObject)?;
                check_node(ids[k].1)
            };
            let driven = resolve(c.driven.ok_or(SolveError::MissingObject)?)?;
            if std::mem::replace(&mut claimed[driven], true) {
                return Err(unsupported("multiple constraints on one node"));
            }
            // A statically compensated child cannot follow a new parent
            // scale by ordinary matrix multiplication alone.
            if c.kind == Kind::Scale
                && scene.nodes[driven].children().iter().any(|&child| {
                    let elem = scene.animation.nodes[child].element;
                    scene
                        .animation
                        .stored_property(elem, b"InheritType")
                        .is_some_and(|p| matches!(p.value_int, 0 | 2))
                })
            {
                return Err(unsupported("nonstandard child scale inheritance"));
            }
            let direction = match c.kind {
                Kind::Aim => {
                    let up_node = c.world_up.map(resolve).transpose()?;
                    if let Some(up) = up_node {
                        budget.push(&mut edges, (up, driven))?;
                        sources += 1;
                    }
                    Direction::Aim { up_node }
                }
                Kind::SingleChainIk => {
                    let effector = resolve(c.effector.ok_or(SolveError::MissingObject)?)?;
                    let end = resolve(c.end_joint.ok_or(SolveError::MissingObject)?)?;
                    budget.push(&mut edges, (effector, driven))?;
                    sources += 1;
                    // Walk from end to first, never through an arbitrary
                    // descendant branch. Work is bounded by the chain limit.
                    let parent = |i: usize| {
                        scene.nodes[i]
                            .parent()
                            .ok_or(unsupported("IK end is outside the chain"))
                    };
                    let last = parent(end)?;
                    let (hinge, distal) = if parent(last)? == driven {
                        (last, None)
                    } else {
                        (parent(last)?, Some(last))
                    };
                    if parent(hinge)? != driven {
                        return Err(unsupported("expected a two- or three-segment IK chain"));
                    }
                    for node in [Some(hinge), distal, Some(end)].into_iter().flatten() {
                        check_node(node)?;
                        if std::mem::replace(&mut claimed[node], true) {
                            return Err(unsupported("competing rule on IK chain"));
                        }
                    }
                    Direction::Ik {
                        effector,
                        hinge,
                        distal,
                        end,
                    }
                }
                _ => Direction::None,
            };
            let total = c.targets.iter().map(|t| t.weight).sum::<f64>();
            let vector_pole = c.kind == Kind::SingleChainIk && c.pole_vector_type == Some(0);
            if (!vector_pole && !positive(total)) || c.targets.iter().any(|t| t.weight < 0.0) {
                return Err(unsupported("invalid or zero target weights"));
            }
            let mut active = Vec::new();
            for t in c.targets.iter().filter(|t| t.weight > 0.0) {
                let source = resolve(t.model)?;
                budget.push(&mut edges, (source, driven))?;
                budget.push(&mut active, (source, t.weight / total))?;
            }
            sources += active.len();
            drivers[driven] = Some(Driver {
                constraint: c,
                direction,
                sources: active,
            });
        }

        // Iterative Kahn traversal, including hierarchy edges so that even a
        // target two levels below another driver observes its final pose.
        edges.sort_unstable();
        let mut pending = budget.filled(count, 0usize)?;
        for &(_, to) in &edges {
            pending[to] += 1;
        }
        let mut order = Vec::new();
        budget.reserve(&mut order, count)?;
        order.extend((0..count).filter(|&i| pending[i] == 0));
        let mut next = 0;
        while next < order.len() {
            let i = order[next];
            next += 1;
            let first = edges.partition_point(|&(from, _)| from < i);
            for &(_, to) in edges[first..].iter().take_while(|&&(from, _)| from == i) {
                pending[to] -= 1;
                if pending[to] == 0 {
                    order.push(to);
                }
            }
        }
        if next != count {
            return Err(SolveError::Cycle);
        }
        Ok(Self {
            scene,
            drivers,
            order,
            sources,
        })
    }

    /// Evaluate the selected stack at a time in seconds, solve constraints,
    /// and refresh dependent world, geometry and skin cluster matrices.
    pub fn evaluate(&self, stack: Option<usize>, time: f64) -> Result<EvaluatedScene, SolveError> {
        let mut pose = self.scene.evaluate(stack, time)?;
        if self.sources == 0 {
            return Ok(pose);
        }
        for &i in &self.order {
            let Some(parent) = self.scene.nodes[i].parent() else {
                continue;
            };
            let world = pose.nodes[parent].node_to_world;
            if let Some(driver) = &self.drivers[i] {
                let local = if matches!(driver.direction, Direction::None) {
                    driver.solve(&pose, i, world, self.scene.bakes.space.geometry_scale)?
                } else {
                    driver.solve_direction(&mut pose, i, world)?
                };
                apply_local(&mut pose, i, local);
            }
            let n = &mut pose.nodes[i];
            n.node_to_world = Matrix(sn::matrix_mul(&world.0, &n.node_to_parent.0));
            n.geometry_to_world = Matrix(sn::matrix_mul(&n.node_to_world.0, &n.geometry_to_node.0));
            if !finite(n.node_to_world) || !finite(n.geometry_to_world) {
                return Err(SolveError::Transform { node: i });
            }
        }
        for (skin, (bone, bind)) in pose
            .skin_matrices
            .iter_mut()
            .zip(&self.scene.animation.clusters)
        {
            if let Some(i) = *bone {
                *skin = Matrix(sn::matrix_mul(&pose.nodes[i].node_to_world.0, bind));
                if !finite(*skin) {
                    return Err(SolveError::Transform { node: i });
                }
            }
        }
        Ok(pose)
    }

    /// Bake local TRS at explicit increasing sample times in seconds.
    /// The returned frame-major array includes the synthetic root. Split it
    /// with `chunks_exact(scene.nodes().len())`. Adjacent quaternion signs are
    /// aligned. No key reduction, property channels or extra times are added.
    ///
    /// At most 65,536 frames and 16 million total node, target, blend channel
    /// and cluster visits, charging nodes and blend channels per layer.
    /// Output allocation uses the scene allocation limit independently of the temporary pose used by each evaluation.
    pub fn bake(&self, stack: Option<usize>, times: &[f64]) -> Result<Vec<Transform>, SolveError> {
        let width = self.order.len();
        let layers = self.scene.animation.stack_layers(stack)?;
        let work = width
            .saturating_add(self.scene.animation.channels.len())
            .saturating_mul(layers.len().max(1))
            .saturating_add(self.sources)
            .saturating_add(self.scene.animation.clusters.len());
        if times.len() > 65_536 || times.len().saturating_mul(work) > 16_000_000 {
            return Err(SolveError::SampleLimit);
        }
        if !times.iter().all(|t| t.is_finite()) || times.windows(2).any(|w| w[0] >= w[1]) {
            return Err(SolveError::SampleTimes);
        }
        let mut frames: Vec<Transform> = Vec::new();
        Budget::new(self.scene.animation.allocation_limit)
            .reserve(&mut frames, width * times.len())?;
        for &time in times {
            for node in self.evaluate(stack, time)?.nodes {
                let mut local = node.local_transform;
                if frames.len() >= width {
                    let prev = frames[frames.len() - width].rotation;
                    let dot: f64 = prev.iter().zip(local.rotation).map(|(a, b)| a * b).sum();
                    if dot < 0.0 {
                        local.rotation = local.rotation.map(|v| -v);
                    }
                }
                frames.push(local);
            }
        }
        Ok(frames)
    }
}

fn positive(x: f64) -> bool {
    x.is_finite() && x > 0.0
}

fn finite(m: Matrix) -> bool {
    m.0.iter().all(|v| v.is_finite())
}

fn apply_local(pose: &mut EvaluatedScene, i: usize, local: Transform) {
    pose.nodes[i].local_transform = local;
    pose.nodes[i].node_to_parent = Matrix(sn::transform_to_matrix(&sn::Transform {
        translation: local.translation,
        rotation: local.rotation,
        scale: local.scale,
    }));
}

fn ordinary(scene: &Scene, i: usize, allow_joint_rotation: bool) -> bool {
    let n = &scene.animation.nodes[i];
    let p = n.props;
    let a = n.adjust;
    let fields: [(&[u8], [f64; 3]); 6] = [
        (b"PreRotation", p.pre_rotation),
        (b"PostRotation", p.post_rotation),
        (b"RotationOffset", p.rotation_offset),
        (b"RotationPivot", p.rotation_pivot),
        (b"ScalingOffset", p.scaling_offset),
        (b"ScalingPivot", p.scaling_pivot),
    ];
    !n.is_scale_helper
        && n.own_helper.is_none()
        && n.translation_scale.is_none()
        && n.inherited_scale.is_none()
        && a.post_scale == 1.0
        && a.pre_scale == 1.0
        && a.post_rotation == sn::IDENTITY_QUAT
        && a.pre_rotation == sn::IDENTITY_QUAT
        && fields.iter().all(|(name, value)| {
            (*value == [0.0; 3]
                || (allow_joint_rotation && matches!(*name, b"PreRotation" | b"PostRotation")))
                && scene
                    .animation
                    .stored_property(n.element, name)
                    .is_none_or(|v| v.flags & 0xa000 == 0)
        })
}

fn validate(c: &Constraint<'_>) -> Result<(), &'static str> {
    let binding: &[u8] = match c.kind {
        Kind::Parent => b"Source (Parent)",
        Kind::Aim => b"Aim At Object",
        Kind::SingleChainIk => b"Pole Vector Object",
        Kind::Position | Kind::Rotation | Kind::Scale => b"Source",
        Kind::Other => return Err("unsupported constraint kind"),
    };
    // Validate every role even if a target happens to have zero weight.
    if c.targets.iter().any(|t| t.binding != binding)
        || (c.kind != Kind::Aim && c.world_up.is_some())
        || (c.kind != Kind::SingleChainIk && (c.effector.is_some() || c.end_joint.is_some()))
    {
        return Err("model binding incompatible with constraint kind");
    }
    if c.kind == Kind::Aim {
        if c.driven_binding != Some(b"Constrained Object") {
            return Err("expected an aim constrained object");
        }
        match (c.world_up_type, c.world_up) {
            (Some(0 | 3), None) | (Some(1 | 2), Some(_)) => {}
            _ => return Err("missing or incompatible aim up reference"),
        }
    }
    if c.kind == Kind::SingleChainIk {
        if c.driven_binding != Some(b"First Joint") {
            return Err("expected an IK first joint");
        }
        match (c.pole_vector_type, c.targets.len()) {
            (Some(0), 0) | (Some(1), 1) => {}
            _ => return Err("expected a vector pole or a single pole object"),
        }
    }
    if !(0.0..=1.0).contains(&c.weight) {
        return Err("overall weight outside 0..1");
    }
    if matches!(c.kind, Kind::Rotation | Kind::Parent | Kind::Scale) && c.targets.len() != 1 {
        return Err("expected a single source");
    }
    if matches!(
        c.kind,
        Kind::Rotation | Kind::Parent | Kind::Aim | Kind::SingleChainIk
    ) && c.rotation_axes != [true; 3]
    {
        return Err("partial rotation axes");
    }
    if c.kind == Kind::Parent && c.scale_axes != [false; 3] {
        return Err("parent scale axes");
    }
    let identity = Offset {
        translation: [0.; 3],
        rotation: [0.; 3],
        scale: [1.; 3],
    };
    if (c.kind != Kind::Position && c.offset.translation != identity.translation)
        || (!matches!(c.kind, Kind::Rotation | Kind::Aim) && c.offset.rotation != identity.rotation)
        || (c.kind != Kind::Scale && c.offset.scale != identity.scale)
        || !c.offset.scale.into_iter().all(positive)
        || c.targets.iter().any(|t| {
            t.offset.scale != identity.scale || (c.kind != Kind::Parent && t.offset != identity)
        })
    {
        return Err("unsupported offset");
    }
    Ok(())
}

// TRS decomposition is only meaningful for non-singular, orthogonal bases.
// Compare each axis against its reconstruction relative to its own length.
fn decompose(world: Matrix, uniform: bool) -> Option<sn::Transform> {
    let result = sn::matrix_to_transform(&world.0);
    let restored = sn::transform_to_matrix(&result);
    for (i, &scale) in result.scale.iter().enumerate() {
        let tolerance = 1e-9 * scale;
        if !positive(scale) || (uniform && (scale - result.scale[0]).abs() > tolerance) {
            return None;
        }
        let axis = Matrix(restored).column(i);
        if !axis
            .iter()
            .zip(world.column(i))
            .all(|(a, b)| (a - b).abs() <= tolerance)
        {
            return None;
        }
    }
    Some(result)
}

fn blend_rotation(a: sn::Quat, b: sn::Quat, weight: f64) -> sn::Quat {
    if weight == 1.0 {
        return b;
    }
    let dot: f64 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    // acos(dot) can round to zero for a small but representable rotation.
    if dot.abs() > 0.999_999 {
        let q: sn::Quat =
            std::array::from_fn(|j| (1.0 - weight) * a[j] + weight.copysign(dot) * b[j]);
        let norm = q.iter().map(|x| x * x).sum::<f64>().sqrt();
        return q.map(|x| x / norm);
    }
    crate::animation::slerp(a, b, weight)
}

impl Driver<'_> {
    fn target_position(&self, pose: &EvaluatedScene) -> sn::Vec3 {
        // Neumaier summation retains small terms even if two much
        // larger contributions cancel.
        let mut sum = [0.0_f64; 3];
        let mut correction = [0.0; 3];
        for &(s, weight) in &self.sources {
            let p = pose.nodes[s].node_to_world.column(3);
            for j in 0..3 {
                let term = weight * p[j];
                let prev = sum[j];
                let next = prev + term;
                correction[j] += if prev.abs() >= term.abs() {
                    (prev - next) + term
                } else {
                    (term - next) + prev
                };
                sum[j] = next;
            }
        }
        std::array::from_fn(|j| sum[j] + correction[j])
    }

    fn solve(
        &self,
        pose: &EvaluatedScene,
        i: usize,
        parent: Matrix,
        units: f64,
    ) -> Result<Transform, SolveError> {
        let c = self.constraint;
        let err = || SolveError::Transform { node: i };
        let mut local = pose.nodes[i].local_transform;
        let blend = |a: f64, b: f64| (1.0 - c.weight) * a + c.weight * b;
        let source = self.sources[0].0;
        let target = pose.nodes[source].node_to_world;
        if matches!(c.kind, Kind::Position | Kind::Parent) {
            let det = sn::matrix_determinant(&parent.0);
            if !det.is_finite() || det.abs() < 1e-150 {
                return Err(err());
            }
            let point = if c.kind == Kind::Position {
                let mean = self.target_position(pose);
                std::array::from_fn(|j| mean[j] + c.offset.translation[j] * units)
            } else {
                target.transform_point(c.targets[0].offset.translation.map(|x| x * units))
            };
            let relative = Matrix(sn::matrix_invert(&parent.0)).transform_point(point);
            for (j, value) in relative.into_iter().enumerate() {
                if c.translation_axes[j] {
                    local.translation[j] = blend(local.translation[j], value);
                }
            }
        }
        if c.kind != Kind::Position {
            let parent = decompose(parent, true).ok_or_else(err)?;
            let target = decompose(target, false).ok_or(SolveError::Transform { node: source })?;
            if !local.scale.into_iter().all(positive)
                || !pose.nodes[source]
                    .local_transform
                    .scale
                    .into_iter()
                    .all(positive)
            {
                return Err(err());
            }
            if c.kind == Kind::Scale {
                for j in 0..3 {
                    if c.scale_axes[j] {
                        let value = target.scale[j] / parent.scale[j] * c.offset.scale[j];
                        local.scale[j] = blend(local.scale[j], value);
                        if !positive(value) || !positive(local.scale[j]) {
                            return Err(err());
                        }
                    }
                }
            } else {
                let offset = if c.kind == Kind::Parent {
                    c.targets[0].offset.rotation
                } else {
                    c.offset.rotation
                };
                let [x, y, z, w] = parent.rotation;
                let relative = sn::mul_quat([-x, -y, -z, w], target.rotation);
                let goal = sn::mul_quat(relative, sn::euler_to_quat(offset, 0));
                local.rotation = blend_rotation(local.rotation, goal, c.weight);
            }
        }
        Ok(local)
    }
}
