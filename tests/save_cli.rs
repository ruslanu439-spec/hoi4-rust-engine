use std::{
    fs,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};
#[test]
fn save_scan_cli_exposes_streaming_counts_and_enforces_a_budget() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let p = std::env::temp_dir().join(format!(
        "hoi4-save-scan-{}-{stamp}.hoi4",
        std::process::id()
    ));
    let payload = b"HOI4txt\nplayer=AAA\ndate=1936.1.1.12\ncountries={AAA={a=1}}\n";
    fs::write(&p, payload).unwrap();
    let scan = |budget: usize| {
        Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
            .arg("unused-installation")
            .arg("--save-scan")
            .arg(&p)
            .arg(budget.to_string())
            .output()
            .unwrap()
    };
    let valid = scan(payload.len());
    let invalid = scan(payload.len() - 1);
    fs::remove_file(p).unwrap();
    assert!(
        valid.status.success(),
        "{}",
        String::from_utf8_lossy(&valid.stderr)
    );
    let out = String::from_utf8_lossy(&valid.stdout);
    assert!(out.contains(&format!("Bytes: {}", payload.len())), "{out}");
    assert!(out.contains("Entries: 5"), "{out}");
    assert!(out.contains("Maximum depth: 2"), "{out}");
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("read limit"));
}
