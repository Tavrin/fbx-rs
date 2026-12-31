//! A browser-specific adapter. The parser and scene API are the ordinary Rust crate.
#![forbid(unsafe_code)]

use fbx_rs::{Limits, Scene};
use wasm_bindgen::prelude::*;

/// Owned by one worker. Call `free()` after copying the summary and preview.
#[wasm_bindgen]
pub struct Imported {
    scene: Scene,
}

/// Load a complete scene before asking for any display data.
#[wasm_bindgen]
pub fn import_fbx(bytes: &[u8]) -> Result<Imported, JsValue> {
    let limits = Limits {
        max_input_bytes: 64 << 20,
        max_allocation: 256 << 20,
        max_decompressed_bytes: 256 << 20,
        ..Limits::default()
    };
    fbx_rs::load_with_limits(bytes, &Default::default(), &limits)
        .map(|scene| Imported { scene })
        .map_err(|error| JsValue::from_str(&error.to_string()))
}

#[wasm_bindgen]
impl Imported {
    #[wasm_bindgen(getter)]
    pub fn version(&self) -> u32 {
        self.scene.settings().version()
    }

    #[wasm_bindgen(getter)]
    pub fn binary(&self) -> bool {
        !self.scene.settings().is_ascii()
    }

    #[wasm_bindgen(getter)]
    pub fn meshes(&self) -> usize {
        self.scene.meshes().len()
    }

    #[wasm_bindgen(getter)]
    pub fn triangles(&self) -> usize {
        self.scene
            .meshes()
            .iter()
            .map(|mesh| mesh.triangles().len() / 3)
            .sum()
    }

    #[wasm_bindgen(getter)]
    pub fn materials(&self) -> usize {
        self.scene.materials().len()
    }

    #[wasm_bindgen(getter)]
    pub fn stacks(&self) -> usize {
        self.scene.animation_stacks().len()
    }

    #[wasm_bindgen(getter)]
    pub fn clusters(&self) -> usize {
        self.scene.skin_clusters().len()
    }

    #[wasm_bindgen(getter)]
    pub fn warnings(&self) -> usize {
        self.scene.warnings().len()
    }

    #[wasm_bindgen(getter)]
    pub fn unsupported(&self) -> usize {
        self.scene.unsupported().len()
    }

    /// Evaluate the first clip at its midpoint, or the default pose on a static file.
    pub fn pose_nodes(&self) -> Result<usize, JsValue> {
        let stack = self.scene.animation_stacks().first();
        let time = stack.map_or(0.0, |s| s.time_begin * 0.5 + s.time_end * 0.5);
        self.scene
            .evaluate(stack.map(|_| 0), time)
            .map(|pose| pose.nodes.len())
            .map_err(|error| JsValue::from_str(&error.to_string()))
    }

    /// Sample the largest mesh in local space. Full counts cover every mesh.
    pub fn preview(&self) -> Result<Vec<f32>, JsValue> {
        let mesh = self
            .scene
            .meshes()
            .iter()
            .max_by_key(|m| m.triangles().len());
        mesh.map(sample).unwrap_or_else(|| Ok(Vec::new()))
    }

    /// Compact indices for the hierarchy. Parents precede children in Scene.
    pub fn hierarchy(&self) -> Vec<i32> {
        self.scene
            .nodes()
            .iter()
            .take(10_000)
            .flat_map(|node| {
                let kind = if node.mesh().is_some() {
                    1
                } else if node.bone().is_some() {
                    2
                } else if node.camera().is_some() {
                    3
                } else if node.light().is_some() {
                    4
                } else {
                    0
                };
                [
                    node.parent().map_or(-1, |i| i as i32),
                    node.mesh().map_or(-1, |i| i as i32),
                    kind,
                ]
            })
            .collect()
    }

    #[wasm_bindgen(getter)]
    pub fn nodes(&self) -> usize {
        self.scene.nodes().len()
    }

