use fbx_rs::{cache, load, DeformError, Matrix, Scene, SkinningMethod};

const PIVOT: &str = include_str!("fixtures/dq-pivot.fbx");

fn pure() -> String {
    PIVOT.replace(
        r#"SkinningType: "Blend"
  Indexes: *2 { a: 2,0 }
  BlendWeights: *2 { a: 1,0.25 }"#,
        r#"SkinningType: "DualQuaternion""#,
    )
}

fn read(bytes: &[u8]) -> (Scene, usize) {
    let scene = load(bytes, &Default::default()).unwrap();
    let node = scene
        .nodes()
        .iter()
        .position(|n| n.mesh() == Some(0))
        .unwrap();
    (scene, node)
}

fn near(a: [f64; 3], b: [f64; 3]) {
    assert!(
        a.into_iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-10),
        "{a:?} vs {b:?}"
    );
}

#[test]
fn sparse_mix_uses_evaluated_binds_and_preserves_a_rotating_pivot() {
    let (scene, node) = read(PIVOT.as_bytes());
    let skin = &scene.skin_deformers()[0];
    assert_eq!(skin.skinning_method, SkinningMethod::BlendedDqLinear);
    assert_eq!(skin.dq_vertices, [2, 0]);
    assert_eq!(
        skin.vertices
            .iter()
            .map(|v| v.dq_weight)
            .collect::<Vec<_>>(),
        [0.25, 0., 1., 0.]
    );
    let key = cache::CacheKey::new(b"dq-pivot", &Default::default(), &Default::default()).unwrap();
    let mut bytes = Vec::new();
    scene.write_cache(&key, &mut bytes).unwrap();
    let restored = cache::read(&bytes, &key, &Default::default()).unwrap();
    for scene in [&scene, &restored] {
        let sample = |time| {
            scene
                .deformed_positions(node, &scene.evaluate(Some(0), time).unwrap())
                .unwrap()
        };
        let initial = sample(0.);
        near(initial[0], [1., 0., 0.]);
        near(initial[1], [0., 1., 0.]);
        near(initial[2], [0., 0., 1.]);
        near(initial[3], [11., 1., 1.]);
        let mid = sample(0.5);
        let d = 2_f64.sqrt();
        near(mid[0], [1. + 0.75 + 0.25 * d, 2. - 0.75 - 0.25 * d, 0.]);
        // Linear skinning collapses the XY coordinates onto the pivot.
        // DQ instead rotates each point 90 degrees around the same pivot.
        let end = sample(1.);
        near(end[0], [1.5, 2., 0.]);
        near(end[1], [1., 2., 0.]);
        near(end[2], [3., 1., 1.]);
        near(end[3], [11., 1., 1.]);
        assert_eq!(scene.meshes()[0].positions().values()[0], [1., 0., 0.]);
    }
}

#[test]
fn dual_quaternion_uses_all_influences_and_keeps_radius() {
    check_maya_rigs();
    let (scene, node) = read(pure().as_bytes());
    let skin = &scene.skin_deformers()[0];
    assert_eq!(skin.skinning_method, SkinningMethod::DualQuaternion);
    assert!(skin.vertices.iter().all(|v| v.dq_weight == 1.));
    assert_eq!(skin.clusters, [1, 0]);
    let points = scene
        .deformed_positions(node, &scene.evaluate(None, 1.).unwrap())
        .unwrap();
    near(points[0], [3., 2., 0.]);
    near(points[1], [2., 1., 0.]);
    near(points[2], [3., 1., 1.]);
    near(points[3], [11., 1., 1.]);
}

fn rotation(deg: f64, scale: [f64; 3], t: [f64; 3]) -> Matrix {
    let (s, c) = deg.to_radians().sin_cos();
    let [x, y, z] = scale;
    Matrix([
        x * c,
        x * s,
        0.,
        -y * s,
        y * c,
        0.,
        0.,
        0.,
        z,
        t[0],
        t[1],
        t[2],
    ])
}

#[test]
fn antipodal_representatives_align_both_rotation_and_translation() {
    let (scene, node) = read(pure().as_bytes());
    let mut pose = scene.evaluate(None, 0.).unwrap();
    for degrees in [110., -110.] {
        // The short arc between +/-110 passes through a half turn.
        // A missing sign on the dual part also loses the translation.
        pose.skin_matrices[0] = rotation(degrees, [1.; 3], [3., 4., 5.]);
        pose.skin_matrices[1] = rotation(-degrees, [1.; 3], [3., 4., 5.]);
        let points = scene.deformed_positions(node, &pose).unwrap();
        near(points[0], [2., 4., 5.]);
        near(points[1], [3., 3., 5.]);
        near(points[2], [3., 4., 6.]);
    }
}

