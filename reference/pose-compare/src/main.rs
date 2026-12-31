//! Compare deformed world positions with ufbx on trusted qualification fixtures.
//! The C reference is a dependency of this standalone tool only.
use std::fs;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut files = std::env::args_os()
        .skip(1)
        .map(std::path::PathBuf::from)
        .collect::<Vec<_>>();
    files.sort();
    if files.is_empty() {
        return Err("Usage: pose-compare <input.fbx> [more.fbx ...]".into());
    }
    let mut total = 0usize;
    let mut failures = 0;
    for path in files {
        let name = path
            .file_name()
            .ok_or("Missing file name")?
            .to_string_lossy();
        let data = fs::read(&path)?;
        let rust = match fbx_rs::load(&data, &Default::default()) {
            Ok(s) => s,
            Err(e) => {
                println!("failed,{name},{e}");
                failures += 1;
                continue;
            }
        };
        let axes = ufbx::axes_right_handed_y_up();
        let u = ufbx::load_memory(
            &data,
            ufbx::LoadOpts {
                generate_missing_normals: true,
                normalize_normals: true,
                target_axes: axes,
                target_camera_axes: axes,
                target_light_axes: axes,
                target_unit_meters: 1.,
                file_format: ufbx::FileFormat::Fbx,
                space_conversion: ufbx::SpaceConversion::ModifyGeometry,
                geometry_transform_handling: ufbx::GeometryTransformHandling::ModifyGeometry,
                inherit_mode_handling: ufbx::InheritModeHandling::Compensate,
                handedness_conversion_axis: ufbx::MirrorAxis::Z,
                ..Default::default()
            },
        )
        .map_err(|e| format!("Reference import failed for {name}: {e:?}"))?;
        let (a, b) = (u.anim.time_begin, u.anim.time_end);
        let mut visited = 0usize;
        for skin in rust.skin_deformers() {
            println!(
                "skin,{name},{:?},{},{},{}",
                skin.skinning_method,
                skin.clusters.len(),
                skin.vertices.len(),
                skin.vertices
                    .iter()
                    .filter(|v| v.dq_weight > 0. && v.dq_weight < 1.)
                    .count()
            )
        }
        println!(
            "rig,{name},{},{},{},{},{},{a},{b}",
            rust.nodes().len(),
            rust.meshes().len(),
            rust.skin_deformers().len(),
            rust.blend_channels().len(),
            rust.animation_stacks().len()
        );
        if u.anim_stacks.len() != rust.animation_stacks().len() {
            return Err(format!("Animation stack count differs in {name}").into());
        }
        for track in 0..u.anim_stacks.len().max(1) {
            let take = (!u.anim_stacks.is_empty()).then_some(track);
            let anim = take.map_or(&u.anim, |j| &u.anim_stacks[j].anim);
            let (a, b) = (anim.time_begin, anim.time_end);
            let mut times = if b > a {
                vec![
                    a,
                    a + (b - a) * 0.125,
                    a + (b - a) * 0.325,
                    a + (b - a) * 0.5,
                    a + (b - a) * 0.75,
                    b,
                ]
            } else {
                vec![0., 0.25, 0.5, 1.]
            };
            times.dedup();
            for t in times {
                let pose = rust.evaluate(take, t)?;
                let truth = ufbx::evaluate_scene(
                    &u,
                    anim,
                    t,
                    ufbx::EvaluateOpts {
                        evaluate_skinning: true,
                        ..Default::default()
                    },
                )
                .map_err(|e| format!("Reference sampling failed for {name}: {e:?}"))?;
                let (mut count, mut skipped, mut bad, mut max) = (0, 0, 0, 0.0_f64);
                for (i, node) in rust.nodes().iter().enumerate() {
                    let Some(m) = node.mesh() else { continue };
                    let mesh = &rust.meshes()[m];
                    if mesh.skin_deformers().is_empty() && mesh.blend_deformers().is_empty() {
                        continue;
                    }
                    let candidates = truth
                        .nodes
                        .iter()
                        .filter(|o| {
                            o.element.name == node.name()
                                && o.mesh.as_ref().is_some_and(|mesh2| {
                                    mesh2.vertices.len() == mesh.num_vertices()
                                })
                        })
                        .collect::<Vec<_>>();
                    let other = if candidates.len() == 1 {
                        candidates[0]
                    } else if let Some(other) = candidates
                        .into_iter()
                        .find(|c| c.element.typed_id as usize == i)
                    {
                        other
                    } else {
                        println!("unmatched,{name},{i},{}", node.name());
                        skipped += 1;
                        continue;
                    };
                    let other_mesh = other.mesh.as_ref().ok_or("Missing reference geometry")?;
                    let xyz = match rust.deformed_positions(i, &pose) {
                        Ok(points) => points,
                        Err(e) => {
                            println!("skip,{name},{t},{i},{e}");
                            skipped += 1;
                            continue;
                        }
                    };
                    if xyz.len() != other_mesh.vertices.len()
                        || xyz.len() != other_mesh.vertex_first_index.len()
                    {
                        return Err(format!("Point count differs in {name}").into());
                    }
                    for (p, &index) in xyz.iter().zip(other_mesh.vertex_first_index.iter()) {
                        if index == u32::MAX {
                            continue;
                        }
                        let mut q =
                            ufbx::get_vertex_vec3(&other_mesh.skinned_position, index as usize);
                        if other_mesh.skinned_is_local {
                            q = ufbx::transform_position(&other.geometry_to_world, q);
                        }
                        let e =
                            ((p[0] - q.x).powi(2) + (p[1] - q.y).powi(2) + (p[2] - q.z).powi(2))
                                .sqrt();
                        if !e.is_finite() {
                            return Err(format!("Non-finite point distance in {name}").into());
                        }
                        count += 1;
                        bad += usize::from(e > 1e-6);
                        max = max.max(e);
                    }
                }
                failures += usize::from(skipped != 0 || bad != 0);
                visited += count;
                println!("evaluated,{name},{track},{t},{count},{skipped},{bad},{max:e}");
            }
        }
        total += visited;
        if visited == 0 {
            println!("empty,{name}");
            failures +=
                usize::from(!rust.skin_deformers().is_empty() || !rust.blend_channels().is_empty());
        }
    }
    if failures > 0 || total == 0 {
        return Err(format!("{failures} failed checks over {total} point samples").into());
    }
    Ok(())
}
