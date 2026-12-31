use fbx_rs::{
    load,
    nurbs::{self, Error, Form, Limits},
    syntax, LoadOptions, UnsupportedKind,
};

const PLANE: &str = r#"; FBX 7.4.0 project file
FBXHeaderExtension: {
    FBXVersion: 7400
}
Objects: {
    Geometry: 51, "Geometry::Plane", "NurbsSurface" {
        NurbsSurfaceOrder: 2, 2
        Dimensions: 2, 2
        Form: "Open", "Open"
        Step: 2, 1
        FlipNormals: 0
        Points: *16 { a: 0,0,0,1, 1,0,0,1, 0,1,0,1, 1,1,0,1 }
        KnotVectorU: *4 { a: 2,2,4,4 }
        KnotVectorV: *4 { a: -1,-1,1,1 }
    }
    Model: 4, "Model::Back", "NurbsSurface" {}
    Model: 2, "Model::Front", "NurbsSurface" {}
    Material: 3, "Material::Blue", "" {}
}
Connections: {
    C: "OO",51,2
    C: "OO",51,4
    C: "OO",3,2
    C: "OO",2,0
    C: "OO",4,0
}
"#;

fn parse(s: &str) -> syntax::Document<'_> {
    syntax::parse(s.as_bytes(), &Default::default()).unwrap()
}

fn plane_surface<'a>(document: &'a syntax::Document<'a>) -> nurbs::Surface<'a> {
    nurbs::surfaces(document, &Limits::default())
        .unwrap()
        .remove(0)
}

#[test]
fn plane_has_instance_links_source_units_and_knot_uvs() {
    let document = parse(PLANE);
    let plane = plane_surface(&document);
    assert_eq!(plane.source().source_id, Some(51));
    assert_eq!(plane.source().name, b"Geometry::Plane");
    assert_eq!(
        plane
            .models()
            .iter()
            .map(|m| m.source_id)
            .collect::<Vec<_>>(),
        [Some(2), Some(4)]
    );
    assert_eq!(plane.bases()[0].knots(), &[2., 2., 4., 4.]);
    assert_eq!(plane.bases()[1].domain(), [-1., 1.]);
    assert_eq!(plane.bases()[0].form(), Form::Open);
    assert_eq!(plane.bases()[0].order(), 2);
    assert_eq!(plane.bases()[0].count(), 2);
    assert_eq!(plane.control_points()[2], [0., 1., 0., 1.]);
    assert_eq!(plane.step(), [2, 1]);
    let mesh = plane.tessellate(plane.step(), &Limits::default()).unwrap();
    assert_eq!(mesh.positions.len(), 6);
    assert_eq!(mesh.positions[1], [0.5, 0., 0.]);
    assert_eq!(mesh.positions[5], [1., 1., 0.]);
    assert_eq!(mesh.uvs[1], [3., -1.]);
    assert_eq!(mesh.uvs[5], [4., 1.]);
    assert_eq!(mesh.normals, [[0., 0., 1.]; 6]);
    assert_eq!(mesh.triangles, [[0, 1, 4], [4, 3, 0], [1, 2, 5], [5, 4, 1]]);

    let scene = load(PLANE.as_bytes(), &LoadOptions::default()).unwrap();
    assert!(scene.meshes().is_empty());
    assert!(scene
        .unsupported()
        .iter()
        .any(|u| u.kind == UnsupportedKind::CurveOrSurfaceGeometry && u.source_id == 51));
    let instance = scene
        .nodes()
        .iter()
        .find(|node| node.source_id() == plane.models()[0].source_id)
        .unwrap();
    assert_eq!(scene.materials()[instance.materials()[0]].name(), "Blue");
}

#[test]
fn flip_changes_normals_without_reordering_triangles() {
    let flipped = PLANE.replace("FlipNormals: 0", "FlipNormals: 1");
    let doc = parse(&flipped);
    let surface = plane_surface(&doc);
    assert!(surface.flip_normals());
    let mesh = surface.tessellate([1, 1], &Limits::default()).unwrap();
    assert_eq!(mesh.normals, [[0., 0., -1.]; 4]);
    assert_eq!(mesh.triangles, [[0, 1, 3], [3, 2, 0]]);
}

