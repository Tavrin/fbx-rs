use super::dual;
use crate::{
    api_alloc::Budget, EvaluatedScene, Matrix, Scene, SkinCluster, SkinDeformer, SkinVertex,
    SkinningMethod,
};

/// Failure when evaluating world-space mesh positions for a pose.
#[non_exhaustive]
#[derive(Debug)]
pub enum DeformError {
    /// The node does not reference a mesh.
    MissingMesh,
    /// The pose arrays do not match the scene or have missing data.
    InvalidPose,
    /// The skin, its bindings or a sampled transform cannot be interpreted.
    Unsupported(&'static str),
    /// A position, factor or weight is non-finite.
    NonFinite,
    /// The output or temporary storage would exceed the scene's allocation budget.
    Storage(crate::Error),
    /// Too many deformer visits for a single pose.
    WorkLimit,
}

impl std::fmt::Display for DeformError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingMesh => out.write_str("node has no mesh"),
            Self::InvalidPose => out.write_str("incompatible mesh or pose data"),
            Self::Unsupported(why) => write!(out, "unsupported mesh deformation ({why})"),
            Self::NonFinite => out.write_str("non-finite mesh deformation"),
            Self::Storage(e) => e.fmt(out),
            Self::WorkLimit => out.write_str("mesh deformation work limit reached"),
        }
    }
}

impl std::error::Error for DeformError {}

impl Scene {
    /// Evaluate world-space control points of the mesh on `node`.
    ///
    /// Pass a pose from this scene, such as [`Scene::evaluate`] or
    /// [`crate::constraints::Solver::evaluate`]. Matching dimensions cannot
    /// detect poses from unrelated files. Use `mesh.positions().indices()` to
    /// map each polygon corner to an output point. Do not apply a second
    /// world transform to the result.
    ///
    /// Animated in-between blend shapes are accumulated in geometry space.
    /// Then a linear, rigid, dual-quaternion or blended skin uses normalized,
    /// nonnegative influences and the evaluated cluster matrices. Dual
    /// quaternions blend orientation and translation together. Signed axis
    /// scales are averaged separately and applied before rotation. Shear is
    /// projected to TRS for the dual-quaternion contribution. Blended skins
    /// interpolate the two world positions by [`crate::SkinVertex::dq_weight`].
    /// Unweighted points follow the selected instance's geometry transform.
    /// Normals and tangents are
    /// outside this operation. The original mesh remains unchanged.
    ///
    /// # Errors
    ///
    /// Returns [`DeformError`] for incompatible inputs, multiple skins,
    /// shared skinned meshes, missing bindings, singular dual-quaternion
    /// transforms, dual-quaternion blend factors outside 0 to 1, non-finite output,
    /// allocation failure or over 32 million visits to deformer data.
    pub fn deformed_positions(
        &self,
        node: usize,
        pose: &EvaluatedScene,
    ) -> Result<Vec<[f64; 3]>, DeformError> {
        use DeformError::*;
        let mesh = self
            .nodes()
            .get(node)
            .and_then(|n| n.mesh())
            .and_then(|i| self.meshes().get(i))
            .ok_or(MissingMesh)?;
        if pose.nodes.len() != self.nodes().len()
            || pose.skin_matrices.len() != self.skin_clusters().len()
            || pose.blend_weights.len() != self.blend_channels().len()
        {
            return Err(InvalidPose);
        }
        if mesh.instance_deformers {
            return Err(Unsupported("instance-specific deformers on a shared mesh"));
        }
        let world = pose.nodes[node].geometry_to_world;
        let skin = match mesh.skin_deformers() {
            [] => None,
            [id] => {
                let skin = self.skin_deformers().get(*id).ok_or(InvalidPose)?;
                if mesh.instances().len() > 1 {
                    return Err(Unsupported("shared skinned mesh"));
                }
                if skin.incomplete || skin.clusters.is_empty() {
                    return Err(Unsupported("missing bone"));
                }
                Some(skin)
            }
            _ => return Err(Unsupported("multiple skins")),
        };
        let mut left = 32_000_000usize;
        let mut spend = |n: usize| {
            left = left.checked_sub(n).ok_or(WorkLimit)?;
            Ok::<_, DeformError>(())
        };
        // A single instance bakes its geometric transform into base positions.
        // Sparse shape deltas are vectors and need only its linear part.
        // Shared meshes instead keep the transform on each evaluated node.
        let basis = if mesh.instances().len() == 1 && !mesh.blend_deformers().is_empty() {
            spend(self.bakes.geometry_transforms.len())?;
            self.bakes
                .geometry_transforms
                .iter()
                .find(|(i, _)| *i == node)
                .map(|&(_, mut m)| {
                    m.0[9..].fill(0.0);
                    m
                })
        } else {
            None
        };
        let source = mesh.positions().values();
        spend(source.len())?;
        let budget = Budget::new(self.animation.allocation_limit);
        let mut out = budget.collect(source.iter().copied()).map_err(Storage)?;
        for &id in mesh.blend_deformers() {
            let blend = self.blend_deformers().get(id).ok_or(InvalidPose)?;
            spend(blend.channels.len() + 1)?;
            for &i in &blend.channels {
                let keys = &self.blend_channels().get(i).ok_or(InvalidPose)?.keyframes;
                let weight = pose.blend_weights[i];
                if !weight.is_finite() {
                    return Err(NonFinite);
                }
                spend(keys.len())?;
                for (j, factor) in crate::scene_deform::blend_factors(keys, weight)
                    .into_iter()
                    .flatten()
                {
                    if factor == 0. {
                        continue;
                    }
                    if !factor.is_finite() {
                        return Err(NonFinite);
                    }
                    let shape = self.blend_shapes().get(keys[j].shape).ok_or(InvalidPose)?;
                    spend(shape.offset_vertices.len())?;
                    for (k, &index) in shape.offset_vertices.iter().enumerate() {
                        let &offset = shape.position_offsets.get(k).ok_or(InvalidPose)?;
                        let offset = basis.map_or(offset, |m| m.transform_point(offset));
                        let p = out.get_mut(index as usize).ok_or(InvalidPose)?;
                        let w = shape.offset_weights.get(k).copied().unwrap_or(1.) * factor;
                        for (v, d) in p.iter_mut().zip(offset) {
                            *v += w * d
                        }
                    }
                }
            }
        }
        let mut sampler = if let Some(skin) = skin {
            let palette = if matches!(
                skin.skinning_method,
                SkinningMethod::DualQuaternion | SkinningMethod::BlendedDqLinear
            ) {
                spend(skin.clusters.len())?;
                budget.filled(skin.clusters.len(), None).map_err(Storage)?
            } else {
                Vec::new()
            };
            Some(SampledSkin {
                skin,
                palette,
                matrices: &pose.skin_matrices,
                clusters: self.skin_clusters(),
            })
        } else {
            None
        };
        for (i, p) in out.iter_mut().enumerate() {
            let weighted = if let Some(sampler) = &mut sampler {
                let vertex = sampler.skin.vertices.get(i).ok_or(InvalidPose)?;
                spend(vertex.num_weights)?;
                sampler.position(vertex, *p)?
            } else {
                None
            };
            *p = weighted.unwrap_or_else(|| world.transform_point(*p));
            if !p.iter().all(|v| v.is_finite()) {
                return Err(NonFinite);
            }
        }
        Ok(out)
    }
}

