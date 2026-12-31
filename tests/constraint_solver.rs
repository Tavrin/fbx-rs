use fbx_rs::{
    constraints::{read, SolveError, Solver},
    load, syntax, Scene,
};

fn index(scene: &Scene, id: i64) -> usize {
    scene
        .nodes()
        .iter()
        .position(|n| n.source_id() == Some(id))
        .unwrap()
}

fn near(a: [f64; 3], b: [f64; 3]) {
    assert!(
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-10),
        "{a:?} vs {b:?}"
    );
}

#[test]
fn animation_feeds_constraint_chain_skin_and_bake_in_dependency_order() {
    // The first rule reads a child of the *second* driven node.
    let fbx = include_str!("fixtures/allocation-rich.fbx")
        .replace(
            "Objects: {",
            r#"Objects: {
 Model: 81, "Model::Last", "Null" {}
 Model: 90, "Model::Child", "Null" {
  Properties70: { P: "Lcl Translation", "Lcl Translation", "", "A",1,2,3 }
 }
 Constraint: 39, "Constraint::Second", "Position From Positions" {}
 Constraint: 30, "Constraint::Follow", "Position From Positions" {}
"#,
        )
        .replace(r#""OO",10,2"#, r#""OO",10,0"#)
        .replace(
            "Connections: {",
            r#"Connections: {
 C: "OO",81,0
 C: "OO",90,10
 C: "OP",81,39,"Constrained Object"
 C: "OP",90,39,"Source"
 C: "OP",10,30,"Constrained Object"
 C: "OP",2,30,"Source"
"#,
        );
    let doc = syntax::parse(fbx.as_bytes(), &Default::default()).unwrap();
    let scene = load(fbx.as_bytes(), &Default::default()).unwrap();
    let rules = read(&doc, &Default::default()).unwrap();
    let baseline = scene.evaluate(None, 0.5).unwrap();
    let solver = Solver::new(&scene, &rules).unwrap();
    let pose = solver.evaluate(None, 0.5).unwrap();
    let bone = index(&scene, 10);
    let last = index(&scene, 81);
    near(baseline.nodes[bone].node_to_world.column(3), [0.; 3]);
    near(pose.nodes[bone].local_transform.translation, [5., 0., 0.]);
    near(pose.nodes[last].geometry_to_world.column(3), [6., 2., 3.]);
    near(pose.skin_matrices[0].column(3), [5., 0., 0.]);
    assert_eq!(pose.blend_weights, baseline.blend_weights);
    let frames = solver.bake(Some(0), &[0., 0.5, 1.]).unwrap();
    assert_eq!(frames.len(), scene.nodes().len() * 3);
    for (frame, x) in frames.chunks_exact(scene.nodes().len()).zip([1., 6., 11.]) {
        near(frame[last].translation, [x, 2., 3.]);
    }
    assert_eq!(scene.evaluate(None, 0.5).unwrap(), baseline);
    assert!(matches!(
        solver.bake(None, &[0., 0.]),
        Err(SolveError::SampleTimes)
    ));
    assert!(matches!(
        solver.bake(None, &[f64::NAN]),
        Err(SolveError::SampleTimes)
    ));
    assert!(matches!(
        solver.bake(None, &vec![0.; 65_537]),
        Err(SolveError::SampleLimit)
    ));
    assert!(solver.bake(Some(2), &[]).is_err());
}

const RIG: &str = r#"; FBX 7.4.0 project file
Objects: {
 Model: 500, "Model::Follow", "Null" {
  Properties70: { P: "Lcl Translation", "Lcl Translation", "", "A",0,200,0 }
 }
 Model: 3, "Model::Base", "Null" {
  Properties70: { P: "Lcl Translation", "Lcl Translation", "", "A",100,0,0 }
 }
 Model: 200, "Model::A", "Null" {
  Properties70: {
   P: "Lcl Translation", "Lcl Translation", "", "A",200,100,0
   P: "Lcl Rotation", "Lcl Rotation", "", "A",0,0,90
   P: "Lcl Scaling", "Lcl Scaling", "", "A",2,3,4
  }
 }
 Model: 400, "Model::B", "Null" {}
 Constraint: 100, "Constraint::Test", "Position From Positions" {
  Properties70: {
   P: "A.Weight", "Number", "", "A",100
   P: "B.Weight", "Number", "", "A",200
   P: "Weight", "Weight", "", "A",50
   P: "Translation", "Vector", "", "A",100,0,0
   P: "AffectY", "bool", "", "",0
  }
 }
}
Connections: {
 C: "OO",500,3
 C: "OO",3,0
 C: "OO",200,0
 C: "OO",400,0
 C: "OP",500,100,"Constrained Object"
 C: "OP",200,100,"Source"
 C: "OP",400,100,"Source"
}
"#;

#[test]
fn units_masks_offsets_and_normalized_weights() {
    let doc = syntax::parse(RIG.as_bytes(), &Default::default()).unwrap();
    let scene = load(RIG.as_bytes(), &Default::default()).unwrap();
    let rules = read(&doc, &Default::default()).unwrap();
    let solver = Solver::new(&scene, &rules).unwrap();
    let pose = solver.evaluate(None, 0.).unwrap();
    let n = &pose.nodes[index(&scene, 500)];
    near(n.local_transform.translation, [1. / 3., 2., 0.]);
    near(n.node_to_world.column(3), [4. / 3., 2., 0.]);
}

fn single(kind: &str, offset: &str) -> String {
    RIG.replace("Position From Positions", kind)
        .replace(
            r#"   P: "Weight", "Weight", "", "A",50
   P: "Translation", "Vector", "", "A",100,0,0
   P: "AffectY", "bool", "", "",0"#,
            offset,
        )
        .replace(r#"C: "OP",400,100,"Source""#, "")
}

#[test]
fn orientation_scale_and_parent_target_offsets() {
    for (kind, offset, x, position) in [
        (
            "Rotation From Rotations",
            r#"P: "Rotation", "Vector", "", "A",0,0,90"#,
            [-1., 0., 0.],
            [1., 2., 0.],
        ),
        (
            "Scale From Scales",
            r#"P: "Scaling", "Vector", "", "A",3,1,1"#,
            [6., 0., 0.],
            [1., 2., 0.],
        ),
        (
            "Parent-Child",
            r#"P: "A.Offset T", "Translation", "", "A",100,0,0
        P: "A.Offset R", "Rotation", "", "A",0,0,-90"#,
            [1., 0., 0.],
            [2., 3., 0.],
        ),
    ] {
        let mut fbx = single(kind, offset);
        if kind == "Parent-Child" {
            fbx = fbx
                .replace("Constrained Object", "Constrained object (Child)")
                .replace("\"Source\"", "\"Source (Parent)\"");
        }
        let doc = syntax::parse(fbx.as_bytes(), &Default::default()).unwrap();
        let scene = load(fbx.as_bytes(), &Default::default()).unwrap();
        let rules = read(&doc, &Default::default()).unwrap();
        let pose = Solver::new(&scene, &rules)
            .unwrap()
            .evaluate(None, 0.)
            .unwrap();
        let world = pose.nodes[index(&scene, 500)].node_to_world;
        near(world.column(0), x);
        near(world.column(3), position);
    }
}

fn rejected(fbx: &str) -> SolveError {
    let doc = syntax::parse(fbx.as_bytes(), &Default::default()).unwrap();
    let scene = load(fbx.as_bytes(), &Default::default()).unwrap();
    let rules = read(&doc, &Default::default()).unwrap();
    Solver::new(&scene, &rules).err().unwrap()
}

#[test]
fn refuses_cycles_and_unsupported_channels_instead_of_skipping_them() {
    assert!(matches!(
        rejected(&RIG.replace("200,0\n", "200,500\n")),
        SolveError::Cycle
    ));
    let animated = RIG
        .replace(
            "Objects: {",
            "Objects: {\n AnimationCurveNode: 901, \"AnimCurveNode::W\", \"\" {}",
        )
        .replace(
            "Connections: {",
            "Connections: {\n C: \"OP\",901,100,\"Weight\"",
        );
    let axes = RIG.replace(
        "Objects: {",
        r#"GlobalSettings: {
 Properties70: {
  P: "UpAxis", "int", "Integer", "",2
  P: "CoordAxis", "int", "Integer", "",0
  P: "FrontAxis", "int", "Integer", "",1
 }
}
Objects: {"#,
    );
    for input in [
        animated,
        axes,
        RIG.replace("Position From Positions", "Single Chain IK"),
        RIG.replace("Position From Positions", "Aim"),
        RIG.replace("Lcl Rotation", "RotationPivot"),
        RIG.replace(
            "A.Weight\", \"Number\", \"\", \"A\",100",
            "A.Weight\", \"Number\", \"\", \"A\",-1",
        ),
        single(
            "Rotation From Rotations",
            r#"P: "AffectX", "bool", "", "",0"#,
        ),
    ] {
        assert!(matches!(
            rejected(&input),
            SolveError::Unsupported { id: 100, .. }
        ));
    }
}

#[test]
fn missing_ids_and_nonuniform_driven_parents() {
    let input = single("Rotation From Rotations", "").replace(
        "100,0,0 }",
        "100,0,0\n P: \"Lcl Scaling\", \"Lcl Scaling\", \"\", \"A\",2,1,1 }",
    );
    let doc = syntax::parse(input.as_bytes(), &Default::default()).unwrap();
    let scene = load(input.as_bytes(), &Default::default()).unwrap();
    let mut rules = read(&doc, &Default::default()).unwrap();
    assert!(matches!(
        Solver::new(&scene, &rules).unwrap().evaluate(None, 0.),
        Err(SolveError::Transform { .. })
    ));
    rules[0].targets[0].model.source_id = Some(999);
    assert!(matches!(
        Solver::new(&scene, &rules),
        Err(SolveError::MissingObject)
    ));
}

// Exercise the same static point constraint with arbitrary source IDs. With
// FBX_RS_MAYA_CONSTRAINT_MULTI set, also check the original exporter output
// (ufbx/data/maya_constraint_multi_7500_ascii.fbx) in the same test.
#[test]
fn maya_two_target_mean_matches_recorded_position() {
    fn check(bytes: &[u8]) {
        let doc = syntax::parse(bytes, &Default::default()).unwrap();
        let scene = load(bytes, &Default::default()).unwrap();
        let rules = read(&doc, &Default::default()).unwrap();
        assert_eq!(rules.len(), 1);
        let solver = Solver::new(&scene, &rules).unwrap();
        let node = index(&scene, rules[0].driven.unwrap().source_id.unwrap());
        let expected = [-0.02 / 3.0, 0., 0.];
        near(scene.nodes()[node].local_transform().translation, expected);
        near(
            solver.evaluate(None, 0.).unwrap().nodes[node]
                .node_to_world
                .column(3),
            expected,
        );
        near(
            solver.bake(None, &[0.]).unwrap()[node].translation,
            expected,
        );
    }
    check(
        br#"; FBX 7.5.0 project file
Objects: {
 Model: 125, "Model::Node", "Null" {
  Properties70: { P: "Lcl Translation", "Lcl Translation", "", "A",-0.666666666666667,0,0 }
 }
 Model: 205, "Model::Right", "Null" {
  Properties70: { P: "Lcl Translation", "Lcl Translation", "", "A",2,0,0 }
 }
 Model: 110, "Model::Left", "Null" {
  Properties70: { P: "Lcl Translation", "Lcl Translation", "", "A",-2,0,0 }
 }
 Constraint: 115, "Constraint::Balance", "Position From Positions" {
  Properties70: {
   P: "Right.Weight", "Number", "", "A",100
   P: "Left.Weight", "Number", "", "A",200
  }
 }
}
Connections: {
 C: "OO",125,0
 C: "OO",205,0
 C: "OO",110,0
 C: "OP",125,115,"Constrained Object"
 C: "OP",205,115,"Source"
 C: "OP",110,115,"Source"
}
"#,
    );
    if let Some(path) = std::env::var_os("FBX_RS_MAYA_CONSTRAINT_MULTI") {
        let bytes = std::fs::read(&path).unwrap();
        check(&bytes);
        eprintln!("Verified Maya point constraint against {path:?}");
    }
}

#[test]
fn rotated_parent_and_quaternion_continuity() {
    let fbx = single("Rotation From Rotations", "")
        .replace(
            "100,0,0 }",
            "100,0,0\n P: \"Lcl Rotation\", \"Lcl Rotation\", \"\", \"A\",0,0,45 }",
        )
        .replace(
            "Objects: {",
            r#"Objects: {
 AnimationStack: 17, "AnimStack::Take", "" {}
 AnimationLayer: 18, "AnimLayer::L", "" {}
 AnimationCurveNode: 19, "AnimCurveNode::R", "" {}
 AnimationCurve: 20, "AnimCurve::Z", "" {
  KeyTime: *2 { a: 0,46186158000 }
  KeyValueFloat: *2 { a: 110,250 }
  KeyAttrFlags: *1 { a: 4 }
  KeyAttrDataFloat: *4 { a: 0,0,0,0 }
  KeyAttrRefCount: *1 { a: 2 }
 }
"#,
        )
        .replace(
            "Connections: {",
            r#"Connections: {
 C: "OO",18,17
 C: "OO",19,18
 C: "OP",19,200,"Lcl Rotation"
 C: "OP",20,19,"d|Z"
"#,
        );
    let doc = syntax::parse(fbx.as_bytes(), &Default::default()).unwrap();
    let scene = load(fbx.as_bytes(), &Default::default()).unwrap();
    let rules = read(&doc, &Default::default()).unwrap();
    let solver = Solver::new(&scene, &rules).unwrap();
    let node = index(&scene, 500);
    let frames = solver.bake(None, &[0., 1.]).unwrap();
    let a = frames[node].rotation;
    let b = frames[node + scene.nodes().len()].rotation;
    let dot: f64 = a.iter().zip(b).map(|(a, b)| a * b).sum();
    assert!((dot - 70_f64.to_radians().cos()).abs() < 1e-10);
    near(
        solver.evaluate(None, 0.5).unwrap().nodes[node]
            .node_to_world
            .column(0),
        [-1., 0., 0.],
    );
}

#[test]
fn rejects_mismatched_target_bindings_including_mixed_roles() {
    for role in ["Aim At Object", "Pole Vector Object", "Source (Parent)"] {
        let single =
            single("Position From Positions", "").replace("\"Source\"", &format!("\"{role}\""));
        let mixed = RIG.replace(r#"400,100,"Source""#, &format!(r#"400,100,"{role}""#));
        for file in [single, mixed] {
            assert!(matches!(
                rejected(&file),
                SolveError::Unsupported {
                    id: 100,
                    reason: "model binding incompatible with constraint kind"
                }
            ));
        }
    }
    assert!(matches!(
        rejected(&single("Parent-Child", "")),
        SolveError::Unsupported { .. }
    ));
}

#[test]
fn opposing_targets_preserve_small_contributions_and_translation_offset() {
    let pair = RIG
        .replace("500,3\n", "500,0\n")
        .replace("200,100,0\n", "1e20,0,0\n")
        .replace(
            r#""Model::B", "Null" {}"#,
            r#""Model::B", "Null" {
            Properties70: { P: "Lcl Translation", "Lcl Translation", "", "A",-1e20,0,0 }
        }"#,
        )
        .replace(
            r#""B.Weight", "Number", "", "A",200"#,
            r#""B.Weight", "Number", "", "A",100"#,
        )
        .replace(
            r#""Weight", "Weight", "", "A",50"#,
            r#""Weight", "Weight", "", "A",100"#,
        );
    let trio = pair
        .replace(
            "Objects: {",
            r#"Objects: {
 Model: 700, "Model::C", "Null" {
  Properties70: { P: "Lcl Translation", "Lcl Translation", "", "A",300,0,0 }
 }"#,
        )
        .replace(
            r#" C: "OP",400"#,
            r#" C: "OO",700,0
 C: "OP",700,100,"Source"
 C: "OP",400"#,
        );
    for (input, x) in [(pair, 1.), (trio, 2.)] {
        let doc = syntax::parse(input.as_bytes(), &Default::default()).unwrap();
        let scene = load(input.as_bytes(), &Default::default()).unwrap();
        let rules = read(&doc, &Default::default()).unwrap();
        let solver = Solver::new(&scene, &rules).unwrap();
        let frame = solver.bake(None, &[0.]).unwrap();
        near(frame[index(&scene, 500)].translation, [x, 2., 0.]);
    }
}

#[test]
fn tiny_rotation_endpoint_and_partial_weight_retain_motion() {
    for weight in [50., 100.] {
        let fbx = single(
            "Rotation From Rotations",
            &format!(r#"P: "Weight", "Weight", "", "A",{weight}"#),
        )
        .replace("0,0,90", "0,0,0.000001");
        let doc = syntax::parse(fbx.as_bytes(), &Default::default()).unwrap();
        let scene = load(fbx.as_bytes(), &Default::default()).unwrap();
        let rules = read(&doc, &Default::default()).unwrap();
        let pose = Solver::new(&scene, &rules)
            .unwrap()
            .evaluate(None, 0.)
            .unwrap();
        let y = pose.nodes[index(&scene, 500)].node_to_world.column(0)[1];
        assert!((y - (1e-6f64 * weight / 100.).to_radians().sin()).abs() < 1e-20);
    }
}

#[test]
fn postmultiply_target_offset_then_remove_parent_orientation() {
    let fbx = single(
        "Rotation From Rotations",
        r#"P: "Rotation", "Vector", "", "A",0,0,90"#,
    )
    .replace(
        "100,0,0 }",
        "100,0,0\n P: \"Lcl Rotation\", \"Lcl Rotation\", \"\", \"A\",90,0,0 }",
    )
    .replace(
        r#""Lcl Rotation", "", "A",0,0,90"#,
        r#""Lcl Rotation", "", "A",0,90,0"#,
    );
    let doc = syntax::parse(fbx.as_bytes(), &Default::default()).unwrap();
    let scene = load(fbx.as_bytes(), &Default::default()).unwrap();
    let rules = read(&doc, &Default::default()).unwrap();
    let pose = Solver::new(&scene, &rules)
        .unwrap()
        .evaluate(None, 0.)
        .unwrap();
    let n = &pose.nodes[index(&scene, 500)];
    near(n.node_to_world.column(0), [0., 1., 0.]);
    near(n.node_to_world.column(1), [0., 0., 1.]);
    near(n.node_to_parent.column(0), [0., 0., -1.]);
}

#[test]
fn rejects_underflowed_scale_and_spherical_or_animated_ancestors() {
    let input = single(
        "Scale From Scales",
        r#"P: "Scaling", "Vector", "", "A",1e-250,1,1"#,
    )
    .replace("2,3,4\n", "1e-100,1,1\n");
    let doc = syntax::parse(input.as_bytes(), &Default::default()).unwrap();
    let scene = load(input.as_bytes(), &Default::default()).unwrap();
    let rules = read(&doc, &Default::default()).unwrap();
    assert!(matches!(
        Solver::new(&scene, &rules).unwrap().evaluate(None, 0.),
        Err(SolveError::Transform { .. })
    ));
    let spherical = RIG.replace(
        "100,0,0 }",
        "100,0,0\n P: \"RotationOrder\", \"enum\", \"\", \"\",6 }",
    );
    let animated = spherical.replace("\"\",6 }", "\"\",0 }")
        .replace("Objects: {", "Objects: {\n AnimationCurveNode: 901, \"AnimCurveNode::Order\", \"\" {}\n AnimationLayer: 902, \"AnimLayer::L\", \"\" {}\n AnimationStack: 903, \"AnimStack::S\", \"\" {}")
        .replace("Connections: {","Connections: {\n C: \"OO\",901,902\n C: \"OO\",902,903\n C: \"OP\",901,3,\"RotationOrder\"");
    for file in [spherical, animated] {
        assert!(matches!(
            rejected(&file),
            SolveError::Unsupported {
                id: 100,
                reason: "unsupported or animated rotation order in model chain"
            }
        ));
    }
}
