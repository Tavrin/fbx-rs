use fbx_rs::{
    constraints::{read, Error, Kind},
    syntax, Limits,
};

const RIG: &str = r#"; FBX 7.4.0 project file
FBXHeaderExtension: {
    FBXVersion: 7400
}
Definitions: {
    ObjectType: "Constraint" {
        PropertyTemplate: "FbxConstraintPosition" {
            Properties70: {
                P: "Weight", "Weight", "", "A",25
            }
        }
        PropertyTemplate: "FbxConstraintParent" {
            Properties70: {
                P: "Weight", "Weight", "", "A",50
                P: "AffectScalingY", "bool", "", "",1
            }
        }
    }
}
Objects: {
    Model: 100, "Model::Child", "Null" {}
    Model: 101, "Model::A", "Null" {}
    Model: 102, "Model::B", "Null" {}
    Constraint: 103, "Constraint::Tie", "Parent-Child" {
        Properties70: {
            P: "Active", "bool", "", "",0
            P: "B.Weight", "Number", "", "A",200
            P: "B.Offset R", "Vector", "", "A",0,0,90
            P: "A.Weight", "Number", "", "A",0
            P: "A.Offset T", "Vector", "", "A",2,3,4
            P: "AffectTranslationY", "bool", "", "",0
        }
    }
    Constraint: 104, "Constraint::Point", "Position From Positions" {}
    Constraint: 105, "Constraint::Look", "Aim" {
        Properties70: {
            P: "RotationOffset", "Vector", "", "A",5,-3,9
            P: "AffectX", "bool", "", "",0
        }
    }
    Constraint: 106, "Constraint::Chain", "Single Chain IK" {
        Properties70: {
            P: "PoleVector", "Vector", "", "A",1,3,5
            P: "B.Weight", "Number", "", "A",0.75
        }
    }
    AnimationCurveNode: 107, "AnimCurveNode::W", "" {}
    Constraint: 108, "Constraint::Custom", "StudioSolver" {}
}
Connections: {
    C: "OP",102,103,"Source (Parent)"
    C: "OP",100,104,"Constrained Object"
    C: "OP",100,103,"Constrained object (Child)"
    C: "OP",101,103,"Source (Parent)"
    C: "OP",107,103,"Weight"
    C: "OP",102,105,"World Up Object"
    C: "OP",101,105,"Aim At Object"
    C: "OP",101,106,"End Joint"
    C: "OP",102,106,"Pole Vector Object"
    C: "OP",100,106,"First Joint"
    C: "OP",101,106,"Effector"
}
"#;

#[test]
fn targets_keep_order_and_templates_are_kind_specific() {
    let doc = syntax::parse(RIG.as_bytes(), &Default::default()).unwrap();
    let cs = read(&doc, &Limits::default()).unwrap();
    assert_eq!(cs.len(), 5);
    let p = &cs[0];
    assert_eq!(p.kind, Kind::Parent);
    assert!(!p.active);
    assert_eq!(p.weight, 0.5);
    assert_eq!(p.driven.unwrap().name, b"Child");
    assert_eq!(p.targets.len(), 2);
    assert_eq!(p.targets[0].model.source_id, Some(102));
    assert_eq!(p.targets[0].weight, 2.);
    assert_eq!(p.targets[0].offset.rotation, [0., 0., 90.]);
    assert_eq!(p.targets[1].offset.translation, [2., 3., 4.]);
    assert_eq!(p.targets[1].weight, 0.);
    assert_eq!(p.targets[1].offset.scale, [1.; 3]);
    assert_eq!(p.translation_axes, [true, false, true]);
    assert_eq!(p.scale_axes, [false, true, false]);
    assert_eq!(p.animation[0].curve_node.source_id, Some(107));
    assert_eq!(p.animation[0].property, b"Weight");
    assert_eq!(cs[1].kind, Kind::Position);
    assert_eq!(cs[1].weight, 0.25);
    assert_eq!(cs[2].world_up.unwrap().source_id, Some(102));
    assert_eq!(cs[2].targets[0].model.source_id, Some(101));
    assert_eq!(cs[2].rotation_axes, [false, true, true]);
    assert_eq!(cs[2].offset.rotation, [5., -3., 9.]);
    assert_eq!(cs[3].kind, Kind::SingleChainIk);
    assert_eq!(cs[3].driven.unwrap().name, b"Child");
    assert_eq!(cs[3].targets[0].weight, 0.75);
    assert_eq!(cs[3].end_joint.unwrap().name, b"A");
    assert_eq!(cs[3].effector.unwrap().name, b"A");
    assert_eq!(cs[3].pole_vector, [1., 3., 5.]);
    assert_eq!(cs[4].kind, Kind::Other);
    assert_eq!(cs[4].subtype, b"StudioSolver");
    assert!(cs[4].driven.is_none());
}

