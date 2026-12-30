use fbx_rs::{cache::CacheKey, load, load_detailed, load_with_limits, Error, Limits, LoadOptions};

fn check_version(bytes: &[u8], version: u32) {
    let options = LoadOptions::default();
    let limits = Limits::default();
    assert_eq!(
        load_detailed(bytes, &options, &limits).err(),
        Some(Error::UnsupportedVersion { version })
    );
    let old = load(bytes, &options).err();
    assert_eq!(old, load_with_limits(bytes, &options, &limits).err());
    assert_eq!(
        old,
        Some(Error::Parse(format!(
            "syntax: UnsupportedVersion {{ v: {version} }}"
        )))
    );
}

#[test]
fn ascii_declaration_and_comment_precedence() {
    check_version(b"FBXHeaderExtension: { FBXVersion: 7000\n}\n", 7000);
    check_version(
        b"; FBX 5.7.0 project file\nFBXHeaderExtension: { FBXVersion: 7500\n}\n",
        5700,
    );
}

#[test]
fn both_binary_byte_orders_and_legacy_document_version() {
    for version in [7000u32, 7099, 7701] {
        for big_endian in [false, true] {
            let mut bytes = b"Kaydara FBX Binary  \x00\x1a".to_vec();
            bytes.push(u8::from(big_endian));
            bytes.extend(if big_endian {
                version.to_be_bytes()
            } else {
                version.to_le_bytes()
            });
            check_version(&bytes, version);
        }
    }

    let mut legacy = include_bytes!("fixtures/legacy-v5-binary.fbx").to_vec();
    let at = legacy
        .windows(8)
        .position(|w| w == 5800i64.to_le_bytes())
        .unwrap();
    legacy[at..at + 8].copy_from_slice(&5700i64.to_le_bytes());
    check_version(&legacy, 5700);
}

#[test]
fn unrelated_failures_do_not_trigger_fallback() {
    let bytes = b"FBXHeaderExtension: { FBXVersion: 7000\n}\n";
    let options = LoadOptions::default();
    let limits = Limits {
        max_input_bytes: 1,
        ..Limits::default()
    };
    let other = LoadOptions {
        target_unit_meters: 2.0,
        ..LoadOptions::default()
    };
    assert_eq!(
        load_detailed(bytes, &other, &limits).err(),
        Some(Error::UnsupportedOptions("target_unit_meters"))
    );
    assert_eq!(
        load_detailed(bytes, &options, &limits).err(),
        Some(Error::InputTooLarge {
            size: bytes.len(),
            limit: 1
        })
    );
    let short = b"Kaydara FBX Binary  \x00\x1a\x00\x02";
    let failure = load_detailed(short, &options, &Limits::default()).err();
    assert!(matches!(failure, Some(Error::Parse(_))));
    assert_eq!(failure, load(short, &options).err());
}

#[test]
fn successful_scenes_retain_order_skin_blends_and_animation() {
    let options = LoadOptions::default();
    let limits = Limits::default();
    for (bytes, version) in [
        (
            include_bytes!("fixtures/legacy-v5-binary.fbx").as_slice(),
            5800,
        ),
        (
            include_bytes!("fixtures/legacy-deform.fbx").as_slice(),
            6100,
        ),
        (include_bytes!("fixtures/legacy-take.fbx").as_slice(), 6100),
        (
            include_bytes!("fixtures/pbr-materials.fbx").as_slice(),
            7400,
        ),
    ] {
        let old = load_with_limits(bytes, &options, &limits).unwrap();
        let detailed = load_detailed(bytes, &options, &limits).unwrap();
        assert_eq!(detailed.settings().version(), version);
        assert_eq!(old, detailed);
        // Compare every serialized stream, including its order, with the same test key.
        let key = CacheKey::new(b"diagnostic-parity", &options, &limits).unwrap();
        let (mut a, mut b) = (Vec::new(), Vec::new());
        old.write_cache(&key, &mut a).unwrap();
        detailed.write_cache(&key, &mut b).unwrap();
        assert_eq!(a, b);
    }
}