#[test]
fn average_signed_axis_scales_before_rotation() {
    let (scene, node) = read(pure().as_bytes());
    let mut pose = scene.evaluate(None, 0.).unwrap();
    pose.skin_matrices[0] = rotation(0., [2., 3., 4.], [0.; 3]);
    pose.skin_matrices[1] = rotation(180., [4., 5., 6.], [0.; 3]);
    let points = scene.deformed_positions(node, &pose).unwrap();
    near(points[0], [0., 3., 0.]);
    near(points[1], [-4., 0., 0.]);
    near(points[2], [0., 0., 5.]);
    for m in &mut pose.skin_matrices {
        *m = rotation(90., [-2., 3., 4.], [1., 2., 3.]);
    }
    let mirrored = scene.deformed_positions(node, &pose).unwrap();
    near(mirrored[0], [1., 0., 3.]);
    near(mirrored[1], [-2., 2., 3.]);
    near(mirrored[2], [1., 2., 7.]);
}

#[test]
fn unequal_and_tiny_authored_weights_are_normalized_without_sum_overflow() {
    for (a, b) in [("1", "3"), ("1e-250", "3e-250"), ("5e307", "1.5e308")] {
        let input = pure()
            .replacen("2,2,2 }", &format!("{a},{a},{a} }}"), 1)
            .replacen("2,2,2 }", &format!("{b},{b},{b} }}"), 1);
        let (scene, node) = read(input.as_bytes());
        let mut pose = scene.evaluate(None, 0.).unwrap();
        pose.skin_matrices[0] = Matrix::IDENTITY;
        pose.skin_matrices[1] = rotation(0., [1.; 3], [8., 4., 1.]);
        near(
            scene.deformed_positions(node, &pose).unwrap()[0],
            [7., 3., 0.75],
        );
        // Normalized sum of identity and the Z half-turn quaternion is
        // (0,0,3,1)/sqrt(10), giving cos=-0.8, sin=0.6.
        pose.skin_matrices[1] = rotation(180., [1.; 3], [0.; 3]);
        near(
            scene.deformed_positions(node, &pose).unwrap()[0],
            [-0.8, 0.6, 0.],
        );
    }
}

#[test]
fn sparse_shape_delta_is_transformed_once_before_dual_quaternion_skinning() {
    let input = include_str!("fixtures/allocation-rich.fbx")
        .replace(
            "SkinningType: \"Linear\"",
            "SkinningType: \"DualQuaternion\"",
        )
        .replace(
            r#"P: "Lcl Scaling""#,
            r#"P: "GeometricRotation", "Vector3D", "Vector", "",0,0,90
  P: "GeometricTranslation", "Vector3D", "Vector", "",50,0,0
  P: "GeometricScaling", "Vector3D", "Vector", "",2,3,1
  P: "Lcl Scaling""#,
        );
    let (scene, node) = read(input.as_bytes());
    let mut pose = scene.evaluate(None, 0.).unwrap();
    pose.skin_matrices[0] = rotation(90., [1.; 3], [5., 7., 0.]);
    pose.blend_weights[0] = 0.;
    let start = scene.deformed_positions(node, &pose).unwrap()[0];
    pose.blend_weights[0] = 0.5;
    let end = scene.deformed_positions(node, &pose).unwrap()[0];
    near(std::array::from_fn(|j| end[j] - start[j]), [-1., 0., 0.]);
}