fn strip(form: &str, count: usize, order: usize, knots: &str, coords: &str) -> String {
    PLANE
        .replace("Form: \"Open\"", &format!("Form: \"{form}\""))
        .replace("Dimensions: 2, 2", &format!("Dimensions: {count}, 2"))
        .replace("Order: 2, 2", &format!("Order: {order}, 2"))
        .replace(
            "*4 { a: 2,2,4,4 }",
            &format!("*{} {{ a: {knots} }}", knots.split(',').count()),
        )
        .replace(
            "*16 { a: 0,0,0,1, 1,0,0,1, 0,1,0,1, 1,1,0,1 }",
            &format!("*{} {{ a: {coords} }}", count * 8),
        )
}

#[test]
fn rational_quarter_circle_weights_are_applied_once() {
    let s = strip(
        "Open",
        3,
        3,
        "0,0,0,1,1,1",
        "1,0,0,1, 1,1,0,0.7071067811865476, 0,1,0,1, 1,0,1,1, 1,1,1,0.7071067811865476, 0,1,1,1",
    );
    let document = parse(&s);
    let mesh = plane_surface(&document)
        .tessellate([8, 2], &Limits::default())
        .unwrap();
    assert_eq!(mesh.triangles.len(), 32);
    for [x, y, _] in &mesh.positions {
        assert!((x.hypot(*y) - 1.).abs() < 1e-12);
    }
    for i in [0, 1] {
        assert!((mesh.positions[4][i] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
        assert!((mesh.normals[4][i] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
    }
}

#[test]
fn repeated_interior_knots_share_the_boundary_row() {
    let s = strip(
        "Open",
        5,
        3,
        "0,0,0,1,1,2,2,2",
        "0,0,0,1, 1,0,0,1, 2,0,0,1, 3,0,0,1, 4,0,0,1, 0,0,1,1, 1,0,1,1, 2,0,1,1, 3,0,1,1, 4,0,1,1",
    );
    let document = parse(&s);
    let plane = plane_surface(&document);
    assert_eq!(plane.bases()[0].spans(), 2);
    let mesh = plane.tessellate([2, 1], &Limits::default()).unwrap();
    assert_eq!(mesh.positions.len(), 10);
    assert_eq!(mesh.positions[2], [2., 0., 0.]);
}

#[test]
fn closed_and_periodic_seams_share_normals_and_keep_parametric_uvs() {
    for (form, order, knots) in [
        ("Closed", 2, "0,0,1,2,3,4,4"),
        ("Periodic", 3, "-2,-1,0,1,2,3,4,5,6"),
    ] {
        let s = strip(
            form,
            4,
            order,
            knots,
            "1,0,0,1, 0,1,0,1, -1,0,0,1, 0,-1,0,1, 1,0,1,1, 0,1,1,1, -1,0,1,1, 0,-1,1,1",
        );
        let document = parse(&s);
        let mesh = plane_surface(&document)
            .tessellate([2, 1], &Limits::default())
            .unwrap();
        assert_eq!(mesh.triangles.len(), 16);
        assert_eq!(mesh.positions[0], mesh.positions[8]);
        assert_eq!(mesh.normals[0], mesh.normals[8]);
        assert_eq!(mesh.uvs[0], [0., -1.]);
        assert_eq!(mesh.uvs[8], [4., -1.]);
    }
}

#[test]
fn pole_has_no_zero_area_triangle() {
    let s = PLANE.replace("1,1,0,1 }", "0,1,0,1 }");
    let document = parse(&s);
    let mesh = plane_surface(&document)
        .tessellate([2, 1], &Limits::default())
        .unwrap();
    assert_eq!(mesh.triangles.len(), 2);
    assert_eq!(mesh.normals, [[0., 0., 1.]; 6]);
}

#[test]
fn patch_is_diagnosed_and_trimmed_surfaces_are_not_filled() {
    let s = PLANE
        .replace(
            "Objects: {",
            r#"Objects: {
    Geometry: 53, "Geometry::Patch", "Patch" {}
    Geometry: 54, "Geometry::Wrapper", "TrimNurbsSurface" {}"#,
        )
        .replace("Connections: {", "Connections: {\n    C: \"OO\",51,54");
    let document = parse(&s);
    let surfaces = nurbs::surfaces(&document, &Limits::default()).unwrap();
    assert_eq!(surfaces.len(), 1);
    assert!(surfaces[0].is_trimmed());
    assert_eq!(
        surfaces[0]
            .tessellate([2, 2], &Limits::default())
            .unwrap_err(),
        Error::Trimmed
    );
    let scene = load(s.as_bytes(), &LoadOptions::default()).unwrap();
    for id in [51, 53, 54] {
        assert!(scene
            .unsupported()
            .iter()
            .any(|u| u.source_id == id && u.kind == UnsupportedKind::CurveOrSurfaceGeometry));
    }
}

#[test]
fn invalid_net_knots_weights_and_form_are_rejected() {
    for (old, new) in [
        ("Dimensions: 2, 2", "Dimensions: 2, 3"),
        ("Order: 2, 2", "Order: 1, 2"),
        ("2,2,4,4", "2,3,2,4"),
        ("2,2,4,4", "2,2,2,2"),
        ("2,2,4,4", "2,2,2,4"),
        ("1,1,0,1 }", "1,1,0,0 }"),
        ("1,1,0,1 }", "1,1,0,-1 }"),
        ("\"Open\",", "\"Other\","),
    ] {
        let s = PLANE.replace(old, new);
        let doc = parse(&s);
        assert!(
            matches!(
                nurbs::surfaces(&doc, &Limits::default()),
                Err(Error::InvalidSurface { .. })
            ),
            "{s}"
        );
    }
}

#[test]
fn detail_and_resource_limits_are_enforced_before_output() {
    let s = PLANE.replace("Step: 2, 1", "Step: 2147483647, 1");
    let doc = parse(&s);
    let surface = plane_surface(&doc);
    let default = Limits::default();
    assert!(matches!(
        surface.tessellate(surface.step(), &default),
        Err(Error::LimitExceeded("max_subdivision"))
    ));
    assert!(matches!(
        surface.tessellate([0, 1], &default),
        Err(Error::ZeroSubdivision)
    ));
    assert!(matches!(
        nurbs::surfaces(
            &doc,
            &Limits {
                max_control_points: 3,
                ..default
            }
        ),
        Err(Error::LimitExceeded("max_control_points"))
    ));
    assert!(matches!(
        nurbs::surfaces(
            &doc,
            &Limits {
                max_allocation: 1,
                ..default
            }
        ),
        Err(Error::LimitExceeded("max_allocation"))
    ));
    let bound = Limits {
        max_vertices: 4,
        max_triangles: 2,
        max_work: 48,
        max_allocation: 4 * 64 + 2 * 12,
        ..default
    };
    assert!(surface.tessellate([1, 1], &bound).is_ok());
    for (name, limit) in [
        (
            "max_vertices",
            Limits {
                max_vertices: 3,
                ..bound
            },
        ),
        (
            "max_triangles",
            Limits {
                max_triangles: 1,
                ..bound
            },
        ),
        (
            "max_allocation",
            Limits {
                max_allocation: 4 * 64 + 2 * 12 - 1,
                ..bound
            },
        ),
        (
            "max_work",
            Limits {
                max_work: 47,
                ..bound
            },
        ),
    ] {
        assert_eq!(
            surface.tessellate([1, 1], &limit).unwrap_err(),
            Error::LimitExceeded(name)
        );
    }
}

fn patch(kind: &str, n: usize, closed: bool) -> String {
    let points = (0..4)
        .flat_map(|j| {
            (0..n).map(move |i| {
                if closed {
                    let (x, y) = [(1, 0), (0, 1), (-1, 0), (0, -1)][i];
                    format!("{x},{y},{j}")
                } else {
                    format!("{i},{j},{}", usize::from(i == 1 && j == 1))
                }
            })
        })
        .collect::<Vec<_>>()
        .join(",");
    let fields = format!(
        r#"PatchVersion: 100
        PatchType: "{kind}", "{kind}"
        Dimensions: {n},4
        Step: 3,2
        Closed: {},0
        UCapped: 0,0
        VCapped: 0,0
        Points: *{} {{ a: {points} }}"#,
        usize::from(closed),
        n * 4 * 3
    );
    let mut plane = PLANE.to_string();
    let start = PLANE.find("NurbsSurfaceOrder:").unwrap();
    let end = PLANE.find("\n    }\n    Model:").unwrap();
    plane.replace_range(start..end, &fields);
    plane.replace("NurbsSurface", "Patch")
}

#[test]
fn patch_bases_use_polynomial_weights_and_sdk_winding() {
    use nurbs::PatchType;
    for (name, kind, step, triangles, mid_z) in [
        ("Linear", PatchType::Linear, [3, 2], 108, 1.),
        ("Bezier", PatchType::Bezier, [9, 6], 108, 16. / 81.),
        ("BSpline", PatchType::BSpline, [3, 2], 12, 4. / 9.),
    ] {
        let s = patch(name, 4, false);
        let doc = parse(&s);
        let limits = Limits::default();
        assert!(nurbs::surfaces(&doc, &limits).unwrap().is_empty());
        let patch = nurbs::patches(&doc, &limits).unwrap().remove(0);
        assert_eq!(patch.patch_types(), Some([kind; 2]));
        assert_eq!(patch.step(), step);
        assert_eq!(patch.control_points()[5], [1., 1., 1., 1.]);
        assert_eq!(patch.models().len(), 2);
        let mesh = patch.tessellate(step, &limits).unwrap();
        assert_eq!(mesh.triangles.len(), triangles);
        let p = mesh.positions[if name == "BSpline" { 0 } else { 23 }];
        assert!(
            (p[0] - 1.).abs() < 1e-12 && (p[1] - 1.).abs() < 1e-12 && (p[2] - mid_z).abs() < 1e-12,
            "{name} {p:?}"
        );
        assert!(mesh.normals.iter().all(|n| n[2] < 0.));
        for triangle in mesh.triangles {
            let [[ax, ay], [bx, by], [cx, cy]] = triangle.map(|i| mesh.uvs[i as usize]);
            assert!((bx - ax) * (cy - ay) < (by - ay) * (cx - ax));
        }
    }
}

#[test]
fn wrapped_patch_closes_with_exactly_matching_normals() {
    let s = patch("BSpline", 4, true);
    let doc = parse(&s);
    let patch = nurbs::patches(&doc, &Limits::default()).unwrap().remove(0);
    let mesh = patch.tessellate(patch.step(), &Limits::default()).unwrap();
    assert_eq!(mesh.triangles.len(), 48);
    assert_eq!(mesh.positions[0], mesh.positions[12]);
    assert_eq!(mesh.normals[0], mesh.normals[12]);
    assert!((mesh.positions[0][1] - 2. / 3.).abs() < 1e-12);
    assert!((mesh.positions[0][2] - 1.).abs() < 1e-12);
    assert!(mesh.normals[0][1] < -0.999);
}

#[test]
fn unsupported_patch_types_are_never_reinterpreted_as_a_grid() {
    for s in [
        patch("Cardinal", 4, false),
        patch("Bezier", 4, true),
        patch("BSpline", 4, false).replace("UCapped: 0,0", "UCapped: 0,1"),
    ] {
        assert!(matches!(
            nurbs::patches(&parse(&s), &Limits::default()),
            Err(Error::UnsupportedPatch { node: _, field: _ })
        ));
    }
}

#[test]
fn curve_uses_a_single_rational_weight_and_bounded_detail() {
    let s = PLANE
        .replace("NurbsSurface", "NurbsCurve")
        .replace("NurbsCurveOrder: 2, 2", "Order: 3")
        .replace("Dimensions: 2, 2", "Dimension: 3")
        .replace("Form: \"Open\", \"Open\"", "Form: \"Open\"")
        .replace(
            "*16 { a: 0,0,0,1, 1,0,0,1, 0,1,0,1, 1,1,0,1 }",
            "*12 { a: 1,0,0,1, 1,1,0,0.7071067811865476, 0,1,0,1 }",
        )
        .replace(
            "KnotVectorU: *4 { a: 2,2,4,4 }",
            "KnotVector: *6 { a: 0,0,0,1,1,1 }",
        );
    let doc = parse(&s);
    let limits = Limits::default();
    let curve = nurbs::curves(&doc, &limits).unwrap().remove(0);
    assert_eq!(curve.dimension(), 3);
    assert_eq!(curve.models().len(), 2);
    assert_eq!(curve.basis().order(), 3);
    let line = curve.tessellate(2, &limits).unwrap();
    assert_eq!(line.len(), 3);
    assert_eq!(line[0], [1., 0., 0.]);
    assert_eq!(line[2], [0., 1., 0.]);
    assert!((line[1][1] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
    assert_eq!(curve.tessellate(0, &limits), Err(Error::ZeroSubdivision));
    assert_eq!(
        curve.tessellate(
            2,
            &Limits {
                max_work: 35,
                ..limits
            }
        ),
        Err(Error::LimitExceeded("max_work"))
    );
}

#[test]
fn binary_array_views_respect_byte_order_and_reject_non_finite_data() {
    for big_endian in [false, true] {
        let mut doc = parse(PLANE);
        let i = doc
            .nodes
            .iter()
            .find(|n| n.name == b"Points")
            .unwrap()
            .properties
            .start;
        for high in [1.0, f64::INFINITY, f64::NAN] {
            let bytes: Vec<u8> = [
                0., 0., 0., 1., high, 0., 0., 1., 0., 1., 0., 1., high, 1., 0., 1.,
            ]
            .into_iter()
            .flat_map(|x| {
                if big_endian {
                    x.to_be_bytes()
                } else {
                    x.to_le_bytes()
                }
            })
            .collect();
            doc.properties[i] = syntax::Property::Array {
                kind: b'd',
                count: 16,
                big_endian,
                bytes: bytes.into(),
            };
            let result = nurbs::surfaces(&doc, &Limits::default());
            if high.is_finite() {
                let mesh = result.unwrap()[0]
                    .tessellate([1, 1], &Limits::default())
                    .unwrap();
                assert_eq!(mesh.positions[3], [1., 1., 0.]);
            } else {
                assert!(matches!(
                    result,
                    Err(Error::InvalidSurface {
                        field: "Points",
                        ..
                    })
                ));
            }
        }
    }
}

#[test]
fn legacy_scalar_net_links_to_a_name_based_model() {
    let source = br#"; FBX 6.1.0 project file
FBXHeaderExtension: {
    FBXVersion: 6100
}
Objects: {
    Geometry: "Geometry::S", "NurbsSurface" {
        NurbsSurfaceOrder: 2, 2
        Dimensions: 2, 2
        Form: "Open", "Open"
        Points: 0,0,0,1, 1,0,0,1, 0,1,0,1, 1,1,0,1
        KnotVectorU: 0,0,1,1
        KnotVectorV: 0,0,1,1
    }
    Model: "Model::Holder", "NurbsSurface" {}
}
Connections: {
    Connect: "OO", "Geometry::S", "Model::Holder"
}
"#;
    let doc = syntax::parse(source, &Default::default()).unwrap();
    let surface = plane_surface(&doc);
    assert_eq!(surface.source().source_id, None);
    assert_eq!(surface.models()[0].name, b"Model::Holder");
    assert_eq!(surface.step(), [4, 4]);
    assert_eq!(
        surface
            .tessellate([1, 1], &Limits::default())
            .unwrap()
            .triangles
            .len(),
        2
    );
}
