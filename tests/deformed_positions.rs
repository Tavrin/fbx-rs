use fbx_rs::{load, DeformError, Matrix, Scene};

const SAMPLE: &str = include_str!("fixtures/allocation-rich.fbx");

fn read(text: &str) -> (Scene, usize) {
    let scene = load(text.as_bytes(), &Default::default()).unwrap();
    let node = scene
        .nodes()
        .iter()
        .position(|n| n.mesh() == Some(0))
        .unwrap();
    (scene, node)
}

#[test]
fn skin_uses_shape_offsets_before_normalized_influences_and_unweighted_points_follow_node() {
    let (scene, node) = read(&SAMPLE.replace("Weights: *1 { a: 1 }", "Weights: *1 { a: 0.25 }"));
    let mut pose = scene.evaluate(None, 0.5).unwrap();
    let mut bone = Matrix::IDENTITY;
    bone.0[0] = 4.;
    bone.0[9] = 7.;
    pose.skin_matrices[0] = bone;
    pose.blend_weights[0] = 0.5;
    let got = scene.deformed_positions(node, &pose).unwrap();
    assert_eq!(got[0], [9., 0., 0.]);
    assert_eq!(
        got[1],
        pose.nodes[node]
            .geometry_to_world
            .transform_point([1., 0., 0.])
    );
    assert_eq!(scene.meshes()[0].positions().values()[0], [0.; 3]);
    pose.blend_weights[0] = 0.;
    assert_eq!(
        scene.deformed_positions(node, &pose).unwrap()[0],
        [7., 0., 0.]
    );
}

fn two_shapes(base: &str, targets: &str) -> String {
    base.replace(
        "FullWeights: *1 { a: 100 }",
        &format!("FullWeights: *2 {{ a: {targets} }}"),
    )
    .replace(
        "Objects: {",
        r#"Objects: {
 Geometry: 80, "Geometry::Full", "Shape" {
  Indexes: *1 { a: 0 }
  Vertices: *3 { a: 0,2,0 }
 }
"#,
    )
    .replace(" C: \"OO\",16,15", " C: \"OO\",16,15\n C: \"OO\",80,15")
}

#[test]
fn shape_interpolation_uses_animated_weights_and_supports_in_between_keys() {
    let without_skin = SAMPLE.replace(
        &SAMPLE[SAMPLE.find(" Deformer: 12,").unwrap()..SAMPLE.find(" Deformer: 14,").unwrap()],
        "",
    );
    let text = without_skin
        .replace(" C: \"OO\",12,1", "")
        .replace(" C: \"OO\",13,12", "")
        .replace(" C: \"OO\",10,13", "");
    let (scene, node) = read(&two_shapes(&text, "50,100"));
    let mut pose = scene.evaluate(None, 0.).unwrap();
    pose.nodes[node].geometry_to_world = Matrix::IDENTITY;
    for (weight, want) in [
        (-1., [-2., 0., 0.]),
        (0., [0.; 3]),
        (0.25, [0.5, 0., 0.]),
        (0.5, [1., 0., 0.]),
        (0.75, [0.5, 1., 0.]),
        (1., [0., 2., 0.]),
        (1.25, [-0.5, 3., 0.]),
    ] {
        pose.blend_weights[0] = weight;
        assert_eq!(scene.deformed_positions(node, &pose).unwrap()[0], want);
    }
}

#[test]
fn signed_shape_targets_choose_the_nearest_segment_on_each_side_of_zero() {
    let base = SAMPLE.replace("DeformPercent: 50", "DeformPercent: 25");
    // The first target moves X, the second moves Y.
    for (targets, factor, y) in [("-100,-50", -0.5, -1.), ("-100,50", 0.5, 1.)] {
        let (scene, node) = read(&two_shapes(&base, targets));
        let keys = &scene.blend_channels()[0].keyframes;
        assert_eq!(keys[0].effective_weight, 0.);
        assert_eq!(keys[1].effective_weight, factor);
        let mut pose = scene.evaluate(None, 0.).unwrap();
        pose.skin_matrices[0] = Matrix::IDENTITY;
        assert_eq!(
            scene.deformed_positions(node, &pose).unwrap()[0],
            [0., y, 0.]
        );
    }
}

#[test]
fn animated_negative_shape_weight_survives_linear_skinning() {
    let text = SAMPLE
        .replace("DeformPercent: 50", "DeformPercent: -25")
        .replace(
            "KeyValueFloat: *2 { a: 0,10 }",
            "KeyValueFloat: *2 { a: -100,100 }",
        )
        .replace("d|X", "d|DeformPercent")
        .replace("20,2,\"Lcl Translation\"", "20,15,\"DeformPercent\"");
    let (scene, node) = read(&text);
    assert_eq!(
        scene.blend_channels()[0].keyframes[0].effective_weight,
        -0.25
    );
    for (time, weight) in [(0.25, -0.5), (0.5, 0.), (0.75, 0.5)] {
        let mut pose = scene.evaluate(Some(0), time).unwrap();
        assert_eq!(pose.blend_weights[0], weight);
        pose.skin_matrices[0] = Matrix::IDENTITY;
        pose.skin_matrices[0].0[9] = 2.;
        assert_eq!(
            scene.deformed_positions(node, &pose).unwrap()[0],
            [2. + weight, 0., 0.]
        );
    }
}

