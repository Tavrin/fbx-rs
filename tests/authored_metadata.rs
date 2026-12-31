//! Generated FBX records. No authoring tool or external asset is required.
use fbx_rs::{load_detailed, load_with_limits, Error, Limit, Limits, LoadOptions};

struct Record(&'static [u8], Vec<Vec<u8>>, Vec<Record>);

fn records(dst: &mut Vec<u8>, width: usize, list: &[Record]) {
    for Record(name, props, children) in list {
        let header = dst.len();
        dst.resize(header + 3 * width, 0);
        dst.push(name.len() as u8);
        dst.extend_from_slice(name);
        let start = dst.len();
        for p in props {
            dst.extend_from_slice(p);
        }
        let bytes = dst.len() - start;
        if !children.is_empty() {
            records(dst, width, children);
        }
        for (i, n) in [dst.len(), props.len(), bytes].into_iter().enumerate() {
            let at = header + width * i;
            dst[at..at + width].copy_from_slice(&(n as u64).to_le_bytes()[..width]);
        }
    }
    dst.resize(dst.len() + 3 * width + 1, 0);
}

fn data(tag: u8, value: &[u8]) -> Vec<u8> {
    let mut field = vec![tag];
    field.extend((value.len() as u32).to_le_bytes());
    field.extend_from_slice(value);
    field
}

fn text(value: &[u8]) -> Vec<u8> {
    data(b'S', value)
}

fn property(name: &[u8], ty: &[u8], value: Vec<u8>, children: Vec<Record>) -> Record {
    Record(
        b"P",
        vec![text(name), text(ty), text(b""), text(b"U"), value],
        children,
    )
}

fn binary(fields: Vec<Vec<u8>>) -> Record {
    Record(b"BinaryData", fields, vec![])
}

fn blob(name: &[u8], size: i32, children: Vec<Record>) -> Record {
    let mut count = vec![b'I'];
    count.extend(size.to_le_bytes());
    property(name, b"Blob", count, children)
}

fn fixture(version: u32, props: Vec<Record>) -> Vec<u8> {
    let mut dst = b"Kaydara FBX Binary  \0\x1a\0".to_vec();
    dst.extend(version.to_le_bytes());
    let mut id = vec![b'L'];
    id.extend(17i64.to_le_bytes());
    let material = Record(
        b"Material",
        vec![id, text(b"Glass\0\x01Material"), text(b"")],
        vec![
            Record(b"ShadingModel", vec![text(b"phong")], vec![]),
            Record(b"Properties70", vec![], props),
        ],
    );
    records(
        &mut dst,
        if version < 7500 { 4 } else { 8 },
        &[
            Record(b"Objects", vec![], vec![material]),
            Record(b"Connections", vec![], vec![]),
        ],
    );
    dst
}

#[test]
fn single_part_blobs_and_utf8_values_survive_both_loaders() {
    let options = LoadOptions::default();
    let limits = Limits::default();
    let area = "3.5 m²".as_bytes();
    let qualified = b"Camera A\0\x01Video";
    let payload = [0, 0xff, 0x80, 0, 42];
    for version in [7400, 7700] {
        let bytes = fixture(
            version,
            vec![
                blob(b"Payload", 5, vec![binary(vec![data(b'R', &payload)])]),
                property(b"Area", b"KString", text(area), vec![]),
                property(b"FullName", b"KString", text(qualified), vec![]),
                blob(b"Other", 2, vec![binary(vec![data(b'R', b"ab")])]),
            ],
        );
        let scene = load_detailed(&bytes, &options, &limits).unwrap();
        assert_eq!(scene, load_with_limits(&bytes, &options, &limits).unwrap());
        let key = fbx_rs::cache::CacheKey::new(b"binary", &options, &limits).unwrap();
        let mut sidecar = Vec::new();
        scene.write_cache(&key, &mut sidecar).unwrap();
        let restored = fbx_rs::cache::read(&sidecar, &key, &limits).unwrap();
        assert_eq!(restored, scene);
        drop(bytes);
        let material = &scene.materials()[0];
        let blob = material.source_property(b"Payload").unwrap();
        assert_eq!(blob.value_blob, payload);
        assert!(blob.value_str.is_empty());
        assert_eq!(blob.value_int, 5);
        assert_eq!(blob.value_real, [5., 0., 0., 0.]);
        assert_eq!(blob.flags, 0x4000000 | 0x1000000 | 0x100000 | 2);
        for (name, value) in [
            (b"Payload".as_slice(), payload.as_slice()),
            (b"Other", b"ab"),
            (b"Area", area),
            (b"FullName", qualified),
        ] {
            let source = material.source_property(name).unwrap();
            let evaluated = scene.evaluate_property(None, 17, name, 0.).unwrap();
            assert_eq!(source.value_blob, value);
            assert_eq!(evaluated.value_blob, value);
            assert_eq!(source.value_str, evaluated.value_str);
            if name == b"Area" || name == b"FullName" {
                assert_eq!(source.value_str, value);
            }
        }
    }
}

fn rejected(property: Record, expected: &str) {
    let input = fixture(7700, vec![property]);
    let options = LoadOptions::default();
    let limits = Limits::default();
    let error = load_detailed(&input, &options, &limits).unwrap_err();
    assert_eq!(error, Error::Convert(format!("properties: {expected}")));
    assert_eq!(
        error,
        load_with_limits(&input, &options, &limits).unwrap_err()
    );
}

#[test]
fn ambiguous_payloads_malformed_names_and_invalid_identifiers_are_rejected() {
    let raw = || data(b'R', b"ab");
    let child = || binary(vec![raw()]);
    for (count, children) in [
        (1, vec![child()]),
        (3, vec![child()]),
        (-1, vec![child()]),
        (2, vec![]),
        (2, vec![binary(vec![text(b"ab")])]),
        (4, vec![binary(vec![raw(), raw()])]),
        (4, vec![child(), child()]),
        (2, vec![Record(b"BinaryData", vec![raw()], vec![child()])]),
    ] {
        rejected(blob(b"Payload", count, children), "UnsupportedBlob");
    }
    for value in [
        b"a\0b".as_slice(),
        b"\xff\0b",
        b"\xff\0\x01Class",
        b"\0\x01Class",
        b"a\0\x01",
        b"a\0\x01b\0\x01c",
    ] {
        rejected(
            property(b"Name", b"KString", text(value), vec![]),
            "UnsupportedString",
        );
    }
    for record in [
        property(b"Na\xffme", b"KString", text(b"path"), vec![]),
        property("Área".as_bytes(), b"String", text(b"path"), vec![]),
        property(b"Name", b"KStr\xffing", text(b"path"), vec![]),
        property(b"Name", b"String", text(b"a\0\x01Class"), vec![]),
    ] {
        rejected(record, "UnsupportedString");
    }
}

#[test]
fn path_values_keep_raw_bytes_and_offer_text_only_for_utf8() {
    let options = LoadOptions::default();
    let limits = Limits::default();
    let paths = [
        (
            b"Path".as_slice(),
            b"String".as_slice(),
            b"maps/\xc9toile.png".as_slice(),
        ),
        (b"DocumentUrl", b"KString", b"C:/dir/\xff/scene.fbx"),
        (b"SrcDocumentUrl", b"KString", "Étage/정원.fbx".as_bytes()),
        (b"Original|FileName", b"String", b""),
        (b"Tail", b"KString", b"models/\xf0\x9f"),
        (b"Byte", b"KString", b"\xff"),
    ];
    let mut ascii = b"; FBX 7.4.0 project file\nObjects: {\n Material: 17, \"Material::Glass\", \"\" {\n Properties70: {\n".to_vec();
    for (name, ty, path) in paths {
        ascii.extend(b"P: \"");
        ascii.extend(name);
        ascii.extend(b"\", \"");
        ascii.extend(ty);
        ascii.extend(b"\", \"\", \"U\", \"");
        ascii.extend(path);
        ascii.extend(b"\"\n");
    }
    ascii.extend(b"}\n}\n}\nConnections: { }\n");
    let binary = |version| {
        fixture(
            version,
            paths
                .iter()
                .map(|&(name, ty, path)| property(name, ty, text(path), vec![]))
                .collect(),
        )
    };
    for bytes in [ascii, binary(7400), binary(7700)] {
        let scene = load_detailed(&bytes, &options, &limits).unwrap();
        assert_eq!(scene, load_with_limits(&bytes, &options, &limits).unwrap());
        assert_eq!(scene, fbx_rs::load(&bytes, &options).unwrap());
        let key = fbx_rs::cache::CacheKey::new(b"legacy-path", &options, &limits).unwrap();
        let mut sidecar = Vec::new();
        scene.write_cache(&key, &mut sidecar).unwrap();
        drop(bytes);
        let restored = fbx_rs::cache::read(&sidecar, &key, &limits).unwrap();
        assert_eq!(restored, scene);
        for (name, _, path) in paths {
            let source = scene.materials()[0].source_property(name).unwrap();
            let evaluated = scene.evaluate_property(None, 17, name, 0.).unwrap();
            let expected = std::str::from_utf8(path).unwrap_or_default().as_bytes();
            assert_eq!(source.value_str, expected);
            assert_eq!(source.value_blob, path);
            assert_eq!(evaluated.value_str, expected);
            assert_eq!(evaluated.value_blob, path);
            assert_ne!(source.flags & 0x2000000, 0);
        }
    }
}

#[test]
fn raw_text_still_obeys_string_length_limits() {
    let bytes = fixture(
        7400,
        vec![property(b"Path", b"KString", text(&[0xff; 512]), vec![])],
    );
    let limits = Limits {
        max_string_length: 511,
        ..Limits::default()
    };
    for load in [load_detailed, load_with_limits] {
        assert_eq!(
            load(&bytes, &LoadOptions::default(), &limits).unwrap_err(),
            Error::LimitExceeded(Limit::StringLength)
        );
    }
}

#[test]
fn binary_payload_keeps_the_string_and_allocation_limits() {
    let bytes = fixture(
        7400,
        vec![blob(
            b"Payload",
            65536,
            vec![binary(vec![data(b'R', &[0; 65536])])],
        )],
    );
    for (limits, expected) in [
        (
            Limits {
                max_string_length: 65535,
                ..Limits::default()
            },
            Limit::StringLength,
        ),
        (
            Limits {
                max_allocation: 65535,
                ..Limits::default()
            },
            Limit::Allocation,
        ),
    ] {
        let options = LoadOptions::default();
        for load in [load_detailed, load_with_limits] {
            assert_eq!(
                load(&bytes, &options, &limits).unwrap_err(),
                Error::LimitExceeded(expected)
            );
        }
    }
}
