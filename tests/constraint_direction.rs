use fbx_rs::{
    constraints::{read, Kind, SolveError, Solver},
    load, syntax, EvaluatedScene, Scene,
};

fn index(scene: &Scene, name: &str) -> usize {
    scene.nodes().iter().position(|n| n.name() == name).unwrap()
}

fn pose(fbx: &str) -> Result<EvaluatedScene, SolveError> {
    let doc = syntax::parse(fbx.as_bytes(), &Default::default()).unwrap();
    let scene = load(fbx.as_bytes(), &Default::default()).unwrap();
    let constraints = read(&doc, &Default::default()).unwrap();
    Solver::new(&scene, &constraints)?.evaluate(None, 0.)
}

fn near(x: [f64; 3], y: [f64; 3]) {
    assert!(
        x.into_iter().zip(y).all(|(a, b)| (a - b).abs() < 1e-10),
        "{x:?} vs {y:?}"
    );
}

const AIM: &str = r#"; FBX 7.4.0 project file
Objects: {
 Model: 32, "Model::Owner", "Null" {
  Properties70: {
   P: "Lcl Translation", "Lcl Translation", "", "A",100,0,0
   P: "Lcl Rotation", "Lcl Rotation", "", "A",0,0,90
  }
 }
 Model: 20, "Model::Driven", "Null" {}
 Model: 50, "Model::Target", "Null" {
  Properties70: { P: "Lcl Translation", "Lcl Translation", "", "A",100,0,100 }
 }
 Model: 46, "Model::Up", "Null" {
  Properties70: {
   P: "Lcl Translation", "Lcl Translation", "", "A",100,100,0
   P: "Lcl Rotation", "Lcl Rotation", "", "A",0,0,90
  }
 }
 Constraint: 102, "Constraint::Look", "Aim" {
  Properties70: {
   P: "WorldUpType", "enum", "", "",1
   P: "WorldUpVector", "Vector", "", "A",0,1,0
   P: "RotationOffset", "Vector", "", "A",0,0,0
  }
 }
}
Connections: {
 C: "OO",20,32
 C: "OO",32,0
 C: "OO",50,0
 C: "OO",46,0
 C: "OP",20,102,"Constrained Object"
 C: "OP",50,102,"Aim At Object"
 C: "OP",46,102,"World Up Object"
}
"#;

