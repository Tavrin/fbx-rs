//! Synthetic pre-6 exports with no Objects or Connections tables.
use fbx_rs::{load_detailed, load_with_limits, Error, Limit, Limits, LoadOptions};

fn model(name: &str, labels: &[&str], mapping: &str, slots: &str) -> String {
    use std::fmt::Write;
    let mut text = format!("Model: \"Model::{name}\" {{\n");
    for (i, label) in labels.iter().enumerate() {
        writeln!(
            text,
            r#" Material: "Material::{label}" {{
  Version: 100
  ShadingModel: "phong"
  Ambient: 0.125,0.25,0.5
  Diffuse: 0.25,0.5,0.75
  Specular: 0.125,0,0
  Emissive: 0,0.5,0
  Shininess: {}
  Alpha: 0.75
  Reflectivity: 0.625
 }}"#,
            i + 1
        )
        .unwrap();
    }
    writeln!(
        text,
        r#" Vertices: 0,0,0,1,0,0,0,1,0,0,0,1
 PolygonVertexIndex: 0,1,-3,0,2,-4,0,3,-2,1,3,-3
 MaterialAssignation: "{mapping}"
 Materials: {slots}
}}"#
    )
    .unwrap();
    text
}

const HEADER: &str = "; FBX 5.8.0 project file\n";

fn read(input: &str) -> fbx_rs::Scene {
    let options = LoadOptions::default();
    let limits = Limits::default();
    let scene = load_detailed(input.as_bytes(), &options, &limits).unwrap();
    assert_eq!(
        load_with_limits(input.as_bytes(), &options, &limits).unwrap(),
        scene
    );
    assert!(scene.warnings().is_empty(), "{:?}", scene.warnings());
    scene
}

#[test]
fn seven_slots_keep_face_assignments_source_properties_and_maps() {
    // Includes an unused slot and names out of alphabetical order.
    let names = ["Zinc", "Clay", "Bronze", "Sand", "Rubber", "Wax", "Ink"];
    let input = format!(
        "{HEADER}{}",
        model("Sample", &names, "ByPolygon", "6,0\n ,2,6")
    );
    let scene = read(&input);
    assert_eq!(scene.materials().len(), names.len());
    for (i, (name, m)) in names.into_iter().zip(scene.materials()).enumerate() {
        assert_eq!(m.name(), name);
        assert_eq!(m.source_id(), None);
        assert_eq!(m.shading_model(), "phong");
        assert_eq!(
            m.source_property(b"ShadingModel").unwrap().value_str,
            b"phong"
        );
        for (field, map, color) in [
            ("AmbientColor", "ambient_color", [0.125, 0.25, 0.5]),
            ("DiffuseColor", "diffuse_color", [0.25, 0.5, 0.75]),
            ("SpecularColor", "specular_color", [0.125, 0., 0.]),
            ("EmissiveColor", "emission_color", [0., 0.5, 0.]),
        ] {
            assert_eq!(
                m.source_property(field.as_bytes()).unwrap().value_real[..3],
                color
            );
            let fbx = m.fbx_map(map).unwrap();
            assert!(fbx.has_value);
            assert_eq!(fbx.value[..3], color);
            assert_eq!(fbx.value_components, 3);
        }
        assert_eq!(
            m.pbr_map("base_color").unwrap().value,
            [0.25, 0.5, 0.75, 1.]
        );
        assert_eq!(
            m.fbx_map("specular_exponent").unwrap().value[0],
            (i + 1) as f64
        );
        assert_eq!(m.source_property(b"Alpha").unwrap().value_real[0], 0.75);
        assert_eq!(
            m.source_property(b"Reflectivity").unwrap().value_real[0],
            0.625
        );
    }
    let node = &scene.nodes()[1];
    let mesh = &scene.meshes()[node.mesh().unwrap()];
    assert_eq!(node.materials(), [0, 1, 2, 3, 4, 5, 6]);
    assert_eq!(mesh.materials(), node.materials());
    assert_eq!(mesh.face_material(), [6, 0, 2, 6]);
    assert_eq!(mesh.parts().len(), 7);
    assert_eq!(mesh.parts()[6].face_indices(), [0, 3]);
    assert_eq!(mesh.parts()[0].face_indices(), [1]);
    assert_eq!(mesh.parts()[2].face_indices(), [2]);
    assert!(mesh.parts()[1].face_indices().is_empty());
}

