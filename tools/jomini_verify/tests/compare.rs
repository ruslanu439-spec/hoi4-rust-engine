use jomini_verify::{compare, payload};

#[test]
fn shared_subset_preserves_order_repeated_keys_and_structure() {
    let input = r#"
        core=HAB
        core=FRA
        history={ owner=FRA { 1 2 } }
        color=rgb { 100 200 50 }
        date=1936.1.1
        score > 2
    "#;
    let result = compare(input);
    assert!(
        result.agrees(),
        "native={:?}; jomini={:?}",
        result.native,
        result.jomini
    );
    let native = result.native.unwrap();
    assert_eq!(native.fields.len(), 6);
    assert_eq!(native.fields[0].key, "core");
    assert_eq!(native.fields[1].key, "core");
    assert_eq!(native.blocks, 3);
    assert_eq!(native.max_depth, 2);
}

#[test]
fn text_save_header_strips_only_exact_plaintext_signature() {
    let raw = b"HOI4txt\r\nplayer=\"GER\"\ndate=1936.1.1.12\nversion=\"1.20.2.1\"";
    let result = compare(payload(raw, true).unwrap());
    assert!(result.agrees());
    assert_eq!(result.native.unwrap().fields.len(), 3);
    for invalid in [
        b"HOI4bin\n".as_slice(),
        b"HOI4txtx\n".as_slice(),
        b"PK\x03\x04".as_slice(),
    ] {
        assert!(payload(invalid, true).is_err());
    }
}

#[test]
fn malformed_and_unsupported_syntax_are_not_reported_as_equivalence() {
    let result = compare("state={id=1");
    assert!(result.native.is_err());
    assert!(!result.agrees());
    // Native parser recognizes +=; jomini may reject or return another field
    // representation. Its outcome must be kept separate, not coerced.
    let result = compare("counter += 2");
    assert!(result.native.is_ok());
    assert!(!result.agrees());
    assert!(payload(&[0xff], false).is_err());
}

#[test]
#[ignore = "requires original local HOI4 install via HOI4_DIR"]
fn sample_original_state_files() {
    use std::{fs, path::PathBuf};
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let mut paths: Vec<_> = fs::read_dir(root.join("history/states"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "txt"))
        .collect();
    paths.sort();
    let mut matches = 0;
    for path in paths.iter().take(20) {
        let bytes = fs::read(path).unwrap();
        let content = payload(&bytes, false).unwrap();
        let result = compare(content);
        if result.agrees() {
            matches += 1;
        }
        eprintln!(
            "{}: agreement={} native_parse_us={} jomini_parse_us={}",
            path.file_name().unwrap().to_string_lossy(),
            result.agrees(),
            result.native_parse.as_micros(),
            result.jomini_parse.as_micros()
        );
    }
    assert!(matches > 0, "no independently matching original files");
    eprintln!(
        "matched {matches}/{} original state files",
        paths.len().min(20)
    );
}
