use cirrus_core::format::metadata::{
    Attribute, AttributeType, BoundingBox, HierarchyInfo, Metadata, SourceFingerprint,
};

fn full_metadata() -> Metadata {
    Metadata {
        version: "2.0".to_string(),
        name: "church".to_string(),
        description: String::new(),
        points: 1_234_567,
        projection: String::new(),
        hierarchy: HierarchyInfo { first_chunk_size: 13112, step_size: 5, depth: 9 },
        offset: [500000.0, 4000000.0, 100.0],
        scale: [0.001, 0.001, 0.001],
        spacing: 1.5625,
        bounding_box: BoundingBox {
            min: [500000.0, 4000000.0, 100.0],
            max: [500200.0, 4000200.0, 300.0],
        },
        encoding: "DEFAULT".to_string(),
        attributes: vec![
            Attribute::new("position", AttributeType::Int32, 3),
            Attribute::new("rgb", AttributeType::Uint16, 3),
            Attribute::new("intensity", AttributeType::Uint16, 1),
        ],
        sources: vec![SourceFingerprint {
            path: "C:/data/church.laz".to_string(),
            size: 123_456_789,
            mtime: 1_756_900_000,
        }],
    }
}

#[test]
fn metadata_serde_roundtrip_through_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.json");
    let m = full_metadata();
    m.write(&path).unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("boundingBox"), "keys must be camelCase: {text}");
    assert!(text.contains("firstChunkSize"));
    assert!(text.contains("numElements"));
    assert!(text.contains("int32"));

    let back = Metadata::read(&path).unwrap();
    assert_eq!(back, m);
}

#[test]
fn metadata_omits_empty_sources() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.json");
    let mut m = full_metadata();
    m.sources.clear();
    m.write(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("sources"), "empty sources must be omitted: {text}");
}

#[test]
fn reads_potree_converter_shaped_json() {
    let json = r#"{
      "version": "2.0",
      "name": "church",
      "description": "",
      "points": 1234567,
      "projection": "",
      "hierarchy": { "firstChunkSize": 13112, "stepSize": 5, "depth": 9 },
      "offset": [500000.0, 4000000.0, 100.0],
      "scale": [0.001, 0.001, 0.001],
      "spacing": 1.5625,
      "boundingBox": { "min": [500000.0, 4000000.0, 100.0], "max": [500200.0, 4000200.0, 300.0] },
      "encoding": "DEFAULT",
      "attributes": [
        { "name": "position", "description": "", "size": 12, "numElements": 3, "elementSize": 4, "type": "int32",
          "min": [500000.0, 4000000.0, 100.0], "max": [500200.0, 4000200.0, 300.0], "scale": [1,1,1], "offset": [0,0,0] },
        { "name": "rgb", "description": "", "size": 6, "numElements": 3, "elementSize": 2, "type": "uint16",
          "min": [0,0,0], "max": [65535,65535,65535], "scale": [1,1,1], "offset": [0,0,0], "histogram": [1,2,3] },
        { "name": "intensity", "description": "", "size": 2, "numElements": 1, "elementSize": 2, "type": "uint16",
          "min": [0], "max": [65535], "scale": [1], "offset": [0] }
      ],
      "unknownFutureKey": 42
    }"#;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.json");
    std::fs::write(&path, json).unwrap();

    let m = Metadata::read(&path).unwrap();
    assert_eq!(m.version, "2.0");
    assert_eq!(m.points, 1_234_567);
    assert_eq!(m.hierarchy.first_chunk_size, 13112);
    assert_eq!(m.hierarchy.step_size, 5);
    assert_eq!(m.hierarchy.depth, 9);
    assert_eq!(m.bounding_box.max, [500200.0, 4000200.0, 300.0]);
    assert_eq!(m.attributes.len(), 3);
    assert_eq!(m.attributes[0].attr_type, AttributeType::Int32);
    assert_eq!(m.attributes[0].min, vec![500000.0, 4000000.0, 100.0]);
    assert_eq!(m.attributes[1].histogram, vec![1, 2, 3]);
    assert!(m.sources.is_empty());
}

#[test]
fn reads_json_without_optional_fields() {
    let json = r#"{
      "version": "2.0",
      "points": 10,
      "hierarchy": { "firstChunkSize": 22, "stepSize": 5, "depth": 0 },
      "offset": [0.0, 0.0, 0.0],
      "scale": [0.001, 0.001, 0.001],
      "spacing": 1.0,
      "boundingBox": { "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 1.0] },
      "encoding": "DEFAULT",
      "attributes": [
        { "name": "position", "size": 12, "numElements": 3, "elementSize": 4, "type": "int32" }
      ]
    }"#;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.json");
    std::fs::write(&path, json).unwrap();

    let m = Metadata::read(&path).unwrap();
    assert_eq!(m.name, "");
    assert_eq!(m.description, "");
    assert_eq!(m.projection, "");
    assert!(m.sources.is_empty());
    assert!(m.attributes[0].min.is_empty());
    assert!(m.attributes[0].scale.is_empty());
}

#[test]
fn bad_json_is_a_format_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.json");
    std::fs::write(&path, "{ not json").unwrap();
    let err = Metadata::read(&path).unwrap_err();
    assert!(
        matches!(err, cirrus_core::Error::Format { .. }),
        "expected Error::Format, got {err:?}"
    );
}