#[test]
fn repeated_names_do_not_merge_slots_or_cross_owners() {
    let first = model("First", &["Ink", "Ink"], "AllSame", "1");
    let second = model("Second", &["Ink", "Gold"], "ByPolygon", "1,0,1,0");
    let scene = read(&format!("{HEADER}{first}{second}"));
    assert_eq!(scene.materials().len(), 4);
    assert_eq!(scene.nodes()[1].materials(), [0, 1]);
    assert_eq!(scene.nodes()[2].materials(), [2, 3]);
    assert_eq!(scene.meshes()[0].face_material(), [1; 4]);
    assert_eq!(scene.meshes()[1].face_material(), [1, 0, 1, 0]);
    assert_eq!(scene.meshes()[1].materials(), [2, 3]);
    assert_eq!(scene.materials()[3].name(), "Gold");
}

#[test]
fn polygon_slots_align_with_faces_even_for_incomplete_or_padded_lists() {
    for (slots, expected) in [
        ("1,1", [1, 1, 0, 0]),
        ("0,1,0,1,1", [0, 1, 0, 1]),
        ("1,-1,2,1", [1, 0, 0, 1]),
    ] {
        let input = model("Sample", &["Ink", "Chalk"], "ByPolygon", slots);
        let scene = read(&format!("{HEADER}{input}"));
        let mesh = &scene.meshes()[0];
        assert_eq!(mesh.face_material(), expected);
        for (face, slot) in expected.iter().enumerate() {
            assert!(mesh.parts()[*slot as usize]
                .face_indices()
                .contains(&(face as u32)));
        }
    }
}

#[test]
fn inline_materials_obey_object_and_connection_limits() {
    let input = model("Sample", &["Ink", "Chalk", "Paper"], "AllSame", "2");
    let bytes = format!("{HEADER}{input}");
    for (limit, limits) in [
        (
            Limit::Objects,
            Limits {
                max_objects: 3,
                ..Limits::default()
            },
        ),
        (
            Limit::Connections,
            Limits {
                max_connections: 2,
                ..Limits::default()
            },
        ),
    ] {
        for load in [load_detailed, load_with_limits] {
            assert_eq!(
                load(bytes.as_bytes(), &LoadOptions::default(), &limits),
                Err(Error::LimitExceeded(limit))
            );
        }
    }
}

#[test]
fn inline_slots_survive_a_sidecar_reload() {
    use fbx_rs::cache::{self, CacheKey};
    let model = model("Sample", &["Ink", "Chalk", "Ink"], "ByPolygon", "2,0,0,2");
    let scene = read(&format!("{HEADER}{model}"));
    let limits = Limits::default();
    let key = CacheKey::new(b"slot-test", &LoadOptions::default(), &limits).unwrap();
    let mut bytes = Vec::new();
    scene.write_cache(&key, &mut bytes).unwrap();
    let restored = cache::read(&bytes, &key, &limits).unwrap();
    assert_eq!(scene, restored);
    assert_eq!(restored.meshes()[0].face_material(), [2, 0, 0, 2]);
    assert_eq!(
        restored.materials()[2]
            .source_property(b"Alpha")
            .unwrap()
            .value_real[0],
        0.75
    );

    #[cfg(feature = "meshoptimizer")]
    {
        let mesh = restored.meshes()[0]
            .to_meshopt(&fbx_rs::MeshoptOptions::default())
            .unwrap();
        let groups = mesh
            .parts()
            .iter()
            .map(|p| (p.material_slot, p.material, p.index_count))
            .collect::<Vec<_>>();
        assert_eq!(groups, [(0, Some(0), 6), (2, Some(2), 6)]);
    }
}
