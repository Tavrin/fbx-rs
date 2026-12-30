//! Legacy exporters can leave a bare Normals: record on edge-only meshes.
use fbx_rs::{load, load_detailed, Error, Limit, Limits, LoadOptions, Scene};

fn model(indices: &str, data: Option<&str>) -> String {
    let layer = data.map_or_else(String::new, |data| {
        format!(
            r#"  LayerElementNormal: 0 {{
   MappingInformationType: "ByPolygonVertex"
   ReferenceInformationType: "Direct"
   Normals: {data}
  }}"#
        )
    });
    format!(
        r#"; FBX 6.1.0 project file
FBXHeaderExtension: {{ FBXVersion: 6100 }}
Objects: {{
 Model: "Model::Sample", "Mesh" {{
  Vertices: 0,0,0,1,0,0,0,1,0
  PolygonVertexIndex: {indices}
{layer}
 }}
}}
Connections: {{
 Connect: "OO", "Model::Sample", "Model::Scene"
}}
"#
    )
}

fn read(text: &str) -> Scene {
    let options = LoadOptions::default();
    let scene = load(text.as_bytes(), &options).unwrap();
    for ending in ["\n", "\r", "\r\n"] {
        let input = text.replace('\n', ending);
        let detailed = load_detailed(input.as_bytes(), &options, &Limits::default()).unwrap();
        assert_eq!(detailed, scene);
    }
    scene
}

#[test]
fn empty_normals_preserve_line_faces_and_generated_normals() {
    let lines = "1,-1,2,-2,0,-3";
    let text = model(lines, Some(""));
    let scene = read(&text);
    assert!(scene.warnings().is_empty());
    let mesh = &scene.meshes()[0];
    assert_eq!(mesh.num_vertices(), 3);
    assert_eq!(mesh.positions().indices(), [1, 0, 2, 1, 0, 2]);
    assert_eq!(mesh.faces().len(), 3);
    assert!(mesh.faces().iter().all(|face| face.count == 2));
    assert!(mesh.triangles().is_empty());
    assert!(mesh.generated_normals());
    assert_eq!(mesh, &read(&model(lines, None)).meshes()[0]);

    let limits = Limits {
        max_layers: 0,
        ..Limits::default()
    };
    assert_eq!(
        load_detailed(text.as_bytes(), &LoadOptions::default(), &limits),
        Err(Error::LimitExceeded(Limit::Layers))
    );
}

#[test]
fn authored_triangle_normals_are_preserved() {
    let scene = read(&model("0,1,-3", Some("1,0,0,0,1,0,0,0,1")));
    assert!(scene.warnings().is_empty());
    let mesh = &scene.meshes()[0];
    assert_eq!(mesh.triangles(), [0, 1, 2]);
    assert!(!mesh.generated_normals());
    let normals = mesh.normals().unwrap();
    assert_eq!(normals.indices(), [0, 1, 2]);
    assert_eq!(normals.values(), [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]);
}

#[test]
fn incomplete_nonempty_normals_keep_the_conversion_warning() {
    let scene = read(&model("0,1,-3", Some("0,1")));
    assert!(scene
        .warnings()
        .iter()
        .any(|w| w.contains("vertex element size")));
    assert_eq!(scene.meshes()[0].num_vertices(), 0);
    assert!(!scene.meshes()[0].generated_normals());
}

#[test]
fn empty_indices_and_nested_nonarrays_are_still_invalid() {
    for text in [model("", Some("")), model("0,1,-3", Some("{ Bogus: 1 }"))] {
        assert!(matches!(
            load(text.as_bytes(), &LoadOptions::default()),
            Err(Error::Convert(msg)) if msg.contains("InvalidMesh")
        ));
    }
}

#[test]
fn modern_normals_still_need_an_array() {
    let source = br#"; FBX 7.4.0 project file
FBXHeaderExtension: { FBXVersion: 7400 }
Objects: {
 Geometry: 1, "Geometry::Sample", "Mesh" {
  Vertices: *9 { a: 0,0,0,1,0,0,0,1,0 }
  PolygonVertexIndex: *3 { a: 0,1,-3 }
  LayerElementNormal: 0 {
   MappingInformationType: "ByPolygonVertex"
   ReferenceInformationType: "Direct"
   Normals:
  }
 }
}
"#;
    assert!(matches!(
        load(source, &LoadOptions::default()),
        Err(Error::Convert(msg)) if msg.contains("InvalidMesh")
    ));
}