fn aim_type(mode: i64) -> String {
    let mut file = AIM.replace(
        r#""WorldUpType", "enum", "", "",1"#,
        &format!(r#""WorldUpType", "enum", "", "",{mode}"#),
    );
    if mode != 1 && mode != 2 {
        file = file.replace(r#"C: "OP",46,102,"World Up Object""#, "");
    }
    file
}

#[test]
fn four_aim_up_references_and_rotated_parent() {
    for (mode, up) in [
        (0, [0., 1., 0.]),
        (1, [0., 1., 0.]),
        (2, [-1., 0., 0.]),
        (3, [1., 0., 0.]),
    ] {
        let mut file = aim_type(mode);
        if mode == 3 {
            file = file.replace("0,1,0\n", "1,0,0\n");
        }
        let scene = load(file.as_bytes(), &Default::default()).unwrap();
        let pose = pose(&file).unwrap();
        let node = &pose.nodes[index(&scene, "Driven")];
        near(node.node_to_world.column(0), [0., 0., 1.]);
        near(node.node_to_world.column(1), up);
        near(node.node_to_world.column(3), [1., 0., 0.]);
    }
}

#[test]
fn aim_uses_local_axes_weighted_centroid_and_post_offset() {
    let file = AIM
        .replace(
            "Objects: {",
            r#"Objects: {
 Model: 60, "Model::Other", "Null" {
  Properties70: { P: "Lcl Translation", "Lcl Translation", "", "A",200,0,0 }
 }"#,
        )
        .replace(
            r#"P: "RotationOffset""#,
            r#"P: "Other.Weight", "Number", "", "A",200
   P: "AimVector", "Vector", "", "A",0,0,1
   P: "RotationOffset""#,
        )
        .replace(
            "Connections: {",
            r#"Connections: {
 C: "OO",60,0
 C: "OP",60,102,"Aim At Object""#,
        );
    let scene = load(file.as_bytes(), &Default::default()).unwrap();
    let i = index(&scene, "Driven");
    let r = 1. / 5f64.sqrt();
    let aimed = pose(&file).unwrap().nodes[i].node_to_world;
    near(aimed.column(2), [2. * r, 0., r]);
    near(aimed.column(0), [r, 0., -2. * r]);
    let offset = file.replace(",0,0,0\n", ",0,90,0\n");
    near(
        pose(&offset).unwrap().nodes[i].node_to_world.column(2),
        aimed.column(0),
    );
}

#[test]
fn rejects_ambiguous_frames_missing_references_partial_axes_and_up_cycles() {
    for file in [
        aim_type(4),
        AIM.replace("Constrained Object", "First Joint"),
        AIM.replace(r#"C: "OP",46,102,"World Up Object""#, ""),
        AIM.replace(
            r#"P: "WorldUpVector""#,
            r#"P: "AffectY", "bool", "", "",0
   P: "WorldUpVector""#,
        ),
    ] {
        assert!(matches!(
            pose(&file),
            Err(SolveError::Unsupported { id: 102, .. })
        ));
    }
    for file in [
        AIM.replace("100,0,100 }", "100,0,0 }"),
        AIM.replace("100,100,0\n", "100,0,100\n"),
        AIM.replace(
            r#"P: "WorldUpVector""#,
            r#"P: "AimVector", "Vector", "", "A",0,1,0
   P: "WorldUpVector""#,
        ),
    ] {
        assert!(matches!(
            pose(&file),
            Err(SolveError::Degenerate { id: 102, .. })
        ));
    }
    assert!(matches!(
        pose(&AIM.replace("46,0\n", "46,20\n")),
        Err(SolveError::Cycle)
    ));
}

const ARM: &str = r#"; FBX 7.4.0 project file
Objects: {
 Model: 8, "Model::Follower", "Null" {}
 Model: 80, "Model::Parent", "Null" {
  Properties70: {
   P: "Lcl Translation", "Lcl Translation", "", "A",100,200,0
   P: "Lcl Rotation", "Lcl Rotation", "", "A",0,0,90
   P: "Lcl Scaling", "Lcl Scaling", "", "A",2,2,2
  }
 }
 Model: 11, "Model::Shoulder", "LimbNode" {}
 Model: 22, "Model::Hinge", "LimbNode" {
  Properties70: { P: "Lcl Translation", "Lcl Translation", "", "A",100,0,0 }
 }
 Model: 33, "Model::Tip", "LimbNode" {
  Properties70: { P: "Lcl Translation", "Lcl Translation", "", "A",100,0,0 }
 }
 Model: 77, "Model::Marker", "Null" {
  Properties70: { P: "Lcl Translation", "Lcl Translation", "", "A",100,0,0 }
 }
 Model: 66, "Model::Handle", "Null" {
  Properties70: { P: "Lcl Translation", "Lcl Translation", "", "A",300,400,0 }
 }
 Model: 55, "Model::Pole", "Null" {
  Properties70: { P: "Lcl Translation", "Lcl Translation", "", "A",100,500,0 }
 }
 Constraint: 100, "Constraint::Follow", "Position From Positions" {}
 Constraint: 101, "Constraint::Chain", "Single Chain IK" {
  Properties70: {
   P: "PoleVectorType", "enum", "", "",1
   P: "PoleVector", "Vector", "", "A",1,0,0
  }
 }
}
Connections: {
 C: "OO",8,0
 C: "OO",80,0
 C: "OO",11,80
 C: "OO",22,11
 C: "OO",33,22
 C: "OO",77,33
 C: "OO",55,0
 C: "OO",66,0
 C: "OP",8,100,"Constrained Object"
 C: "OP",77,100,"Source"
 C: "OP",11,101,"First Joint"
 C: "OP",33,101,"End Joint"
 C: "OP",66,101,"Effector"
 C: "OP",55,101,"Pole Vector Object"
}
"#;

fn vector_arm() -> String {
    ARM.replace(
        r#""PoleVectorType", "enum", "", "",1"#,
        r#""PoleVectorType", "enum", "", "",0"#,
    )
    .replace(r#"C: "OP",55,101,"Pole Vector Object""#, "")
}

fn long_arm() -> String {
    ARM.replace(
        "Objects: {",
        r#"Objects: {
 Model: 44, "Model::Distal", "LimbNode" {
  Properties70: {
   P: "Lcl Translation", "Lcl Translation", "", "A",100,0,0
   P: "Lcl Rotation", "Lcl Rotation", "", "A",0,0,90
  }
 }"#,
    )
    .replace(
        r#"C: "OO",33,22"#,
        r#"C: "OO",33,44
 C: "OO",44,22"#,
    )
}

#[test]
fn pole_selects_bend_plane_and_downstream_nodes_follow_solved_tip() {
    let scene = load(ARM.as_bytes(), &Default::default()).unwrap();
    let shoulder = index(&scene, "Shoulder");
    let hinge = index(&scene, "Hinge");
    let tip = index(&scene, "Tip");
    let follower = index(&scene, "Follower");
    let pose_a = pose(ARM).unwrap();
    near(pose_a.nodes[shoulder].node_to_world.column(3), [1., 2., 0.]);
    near(pose_a.nodes[hinge].node_to_world.column(3), [1., 4., 0.]);
    near(pose_a.nodes[tip].node_to_world.column(3), [3., 4., 0.]);
    near(pose_a.nodes[follower].node_to_world.column(3), [5., 4., 0.]);
    let pose_b = pose(&vector_arm()).unwrap();
    near(pose_b.nodes[hinge].node_to_world.column(3), [3., 2., 0.]);
    near(pose_b.nodes[tip].node_to_world.column(3), [3., 4., 0.]);
    near(pose_b.nodes[follower].node_to_world.column(3), [3., 6., 0.]);
}

#[test]
fn animated_effector_drives_sampled_local_rotations() {
    let input = include_str!("fixtures/constraint-arm.fbx");
    let scene = load(input.as_bytes(), &Default::default()).unwrap();
    let doc = syntax::parse(input.as_bytes(), &Default::default()).unwrap();
    let rules = read(&doc, &Default::default()).unwrap();
    let solver = Solver::new(&scene, &rules).unwrap();
    let times = [0., 0.5, 1.];
    let baked = solver.bake(Some(0), &times).unwrap();
    let width = scene.nodes().len();
    let tip = index(&scene, "Tip");
    let hinge = index(&scene, "Hinge");
    for (i, t) in times.into_iter().enumerate() {
        let eval = solver.evaluate(Some(0), t).unwrap();
        near(
            eval.nodes[tip].geometry_to_world.column(3),
            [1. + 2. * t, 4., 0.],
        );
        assert_eq!(baked[i * width + hinge], eval.nodes[hinge].local_transform);
        let x = 1. + 2. * t;
        let length = x.hypot(4.);
        near(
            eval.nodes[index(&scene, "Pointer")].node_to_world.column(0),
            [x / length, 4. / length, 0.],
        );
    }
    assert_ne!(baked[hinge].rotation, baked[2 * width + hinge].rotation);
    near(
        scene.evaluate(Some(0), 1.).unwrap().nodes[tip]
            .node_to_world
            .column(3),
        [1., 6., 0.],
    );
}

#[test]
fn three_segments_retain_the_sampled_last_bend() {
    let file = long_arm();
    let scene = load(file.as_bytes(), &Default::default()).unwrap();
    let i = index(&scene, "Distal");
    let solved = pose(&file).unwrap();
    let original = scene.evaluate(None, 0.).unwrap();
    assert_eq!(
        solved.nodes[i].local_transform,
        original.nodes[i].local_transform
    );
    near(
        solved.nodes[index(&scene, "Tip")].node_to_world.column(3),
        [3., 4., 0.],
    );
    for name in ["Hinge", "Distal", "Tip"] {
        let n = index(&scene, name);
        assert!(solved.nodes[n].node_to_world.column(3)[2].abs() < 1e-10);
        assert_eq!(
            solved.nodes[n].local_transform.translation,
            original.nodes[n].local_transform.translation
        );
    }
    check_maya_zoo();
}

// Optional exporter check against the two encodings in ufbx/data.
// The in-tree analytic expectations above also run in an offline package.
fn check_maya_zoo() {
    let Some(dir) = std::env::var_os("FBX_RS_MAYA_CONSTRAINT_ZOO_DIR") else {
        return;
    };
    for encoding in ["ascii", "binary"] {
        let path =
            std::path::Path::new(&dir).join(format!("maya_constraint_zoo_7500_{encoding}.fbx"));
        let bytes = std::fs::read(path).unwrap();
        let scene = load(&bytes, &Default::default()).unwrap();
        let doc = syntax::parse(&bytes, &Default::default()).unwrap();
        let rules = read(&doc, &Default::default()).unwrap();
        let ik = rules
            .iter()
            .find(|r| r.kind == Kind::SingleChainIk)
            .unwrap();
        let mut aims = rules.iter().filter(|r| r.kind == Kind::Aim);
        let full = aims.find(|a| a.rotation_axes == [true; 3]).unwrap();
        let partial = rules
            .iter()
            .find(|r| r.kind == Kind::Aim && !r.rotation_axes[1])
            .unwrap();
        assert!(matches!(
            Solver::new(&scene, std::slice::from_ref(partial)),
            Err(SolveError::Unsupported { .. })
        ));
        let rest = scene.evaluate(None, 0.).unwrap();
        let aim = Solver::new(&scene, std::slice::from_ref(full))
            .unwrap()
            .evaluate(None, 0.)
            .unwrap();
        let look = index(&scene, "joint2");
        let delta = |a: fbx_rs::Matrix, b: fbx_rs::Matrix| {
            a.0.iter()
                .zip(b.0)
                .map(|(x, y)| (x - y).abs())
                .fold(0., f64::max)
        };
        let aim_error = delta(
            rest.nodes[look].node_to_world,
            aim.nodes[look].node_to_world,
        );
        assert!(aim_error < 1e-10, "aim error {aim_error}");
        let solved = Solver::new(&scene, std::slice::from_ref(ik))
            .unwrap()
            .evaluate(None, 0.)
            .unwrap();
        let get =
            |pose: &EvaluatedScene, name| pose.nodes[index(&scene, name)].node_to_world.column(3);
        let target = get(&solved, "IKHandle");
        let dist = |a: [f64; 3], b: [f64; 3]| {
            a.iter()
                .zip(b)
                .map(|(x, y)| (x - y).powi(2))
                .sum::<f64>()
                .sqrt()
        };
        let residual = dist(get(&solved, "joint10"), target);
        let before = dist(get(&rest, "joint10"), target);
        assert!(before > 1e-8 && before < 1e-6);
        assert!(residual < 1e-10);
        let mut max_change = 0f64;
        for joint in ["joint7", "joint8", "joint9", "joint10"] {
            let i = index(&scene, joint);
            max_change = max_change.max(dist(get(&rest, joint), get(&solved, joint)));
            assert_eq!(
                rest.nodes[i].local_transform.translation,
                solved.nodes[i].local_transform.translation
            );
            if matches!(joint, "joint9" | "joint10") {
                assert_eq!(
                    rest.nodes[i].local_transform.rotation,
                    solved.nodes[i].local_transform.rotation
                );
            }
        }
        assert!(
            max_change < 1e-6,
            "unexpected chain displacement {max_change}"
        );
        eprintln!("Maya {encoding} aim matrix error {aim_error:e}, initial tip error {before:e} m, solved tip error {residual:e} m, maximum joint displacement {max_change:e} m");
    }
}

#[test]
fn refuses_invalid_ik_links_cycles_and_competing_drivers() {
    for input in [
        ARM.replace("First Joint", "Constrained Object"),
        ARM.replace(r#"C: "OP",55,101,"Pole Vector Object""#, ""),
        ARM.replace("33,101,\"End Joint\"", "22,101,\"End Joint\""),
        ARM.replace("33,101,\"End Joint\"", "55,101,\"End Joint\""),
        ARM.replace(
            "8,100,\"Constrained Object\"",
            "22,100,\"Constrained Object\"",
        ),
        ARM.replace("55,101,\"Pole Vector Object\"", "55,101,\"Source\""),
    ] {
        assert!(matches!(pose(&input), Err(SolveError::Unsupported { .. })));
    }
    for input in [
        ARM.replace("66,0\n", "66,33\n"),
        ARM.replace("55,0\n", "55,22\n"),
    ] {
        assert!(matches!(pose(&input), Err(SolveError::Cycle)));
    }
}

#[test]
fn impossible_targets_and_undefined_bend_planes_return_errors() {
    for file in [
        ARM.replace("300,400,0 }", "100,200,0 }"),
        ARM.replace("100,500,0 }", "200,300,0 }"),
        ARM.replace("100,0,0 }", "0,0,0 }"),
        vector_arm().replace("1,0,0\n", "0,0,0\n"),
        long_arm()
            .replace("0,0,90\n  }", "0,90,0\n  }")
            .replace("100,0,0 }", "100,50,0 }"),
    ] {
        assert!(matches!(pose(&file), Err(SolveError::Degenerate { .. })));
    }
    assert!(matches!(
        pose(&ARM.replace("300,400,0 }", "1000,400,0 }")),
        Err(SolveError::Unreachable { id: 101 })
    ));
    assert!(matches!(
        pose(&ARM.replace("2,2,2\n", "2,3,2\n")),
        Err(SolveError::Transform { .. })
    ));
}

#[test]
fn object_up_uses_solved_reference_pose() {
    // The reference is driven by the *later* position rule.
    let input = AIM
        .replace(
            "Objects: {",
            r#"Objects: {
 Model: 58, "Model::Reference", "Null" {}
 Constraint: 103, "Constraint::MoveUp", "Position From Positions" {}"#,
        )
        .replace(
            "Connections: {",
            r#"Connections: {
 C: "OO",58,0
 C: "OP",58,103,"Source"
 C: "OP",46,103,"Constrained Object""#,
        );
    let scene = load(input.as_bytes(), &Default::default()).unwrap();
    let result = pose(&input).unwrap();
    let driven = result.nodes[index(&scene, "Driven")].node_to_world;
    near(driven.column(0), [0., 0., 1.]);
    near(driven.column(1), [-1., 0., 0.]);
}

#[test]
fn partial_weight_blends_rotations_and_full_extension_keeps_lengths() {
    let half = ARM.replace(
        r#"P: "PoleVectorType""#,
        r#"P: "Weight", "Weight", "", "A",50
   P: "PoleVectorType""#,
    );
    let scene = load(ARM.as_bytes(), &Default::default()).unwrap();
    let hinge = index(&scene, "Hinge");
    let tip = index(&scene, "Tip");
    let result = pose(&half).unwrap();
    let d = 2_f64.sqrt();
    near(
        result.nodes[tip].node_to_world.column(3),
        [1. + d, 4. + d, 0.],
    );
    let extended = pose(&ARM.replace("300,400,0 }", "500,200,0 }")).unwrap();
    near(extended.nodes[hinge].node_to_world.column(3), [3., 2., 0.]);
    near(extended.nodes[tip].node_to_world.column(3), [5., 2., 0.]);
    let masked = ARM.replace(
        r#"P: "PoleVectorType""#,
        r#"P: "AffectY", "bool", "", "",0
   P: "PoleVectorType""#,
    );
    assert!(matches!(
        pose(&masked),
        Err(SolveError::Unsupported { id: 101, .. })
    ));
}