    pub fn node_name(&self, index: usize) -> Option<String> {
        self.scene.nodes().get(index).map(|v| label(v.name()))
    }

    pub fn mesh_name(&self, index: usize) -> Option<String> {
        self.scene.meshes().get(index).map(|v| label(v.name()))
    }

    pub fn mesh_size(&self, index: usize) -> usize {
        self.scene
            .meshes()
            .get(index)
            .map_or(0, |v| v.triangles().len() / 3)
    }

    pub fn clip_name(&self, index: usize) -> Option<String> {
        self.scene
            .animation_stacks()
            .get(index)
            .map(|v| label(&v.name))
    }

    pub fn clip_times(&self) -> Vec<f64> {
        self.scene
            .animation_stacks()
            .iter()
            .take(256)
            .flat_map(|v| [v.time_begin, v.time_end])
            .collect()
    }

    pub fn mesh_points(&self, index: usize) -> Result<Vec<f32>, JsValue> {
        sample(self.mesh(index)?)
    }

    /// One slot per sampled triangle, including triangles from n-gons.
    pub fn mesh_slots(&self, index: usize) -> Result<Vec<u32>, JsValue> {
        let mesh = self.mesh(index)?;
        let faces = mesh.faces();
        Ok(triangles(mesh)
            .map(|t| {
                let i = faces.partition_point(|f| f.begin <= t[0]);
                mesh.face_material()
                    .get(i.saturating_sub(1))
                    .copied()
                    .unwrap_or(0)
            })
            .collect())
    }

    /// Slot, scene material index (-1 if unassigned), face count, triangle count.
    /// Instance connections override the shared geometry's material table.
    pub fn assignments(&self, index: usize, node: Option<usize>) -> Result<Vec<i32>, JsValue> {
        let mesh = self.mesh(index)?;
        let slots = self
            .scene
            .nodes()
            .get(node.unwrap_or(usize::MAX))
            .filter(|n| n.mesh() == Some(index) && !n.materials().is_empty())
            .map_or(mesh.materials(), |n| n.materials());
        Ok(mesh
            .parts()
            .iter()
            .take(256)
            .flat_map(|part| {
                let slot = part.material_slot() as usize;
                [
                    slot as i32,
                    slots.get(slot).map_or(-1, |&i| i as i32),
                    part.face_indices().len() as i32,
                    part.num_triangles() as i32,
                ]
            })
            .collect())
    }

    /// Control points, polygons, material parts, UV sets, skin and blend counts.
    pub fn mesh_details(&self, index: usize) -> Result<Vec<u32>, JsValue> {
        let m = self.mesh(index)?;
        Ok(vec![
            m.num_vertices() as u32,
            m.faces().len() as u32,
            m.parts().len() as u32,
            m.uv_sets().len() as u32,
            m.skin_deformers().len() as u32,
            m.blend_deformers().len() as u32,
        ])
    }

    /// Authored skin method for the selected mesh.
    pub fn skin_method(&self, index: usize) -> Option<String> {
        use fbx_rs::SkinningMethod;
        let mesh = self.scene.meshes().get(index)?;
        let &[skin] = mesh.skin_deformers() else {
            return None;
        };
        Some(
            match self.scene.skin_deformers().get(skin)?.skinning_method {
                SkinningMethod::Linear => "Linear",
                SkinningMethod::Rigid => "Rigid",
                SkinningMethod::DualQuaternion => "Dual quaternion",
                SkinningMethod::BlendedDqLinear => "Blended",
                _ => "Other",
            }
            .into(),
        )
    }

    pub fn material_label(&self, index: usize) -> Option<String> {
        self.scene.materials().get(index).map(|m| {
            let mut name = label(m.name());
            if name.is_empty() {
                name = format!("Material #{}", index);
            }
            if !m.shading_model().is_empty() {
                name.push_str(" · ");
                name.push_str(&label(m.shading_model()));
            }
            name
        })
    }