#[test]
fn syntax_limits_and_unsupported_objects_remain_distinct() {
    let options = LoadOptions::default();
    let limits = Limits {
        max_nodes: 0,
        ..Limits::default()
    };
    let raw = include_str!("fixtures/legacy-take.fbx");
    assert_eq!(
        load_detailed(raw.as_bytes(), &options, &limits).err(),
        Some(Error::LimitExceeded(fbx_rs::Limit::Nodes))
    );
    let input = raw.replace(
        "Material: ",
        "Constraint: \"Constraint::Unused\", \"Parent-Child\" { }\n Material: ",
    );
    let scene = load_detailed(input.as_bytes(), &options, &Limits::default()).unwrap();
    assert_eq!(scene.unsupported().len(), 1);
    let binding = &scene.animation_layers()[0].bindings[0];
    assert_eq!(
        scene
            .evaluate_binding(Some(0), binding, 0.25)
            .unwrap()
            .components,
        [2.5, 2.0, 3.0, 0.0]
    );
}

#[test]
fn ascii_layouts_keep_complete_legacy_and_modern_scenes() {
    let options = LoadOptions::default();
    let limits = Limits::default();
    for input in [
        include_str!("fixtures/legacy-root.fbx"),
        include_str!("fixtures/legacy-take.fbx"),
        include_str!("fixtures/allocation-rich.fbx"),
    ] {
        let baseline = load(input.as_bytes(), &options).unwrap();
        assert!(!baseline.meshes().is_empty());
        // A byte-order mark and the comment-only first line must not
        // swallow the following records on a carriage-return export.
        let alternate = input
            .replace("\" {", "\" ; child block\n {")
            .replace("{ a:", "{ a \t:")
            .replace("Key: 0,0,L,", "Key:\n 0,0,L\n ,");
        for newline in ["\n", "\r\n", "\r"] {
            for source in [input, alternate.as_str()] {
                let text = format!("\u{feff}{}", source.replace('\n', newline));
                let bytes = text.as_bytes();
                assert_eq!(load_detailed(bytes, &options, &limits).unwrap(), baseline);
                assert_eq!(
                    load_with_limits(bytes, &options, &limits).unwrap(),
                    baseline
                );
            }
        }
    }
}

#[test]
fn only_a_document_header_selects_the_ascii_reader() {
    let options = LoadOptions::default();
    let limits = Limits::default();
    let nested = "Metadata: { FBXHeaderExtension: { FBXVersion: 7000 } }";
    let header = "FBXHeaderExtension: { FBXVersion: 7400 }";
    for input in [format!("{header}\r{nested}"), format!("{nested}\r{header}")] {
        let scene = load_detailed(input.as_bytes(), &options, &limits).unwrap();
        assert_eq!(scene.settings().version(), 7400);
        assert_eq!(load(input.as_bytes(), &options).unwrap(), scene);
    }
    let missing = load_detailed(nested.as_bytes(), &options, &limits).unwrap_err();
    assert!(matches!(missing, Error::Parse(_)));
    assert_eq!(load(nested.as_bytes(), &options).unwrap_err(), missing);
    check_version(
        b"\xef\xbb\xbf; editor metadata\rFBXHeaderExtension: { FBXVersion: 7000 }",
        7000,
    );
}

#[test]
fn binary_exports_preserve_the_same_scene_under_both_loaders() {
    let options = LoadOptions::default();
    let limits = Limits::default();
    for input in [
        include_bytes!("fixtures/legacy-le.fbx").as_slice(),
        include_bytes!("fixtures/legacy-be.fbx").as_slice(),
        include_bytes!("fixtures/allocation-rich-binary.fbx").as_slice(),
    ] {
        let scene = load_detailed(input, &options, &limits).unwrap();
        assert!(!scene.settings().is_ascii());
        assert!(!scene.meshes().is_empty());
        assert_eq!(load(input, &options).unwrap(), scene);
    }
}

#[test]
fn legacy_blender_creator_survives_all_record_terminators() {
    let source = "; FBX 6.1.0 project file\n; Created by Blender FBX Exporter\nFBXHeaderExtension: {\nFBXVersion: 6100\n}\nCreator: \"Blender version 2.79 (sub 0)\"\nObjects: { }\nConnections: { }\n";
    let options = LoadOptions::default();
    let scene = load(source.as_bytes(), &options).unwrap();
    assert_eq!(scene.settings().creator(), "Blender version 2.79 (sub 0)");
    for newline in ["\r", "\r\n"] {
        let bytes = source.replace('\n', newline);
        assert_eq!(
            load_detailed(bytes.as_bytes(), &options, &Limits::default()).unwrap(),
            scene
        );
    }
}