#[test]
fn malformed_factors_bindings_and_influences_are_explicit_errors() {
    for input in [
        PIVOT.replace("1,0.25 }", "1,1.1 }"),
        PIVOT.replace("1,0.25 }", "1,-1 }"),
        pure().replace("2,2,2 }", "2,-1,2 }"),
        pure().replace(r#" C: "OO",4,7"#, ""),
        pure()
            .lines()
            .filter(|l| !l.trim_start().starts_with("Transform"))
            .collect::<Vec<_>>()
            .join("\n"),
    ] {
        let (scene, node) = read(input.as_bytes());
        let pose = scene.evaluate(None, 0.).unwrap();
        assert!(matches!(
            scene.deformed_positions(node, &pose),
            Err(DeformError::Unsupported(_))
        ));
    }
    let (scene, node) = read(pure().as_bytes());
    let mut pose = scene.evaluate(None, 0.).unwrap();
    pose.skin_matrices[0].0[0] = f64::NAN;
    assert!(matches!(
        scene.deformed_positions(node, &pose),
        Err(DeformError::NonFinite)
    ));
    pose.skin_matrices.clear();
    assert!(matches!(
        scene.deformed_positions(node, &pose),
        Err(DeformError::InvalidPose)
    ));
}

#[test]
fn zero_influence_and_linear_only_vertices_need_no_dual_quaternion() {
    let input = PIVOT.replacen("2,2,2 }", "0,2,0 }", 1);
    let (scene, node) = read(input.as_bytes());
    let mut pose = scene.evaluate(None, 0.).unwrap();
    pose.skin_matrices[0] = Matrix([0.; 12]);
    let points = scene.deformed_positions(node, &pose).unwrap();
    near(points[0], [1., 0., 0.]);
    near(points[1], [0., 0.5, 0.]);
    near(points[2], [0., 0., 1.]);
}

// These optional comparisons use unmodified ufbx/data exports. The generated
// pivot and scale fixtures still exercise the same paths in offline builds.
fn check_maya_rigs() {
    let Some(dir) = std::env::var_os("FBX_RS_DQ_RIG_DIR") else {
        return;
    };
    let from_file = |name: &str| {
        let path = std::path::Path::new(&dir).join(format!("{name}.fbx"));
        read(&std::fs::read(path).unwrap())
    };
    for scaled in [false, true] {
        let file = if scaled {
            "maya_dual_quaternion_scale_7500_ascii"
        } else {
            "maya_dual_quaternion_7500_ascii"
        };
        let (scene, node) = from_file(file);
        let skin = &scene.skin_deformers()[0];
        assert_eq!(skin.skinning_method, SkinningMethod::DualQuaternion);
        let base = scene.meshes()[0].positions().values();
        let output = scene
            .deformed_positions(node, &scene.evaluate(None, 0.).unwrap())
            .unwrap();
        assert_eq!(output.len(), 44);
        // Joint 1 leaves the mesh unchanged. Joint 2 rotates 170 degrees
        // about Y and translates 1 cm along X. In the XZ plane this is a
        // rotation around a fixed pivot. Solve it geometrically, without the
        // library's matrix decomposition or dual-quaternion arithmetic.
        let half = 85_f64.to_radians();
        let cx = 0.005;
        let cz = -cx / half.tan();
        let mut max_error = 0f64;
        for ((range, p), q) in skin.vertices.iter().zip(base).zip(output) {
            let weights = &skin.weights[range.weight_begin..range.weight_begin + range.num_weights];
            assert_eq!(weights.len(), 2);
            let w = weights
                .iter()
                .find(|w| skin.clusters[w.cluster_index] == 1)
                .unwrap()
                .weight
                / weights.iter().map(|w| w.weight).sum::<f64>();
            let angle = 2. * (w * half.sin()).atan2(1. - w + w * half.cos());
            let (s, c) = angle.sin_cos();
            let x = p[0] * if scaled { 1. - 0.5 * w } else { 1. } - cx;
            let z = p[2] * if scaled { 1. + w } else { 1. } - cz;
            let want = [cx + c * x + s * z, p[1], cz - s * x + c * z];
            near(q, want);
            for j in 0..3 {
                max_error = max_error.max((q[j] - want[j]).abs());
            }
        }
        eprintln!("{file}: 44 positions, max analytic error {max_error:e} m");
    }
    let sample = |name| {
        let (scene, node) = from_file(name);
        let skin = &scene.skin_deformers()[0];
        assert_eq!(skin.skinning_method, SkinningMethod::BlendedDqLinear);
        assert!(skin
            .vertices
            .iter()
            .any(|v| v.dq_weight > 0. && v.dq_weight < 1.));
        [1. / 24., 0.5, 1.].map(|time| {
            let pose = scene.evaluate(Some(0), time).unwrap();
            let got = scene.deformed_positions(node, &pose).unwrap();
            assert_eq!(got.len(), 674);
            got
        })
    };
    let a = sample("maya_dq_weights_7500_ascii");
    let b = sample("maya_dq_weights_7500_binary");
    assert_ne!(a[0], a[2]);
    let max_error = a
        .iter()
        .flatten()
        .flatten()
        .zip(b.iter().flatten().flatten())
        .map(|(x, y)| (x - y).abs())
        .fold(0., f64::max);
    eprintln!("Maya blend: 674 points, 3 samples, max ASCII/binary error {max_error:e} m");
    assert!(max_error < 1e-6);
}

#[test]
fn sparse_mix_normalizes_large_influences_even_at_the_linear_endpoint() {
    let input = PIVOT.replace("2,2,2 }", "1e308,1e308,1e308 }");
    let (scene, node) = read(input.as_bytes());
    let points = scene
        .deformed_positions(node, &scene.evaluate(None, 1.).unwrap())
        .unwrap();
    near(points[0], [1.5, 2., 0.]);
    near(points[1], [1., 2., 0.]);
    near(points[2], [3., 1., 1.]);
}