#[test]
fn legacy_property_to_object_driven_link() {
    let input = br#"; FBX 6.1.0 project file
FBXHeaderExtension: {
    FBXVersion: 6100
}
Objects: {
    Model: "Model::From", "Null" {}
    Model: "Model::To", "Null" {}
    Constraint: "Constraint::Rotation", "Rotation From Rotations" {
        Properties60: {
            Property: "From.Weight", "Number", "A",60
            Property: "Rotation", "Vector", "A",1,2,-3
        }
    }
}
Connections: {
    Connect: "PO","Constraint::Rotation","Constrained Object","Model::To"
    Connect: "OP","Model::From","Constraint::Rotation","Source"
}
"#;
    let doc = syntax::parse(input, &Default::default()).unwrap();
    let cs = read(&doc, &Limits::default()).unwrap();
    assert_eq!(cs.len(), 1);
    let c = &cs[0];
    assert_eq!(c.kind, Kind::Rotation);
    assert_eq!(c.driven.unwrap().name, b"To");
    assert_eq!(c.driven.unwrap().source_id, None);
    assert_eq!(c.targets[0].model.name, b"From");
    assert_eq!(c.targets[0].weight, 0.6);
    assert_eq!(c.offset.rotation, [1., 2., -3.]);
}

#[test]
fn malformed_offsets_conflicting_drivers_and_limits() {
    let doc = syntax::parse(RIG.as_bytes(), &Default::default()).unwrap();
    for limits in [
        Limits {
            max_allocation: 1,
            ..Default::default()
        },
        Limits {
            max_connections: 1,
            ..Default::default()
        },
        Limits {
            max_properties: 1,
            ..Default::default()
        },
    ] {
        assert!(matches!(read(&doc, &limits), Err(Error::LimitExceeded(_))));
    }
    let bad = RIG.replace("2,3,4", "2,3");
    let doc = syntax::parse(bad.as_bytes(), &Default::default()).unwrap();
    assert!(matches!(
        read(&doc, &Limits::default()),
        Err(Error::InvalidProperty { .. })
    ));
    let bad = RIG.replace(
        "101,103,\"Source (Parent)\"",
        "101,103,\"Constrained Object\"",
    );
    let doc = syntax::parse(bad.as_bytes(), &Default::default()).unwrap();
    assert!(matches!(
        read(&doc, &Limits::default()),
        Err(Error::AmbiguousLink { .. })
    ));
}

#[test]
fn explicit_type_and_local_axis_alias_take_priority() {
    for header in [r#", """#, r#", "Constraint""#, ""] {
        let rig = RIG
            .replace(
                r#", "Parent-Child" {"#,
                &format!("{header} {{\n        Type: \"Parent-Child\""),
            )
            .replace("AffectTranslationY", "AffectScaleY");
        let doc = syntax::parse(rig.as_bytes(), &Default::default()).unwrap();
        let values = read(&doc, &Limits::default()).unwrap();
        let parent = &values[0];
        assert_eq!(parent.kind, Kind::Parent);
        assert_eq!(parent.weight, 0.5);
        assert_eq!(parent.scale_axes, [false; 3]);
        assert_eq!(
            parent.subtype,
            if header.contains("Constraint") {
                &b"Constraint"[..]
            } else {
                &[][..]
            }
        );
    }
}
