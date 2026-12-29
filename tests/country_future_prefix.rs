use hoi4_data_engine::{
    country::{CountryDataset, read_country_snapshot, read_country_snapshot_with_future_prefix},
    history::Date,
};

const MARKER: &str = "<incomplete_future_suffix>";

#[test]
fn only_strict_prefix_enters_snapshot_and_warning_is_explicit() {
    let prefix = "capital=7\n1936.1.1={set_country_flag=prefix}\n";
    let source = format!(
        "{prefix}1939.1.1 = {{\n\tcapital=99\n\tset_country_flag=future\n\tif={{limit={{always=yes}} add_ideas=x}}\n"
    );
    let date = Date(1936, 1, 1);
    assert!(
        read_country_snapshot(&source, date).is_err(),
        "strict API unchanged"
    );
    let mut recovered = read_country_snapshot_with_future_prefix(&source, date).unwrap();
    let diagnostic = recovered.deferred_future_suffix.take().unwrap();
    assert_eq!(diagnostic.date, Date(1939, 1, 1));
    assert_eq!(diagnostic.line, 3);
    assert_eq!(diagnostic.byte_offset, prefix.len());
    assert!(diagnostic.strict_error.contains("unterminated block"));
    assert_eq!(recovered.deferred.remove(MARKER), Some(1));
    assert_eq!(recovered, read_country_snapshot(prefix, date).unwrap());
    for target in [Date(1939, 1, 1), Date(1940, 1, 1)] {
        assert!(read_country_snapshot_with_future_prefix(&source, target).is_err());
    }
}

#[test]
fn valid_country_text_is_not_reclassified_as_partial() {
    let source = "capital=7\n1939.1.1 = {capital=8}\n";
    let date = Date(1936, 1, 1);
    assert_eq!(
        read_country_snapshot_with_future_prefix(source, date).unwrap(),
        read_country_snapshot(source, date).unwrap()
    );
    assert!(
        read_country_snapshot_with_future_prefix(source, date)
            .unwrap()
            .deferred_future_suffix
            .is_none()
    );
}

#[test]
fn rejects_ambiguous_relevant_or_non_eof_faults() {
    let date = Date(1936, 1, 1);
    let sources = [
        "capital=7\n1936.1.1={\n\tcapital=99",
        "capital=7\n1939.1.1={\n\tif={\n\t\tcapital=99", // more than one missing brace
        "capital=7\n1939.1.1={\n\tname=\"unclosed",
        "capital=7\n1939.1.1={\n\tcapital =",
        "capital=7\n1939.1.1={\n\tcapital=1\n\t=2",
        "capital=7\n}\n1939.1.1={\n\tcapital=1",
        "capital=\n1939.1.1={\n\tcapital=1",
        "capital=7\nstray\n1939.1.1={\n\tcapital=1",
        "capital=7\nif={\n1939.1.1={\n\tcapital=1\n}",
        "capital=7\n1939.1.1={\n\t1940.1.1={capital=9}",
        "capital=7\n1939.1.1={\ncapital=9",
        "capital=7\n1939.1.1={capital=9",
        "capital=7\n\"1939.1.1\"={\n\tcapital=9",
        "capital=7\n1939.2.31={\n\tcapital=9",
        "capital=7\n+1939.1.1={\n\tcapital=9",
        "1939.1.1={\n\tcapital=9", // no observed prefix
        "capital=7\n1939.1.1={\n\tif={\n\t\tcapital=9\n}\n1940.1.1={capital=10}",
    ];
    for source in sources {
        assert!(
            read_country_snapshot(source, date).is_err(),
            "fixture should be malformed: {source:?}"
        );
        assert!(
            read_country_snapshot_with_future_prefix(source, date).is_err(),
            "unsafe recovery: {source:?}"
        );
    }
}

#[test]
fn crlf_comments_quotes_and_braces_are_not_mistaken_for_header() {
    let prefix = "capital=7\r\nset_country_flag=\"date 1939.1.1 = { # text\"\r\n# 1940.1.1 = {\r\n";
    let source = format!("{prefix}1939.1.1 = {{ # future\r\n\tif={{limit={{always=yes}}}}\r\n");
    let date = Date(1936, 1, 1);
    let mut result = read_country_snapshot_with_future_prefix(&source, date).unwrap();
    assert_eq!(result.deferred_future_suffix.take().unwrap().line, 4);
    assert_eq!(result.deferred.remove(MARKER), Some(1));
    assert_eq!(result, read_country_snapshot(prefix, date).unwrap());
}

#[test]
#[ignore = "requires local original HOI4 installation via HOI4_DIR"]
fn norway_1936_exact_prefix_and_diagnostic() {
    use std::{fs, path::PathBuf};
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let filename = root.join("history/countries/NOR - Norway.txt");
    let bytes = fs::read(&filename).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    let date = Date(1936, 1, 1);
    assert_eq!(
        read_country_snapshot(&text, date).unwrap_err(),
        "line 422: unterminated block"
    );
    let prefix: String = text.split_inclusive('\n').take(421).collect();
    assert!(text[prefix.len()..].starts_with("1939.1.1 = {"));
    let mut recovered = read_country_snapshot_with_future_prefix(&text, date).unwrap();
    let diagnostic = recovered.deferred_future_suffix.take().unwrap();
    assert_eq!(diagnostic.date, Date(1939, 1, 1));
    assert_eq!(diagnostic.line, 422);
    assert_eq!(diagnostic.byte_offset, prefix.len());
    assert_eq!(recovered.deferred.remove(MARKER), Some(1));
    assert_eq!(recovered, read_country_snapshot(&prefix, date).unwrap());
    assert!(read_country_snapshot_with_future_prefix(&text, Date(1939, 1, 1)).is_err());
    let dataset = CountryDataset::load(&root, date).unwrap();
    assert_eq!(dataset.files, 364);
    assert_eq!(dataset.snapshots.len(), 364);
    assert!(dataset.snapshots["NOR"].deferred_future_suffix.is_some());
    assert_eq!(dataset.deferred.get(MARKER), Some(&1));
    assert!(
        dataset
            .errors
            .iter()
            .any(|e| e.contains("NOR - Norway.txt")
                && e.contains("deferred incomplete future suffix"))
    );
    assert_eq!(fs::read(filename).unwrap(), bytes);
}