// A palette belongs to this pose and this deformer only. Populate each
// entry on demand so linear-only vertices can use a singular matrix.
struct SampledSkin<'a> {
    skin: &'a SkinDeformer,
    matrices: &'a [Matrix],
    clusters: &'a [SkinCluster],
    palette: Vec<Option<dual::Bone>>,
}

impl SampledSkin<'_> {
    /// None means no positive influences. The caller handles the instance transform.
    fn position(
        &mut self,
        vertex: &SkinVertex,
        point: [f64; 3],
    ) -> Result<Option<[f64; 3]>, DeformError> {
        use DeformError::*;
        let mut sum = [0.; 3];
        let mut total = 0.;
        let mut dq = dual::Blend::default();
        let mut factor = 0.;
        let weights = self
            .skin
            .weights
            .get(vertex.weight_begin..)
            .and_then(|w| w.get(..vertex.num_weights))
            .ok_or(InvalidPose)?;
        if !self.palette.is_empty() {
            factor = vertex.dq_weight;
            if !factor.is_finite() {
                return Err(NonFinite);
            }
            if !(0.0..=1.0).contains(&factor) {
                return Err(Unsupported("dual-quaternion blend factor outside 0..1"));
            }
        }
        // A common factor cancels from the blend. Rescaling by the
        // largest influence keeps the DQ norm away from overflow and
        // underflow even if the authored weights sum to 1e-250.
        let mut divisor = None;
        for w in weights {
            if !w.weight.is_finite() {
                return Err(NonFinite);
            }
            if w.weight == 0. {
                continue;
            }
            if w.weight < 0. {
                return Err(Unsupported("negative influence"));
            }
            let id = *self.skin.clusters.get(w.cluster_index).ok_or(InvalidPose)?;
            let cluster = self.clusters.get(id).ok_or(InvalidPose)?;
            if cluster.bone_node.is_none() {
                return Err(Unsupported("missing bone"));
            }
            if cluster.geometry_to_bone.0[..9].iter().all(|&x| x == 0.) {
                return Err(Unsupported("missing bind transform"));
            }
            let matrix = self.matrices[id];
            let weight = if self.palette.is_empty() {
                w.weight
            } else {
                w.weight / *divisor.get_or_insert(w.weight)
            };
            if factor > 0. {
                let slot = &mut self.palette[w.cluster_index];
                let bone = match slot {
                    Some(bone) => bone,
                    None => slot.insert(dual::Bone::from_matrix(matrix)?),
                };
                dq.add(bone, weight);
            }
            if factor < 1. {
                let q = matrix.transform_point(point);
                for (v, x) in sum.iter_mut().zip(q) {
                    *v += x * weight
                }
            }
            total += weight;
        }

        if !total.is_finite() {
            return Err(NonFinite);
        }
        if total == 0. {
            return Ok(None);
        }
        if factor == 0. {
            return Ok(Some(sum.map(|v| v / total)));
        }
        let dual = dq.transform(point, total)?;
        if factor == 1. {
            return Ok(Some(dual));
        }
        Ok(Some(std::array::from_fn(|j| {
            (1. - factor) * (sum[j] / total) + factor * dual[j]
        })))
    }
}
