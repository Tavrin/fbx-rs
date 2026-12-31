//! Shared geometry must keep a distinct attachment transform on each instance.
use fbx_rs::{load, LoadOptions, Scene};

fn pair(shared: bool) -> Scene {
    let second = if shared { 1 } else { 2 };
    let geometry = |id| {
        format!(
            r#"
    Geometry: {id}, "Geometry::Tri", "Mesh" {{
        Vertices: *9 {{ a: 0,0,0,100,0,0,0,100,0 }}
        PolygonVertexIndex: *3 {{ a: 0,1,-3 }}
    }}"#
        )
    };
    let extra = if shared { String::new() } else { geometry(2) };
    let data = format!(
        r#"; FBX 7.4.0 project file
FBXHeaderExtension: {{ FBXVersion: 7400 }}
Objects: {{
    {}
    {extra}
    Model: 10, "Model::Parent", "Mesh" {{
        Properties70: {{
            P: "Lcl Translation", "Lcl Translation", "", "A",100,0,0
            P: "GeometricTranslation", "Vector3D", "Vector", "",50,0,0
            P: "GeometricRotation", "Vector3D", "Vector", "",0,0,90
            P: "GeometricScaling", "Vector3D", "Vector", "",2,3,1
        }}
    }}
    Model: 11, "Model::Child", "Mesh" {{
        Properties70: {{
            P: "Lcl Translation", "Lcl Translation", "", "A",0,200,0
            P: "GeometricTranslation", "Vector3D", "Vector", "",0,0,25
        }}
    }}
}}
Connections: {{
    C: "OO",10,0
    C: "OO",11,10
    C: "OO",1,10
    C: "OO",{second},11
}}
"#,
        geometry(1)
    );
    load(data.as_bytes(), &LoadOptions::default()).unwrap()
}

#[test]
fn shared_mesh_matches_baked_copies_in_bind_and_sampled_world_space() {
    let shared = pair(true);
    let copies = pair(false);
    assert_eq!(shared.meshes().len(), 1);
    assert_eq!(copies.meshes().len(), 2);
    assert_eq!(shared.nodes().len(), 3);
    let evaluated = shared.evaluate(None, 0.).unwrap();
    let mut compared = 0;
    for (i, node) in shared.nodes().iter().enumerate() {
        let Some(m) = node.mesh() else { continue };
        let single = &copies.nodes()[i];
        assert_eq!(node.name(), single.name());
        assert_eq!(node.node_to_world(), single.node_to_world());
        assert_eq!(
            *node.geometry_to_world(),
            evaluated.nodes[i].geometry_to_world
        );
        assert_ne!(node.node_to_world(), node.geometry_to_world());
        let positions = shared.meshes()[m].positions().values();
        let baked = copies.meshes()[single.mesh().unwrap()].positions().values();
        assert_eq!((positions.len(), baked.len()), (3, 3));
        for (&p, &q) in positions.iter().zip(baked) {
            let a = node.geometry_to_world().transform_point(p);
            let b = single.geometry_to_world().transform_point(q);
            for (x, y) in a.into_iter().zip(b) {
                assert!((x - y).abs() < 1e-10, "{a:?} != {b:?}");
            }
            compared += 1;
        }
    }
    assert_eq!(compared, 6);
}
