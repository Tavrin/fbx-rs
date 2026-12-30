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
        let mut points = Vec::new();
        if let Some(mesh) = self
            .scene
            .meshes()
            .iter()
            .max_by_key(|mesh| mesh.triangles().len())
        {
            let triangles = mesh.triangles().as_chunks::<3>().0;
            let stride = triangles.len().div_ceil(20_000).max(1);
            for triangle in triangles.iter().step_by(stride) {
                for &corner in triangle {
                    let p = mesh
                        .positions()
                        .get(corner as usize)
                        .ok_or_else(|| JsValue::from_str("Missing position"))?;
                    let p = p.map(|x| x as f32);
                    if !p.iter().all(|x| x.is_finite()) {
                        return Err(JsValue::from_str("Position outside the preview range"));
                    }
                    points.extend(p);
                }
            }
        }
        Ok(points)
    }
}