#[test]
fn combines_two_bones_and_never_applies_the_instance_transform_twice() {
    let text = SAMPLE
        .replace(
            "Objects: {",
            r#"Objects: {
 Model: 81, "Model::Bone2", "LimbNode" {}
 Deformer: 80, "SubDeformer::Extra", "Cluster" {
  Indexes: *1 { a: 0 }
  Weights: *1 { a: 3 }
  Transform: *16 { a: 1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1 }
  TransformLink: *16 { a: 1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1 }
 }
"#,
        )
        .replace(
            "Connections: {",
            r#"Connections: {
 C: "OO",81,0
 C: "OO",80,12
 C: "OO",81,80
"#,
        );
    let (scene, node) = read(&text);
    let mut pose = scene.evaluate(None, 1.).unwrap();
    pose.blend_weights[0] = 0.;
    for (cluster, matrix) in scene.skin_clusters().iter().zip(&mut pose.skin_matrices) {
        *matrix = Matrix::IDENTITY;
        matrix.0[9] = if cluster.source_id == Some(80) {
            8.
        } else {
            4.
        };
    }
    assert_eq!(
        scene.deformed_positions(node, &pose).unwrap()[0],
        [7., 0., 0.]
    );
}

#[test]
fn incompatible_pose_and_singular_dual_quaternion_transform_are_explicit() {
    let (scene, node) = read(SAMPLE);
    let mut pose = scene.evaluate(None, 0.).unwrap();
    assert!(matches!(
        scene.deformed_positions(usize::MAX, &pose),
        Err(DeformError::MissingMesh)
    ));
    pose.blend_weights[0] = f64::NAN;
    assert!(matches!(
        scene.deformed_positions(node, &pose),
        Err(DeformError::NonFinite)
    ));
    pose.skin_matrices.clear();
    assert!(matches!(
        scene.deformed_positions(node, &pose),
        Err(DeformError::InvalidPose)
    ));
    let (dq, node) = read(&SAMPLE.replace("\"Linear\"", "\"DualQuaternion\""));
    let mut pose = dq.evaluate(None, 0.).unwrap();
    pose.skin_matrices[0] = Matrix::IDENTITY;
    pose.skin_matrices[0].0[0] = 0.;
    assert!(matches!(
        dq.deformed_positions(node, &pose),
        Err(DeformError::Unsupported(_))
    ));
}

#[test]
fn missing_influences_and_ambiguous_instances_never_claim_a_live_skin() {
    let pose_only = SAMPLE
        .lines()
        .filter(|l| !l.trim_start().starts_with("Transform"))
        .collect::<Vec<_>>()
        .join("\n");
    let (scene, node) = read(&pose_only);
    assert!(scene
        .deformed_positions(node, &scene.evaluate(None, 0.).unwrap())
        .is_ok());
    let missing = pose_only.replace(
        &pose_only[pose_only.find(" Pose: 17,").unwrap()..pose_only.find(" Video: 18,").unwrap()],
        "",
    );
    let shared = SAMPLE
        .replace(
            "Objects: {",
            "Objects: {\n Model: 81, \"Model::Other\", \"Mesh\" {}",
        )
        .replace(
            "Connections: {",
            "Connections: {\n C: \"OO\",1,81\n C: \"OO\",81,0",
        );
    for text in [
        SAMPLE.replace(" C: \"OO\",10,13", ""),
        missing,
        shared.replace(" C: \"OO\",12,1", " C: \"OO\",12,81"),
        shared.replace(" C: \"OO\",12,1", " C: \"OO\",12,2"),
        shared,
    ] {
        let (scene, node) = read(&text);
        let pose = scene.evaluate(None, 0.).unwrap();
        assert!(matches!(
            scene.deformed_positions(node, &pose),
            Err(DeformError::Unsupported(_))
        ));
    }
}

#[test]
fn absent_shape_weight_defaults_to_the_stored_value() {
    let (scene, _) = read(&SAMPLE.replace("DeformPercent: 50", ""));
    let pose = scene.evaluate(None, 0.).unwrap();
    assert_eq!(pose.blend_weights[0], scene.blend_channels()[0].weight);
    assert_eq!(pose.blend_weights[0], 0.);
}

#[test]
fn rotated_shape_vector_survives_sidecar_roundtrip() {
    use fbx_rs::{cache, Limits};
    let text = SAMPLE.replace(
        "  P: \"Lcl Scaling\"",
        r#"  P: "GeometricRotation", "Vector3D", "Vector", "",0,0,90
  P: "GeometricTranslation", "Vector3D", "Vector", "",50,0,0
  P: "GeometricScaling", "Vector3D", "Vector", "",2,3,1
  P: "Lcl Scaling""#,
    );
    let (scene, node) = read(&text);
    let limits = Limits::default();
    let key = cache::CacheKey::new(b"rotated", &Default::default(), &limits).unwrap();
    let mut bytes = Vec::new();
    scene.write_cache(&key, &mut bytes).unwrap();
    let restored = cache::read(&bytes, &key, &limits).unwrap();
    for scene in [&scene, &restored] {
        let mut pose = scene.evaluate(None, 0.).unwrap();
        pose.skin_matrices[0] = Matrix::IDENTITY;
        pose.blend_weights[0] = 0.;
        let start = scene.deformed_positions(node, &pose).unwrap()[0];
        pose.blend_weights[0] = 1.;
        let end = scene.deformed_positions(node, &pose).unwrap()[0];
        assert!(
            (end[0] - start[0]).abs() < 1e-8
                && (end[1] - start[1] - 2.).abs() < 1e-8
                && end[2] == start[2],
            "{start:?} -> {end:?}"
        );
    }
}