    /// Sample a pose and the visible mesh from the same evaluation.
    pub fn frame(
        &self,
        node: usize,
        stack: Option<usize>,
        time: f64,
        mesh: Option<usize>,
    ) -> Result<Frame, JsValue> {
        let pose = self
            .scene
            .evaluate(stack, time)
            .map_err(|error| JsValue::from_str(&error.to_string()))?;
        let n = pose
            .nodes
            .get(node)
            .ok_or_else(|| JsValue::from_str("Unknown pose node"))?;
        let t = n.local_transform;
        let mut values = Vec::with_capacity(25);
        values.extend(t.translation);
        values.extend(t.rotation);
        values.extend(t.scale);
        values.extend(n.node_to_world.column(3));
        values.extend(n.geometry_to_world.0);
        if !values.iter().all(|v| v.is_finite()) {
            return Err(JsValue::from_str("Non-finite pose transform"));
        }
        let points = if let Some(i) = mesh {
            let m = self.mesh(i)?;
            if self.scene.nodes()[node].mesh() != Some(i) {
                return Err(JsValue::from_str("Mesh and node do not match"));
            }
            if m.skin_deformers().is_empty() && m.blend_deformers().is_empty() {
                Ok(None)
            } else {
                self.scene
                    .deformed_positions(node, &pose)
                    .map_err(|e| JsValue::from_str(&e.to_string()))
                    .and_then(|xyz| sample_positions(m, &xyz, Ok))
                    .map(Some)
            }
        } else {
            Ok(None)
        };
        Ok(Frame { values, points })
    }

    /// The original pose-only adapter does not request geometry.
    pub fn pose(&self, node: usize, stack: Option<usize>, time: f64) -> Result<Vec<f64>, JsValue> {
        self.frame(node, stack, time, None).map(|f| f.values)
    }
}

/// A worker reads both arrays before releasing the frame.
#[wasm_bindgen]
pub struct Frame {
    values: Vec<f64>,
    points: Result<Option<Vec<f64>>, JsValue>,
}

#[wasm_bindgen]
impl Frame {
    pub fn take_pose(&mut self) -> Vec<f64> {
        std::mem::take(&mut self.values)
    }
    pub fn take_points(&mut self) -> Result<Option<Vec<f64>>, JsValue> {
        std::mem::replace(&mut self.points, Ok(None))
    }
}

impl Imported {
    fn mesh(&self, index: usize) -> Result<&fbx_rs::Mesh, JsValue> {
        self.scene
            .meshes()
            .get(index)
            .ok_or_else(|| JsValue::from_str("Unknown mesh"))
    }
}

fn label(name: &str) -> String {
    name.chars().take(128).collect()
}

fn triangles(mesh: &fbx_rs::Mesh) -> impl Iterator<Item = &[u32; 3]> {
    let triangles = mesh.triangles().as_chunks::<3>().0;
    triangles
        .iter()
        .step_by(triangles.len().div_ceil(20_000).max(1))
}

fn sample(mesh: &fbx_rs::Mesh) -> Result<Vec<f32>, JsValue> {
    sample_positions(mesh, mesh.positions().values(), |p| {
        let v = p.map(|x| x as f32);
        if v.iter().all(|x| x.is_finite()) {
            Ok(v)
        } else {
            Err(JsValue::from_str("Position outside the preview range"))
        }
    })
}

// Preserve world-space precision until the preview subtracts its center.
fn sample_positions<T>(
    mesh: &fbx_rs::Mesh,
    xyz: &[[f64; 3]],
    convert: impl Fn([f64; 3]) -> Result<[T; 3], JsValue>,
) -> Result<Vec<T>, JsValue> {
    let mut points = Vec::new();
    for triangle in triangles(mesh) {
        for &corner in triangle {
            let p = mesh
                .positions()
                .indices()
                .get(corner as usize)
                .and_then(|&i| xyz.get(i as usize))
                .ok_or_else(|| JsValue::from_str("Missing position"))?;
            points.extend(convert(*p)?);
        }
    }
    Ok(points)
}
