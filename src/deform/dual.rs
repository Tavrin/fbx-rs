//! Per-pose dual-quaternion palette and per-control-point accumulation.
//! Rotation and translation share a quaternion sign. Scale is independent.

use super::DeformError;
use crate::scene_node::{self as sn, Quat, Vec3};
use crate::Matrix;

#[derive(Clone, Copy, Default)]
pub(super) struct Bone {
    rotation: Quat,
    dual: Quat,
    scale: Vec3,
}

impl Bone {
    pub(super) fn from_matrix(matrix: Matrix) -> Result<Self, DeformError> {
        if !matrix.0.iter().all(|v| v.is_finite()) {
            return Err(DeformError::NonFinite);
        }
        // Use the same signed TRS projection as the imported cluster's
        // geometry_to_world_transform, this time on the sampled matrix.
        // A collapsed basis has no unique orientation for a DQ blend.
        let det = sn::matrix_determinant(&matrix.0);
        if !det.is_finite() {
            return Err(DeformError::NonFinite);
        }
        if det == 0. {
            return Err(DeformError::Unsupported(
                "singular dual-quaternion transform",
            ));
        }
        let transform = sn::matrix_to_transform(&matrix.0);
        if !transform.scale.iter().all(|v| v.is_finite()) {
            return Err(DeformError::NonFinite);
        }
        if transform.scale.contains(&0.) {
            return Err(DeformError::Unsupported(
                "singular dual-quaternion transform",
            ));
        }
        let [x, y, z] = transform.translation.map(|v| v * 0.5);
        let rotation = transform.rotation;
        let dual = sn::mul_quat([x, y, z, 0.], rotation);
        Ok(Self {
            rotation,
            dual,
            scale: transform.scale,
        })
    }
}

#[derive(Default)]
pub(super) struct Blend {
    reference: Option<Quat>,
    sum: Bone,
}

impl Blend {
    // All incoming weights are positive. Source influences are sorted by
    // descending weight, so the first rotation anchors the hemisphere.
    pub(super) fn add(&mut self, bone: &Bone, weight: f64) {
        let reference = self.reference.get_or_insert(bone.rotation);
        let dot = reference
            .iter()
            .zip(bone.rotation)
            .map(|(a, b)| a * b)
            .sum::<f64>();
        let signed = if dot < 0. { -weight } else { weight };
        for j in 0..4 {
            self.sum.rotation[j] += bone.rotation[j] * signed;
            self.sum.dual[j] += bone.dual[j] * signed;
        }
        for j in 0..3 {
            self.sum.scale[j] += bone.scale[j] * weight;
        }
    }

    pub(super) fn transform(self, point: Vec3, total: f64) -> Result<Vec3, DeformError> {
        let norm = self.sum.rotation.iter().map(|q| q * q).sum::<f64>().sqrt();
        if !norm.is_finite() {
            return Err(DeformError::NonFinite);
        }
        if norm == 0. {
            return Err(DeformError::Unsupported(
                "undefined dual-quaternion rotation",
            ));
        }
        let rotation = self.sum.rotation.map(|v| v / norm);
        let dual = self.sum.dual.map(|v| v / norm);
        let [x, y, z, w] = rotation;
        // Only the vector part of twice dual * conjugate(real) contributes
        // to translation. A dual component parallel to real cancels here.
        let translation = sn::mul_quat(dual, [-x, -y, -z, w]);
        let scaled = std::array::from_fn(|j| point[j] * (self.sum.scale[j] / total));
        let rotated = sn::quat_rotate_vec3(rotation, scaled);
        Ok(std::array::from_fn(|j| rotated[j] + 2. * translation[j]))
    }
}
