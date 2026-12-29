use std::{
    fs,
    path::PathBuf,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

#[test]
fn explicit_pulse_cli_catalog_and_repeat_are_bounded() {
    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let f = Fixture(
        std::env::temp_dir().join(format!("hoi4-pulse-cli-{}-{stamp}", std::process::id())),
    );
    let write = |rel: &str, data: &str| {
        let p = f.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, data).unwrap();
    };
    write("common/country_tags/00.txt", "AAA=\"countries/A.txt\"");
    write("history/countries/AAA - A.txt", "set_variable={x=0}");
    write("history/states/01.txt", "state={id=1 history={owner=AAA}}");
    write(
        "common/on_actions/00.txt",
        "on_actions={on_daily_AAA={effect={add_to_variable={x=1}}} on_daily_AAA={effect={unknown_effect=yes}} on_daily_AAA={effect={set_country_flag=observed}} on_daily_AAA={effect={if={limit={date>1936.1.1} add_to_variable={x=1}}}}}",
    );
    let cmd = || {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"));
        c.arg(&f.0);
        c
    };
    let list = cmd().arg("--pulse-catalog").output().unwrap();
    assert!(
        list.status.success(),
        "{}",
        String::from_utf8_lossy(&list.stderr)
    );
    assert!(String::from_utf8_lossy(&list.stdout).contains("Pulse declarations: 4"));
    let dated = cmd()
        .args([
            "--pulse-run-calendar",
            "3",
            "AAA",
            "1936.1.1",
            "gregorian",
            "0",
            "24",
            "48",
        ])
        .output()
        .unwrap();
    assert!(
        dated.status.success(),
        "{}",
        String::from_utf8_lossy(&dated.stderr)
    );
    assert!(
        String::from_utf8_lossy(&dated.stdout)
            .contains("Committed pulses: 3; primitive effects: 2; hour: 48")
    );
    let run = cmd()
        .args(["--pulse-run", "0", "AAA", "24", "24", "72"])
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(
        String::from_utf8_lossy(&run.stdout)
            .contains("Committed pulses: 3; primitive effects: 3; hour: 72")
    );
    let stop = cmd()
        .args(["--pulse-run", "1", "AAA", "24", "24", "72"])
        .output()
        .unwrap();
    assert!(!stop.status.success());
    assert!(String::from_utf8_lossy(&stop.stderr).contains("Halted"));
    write(
        "sample.hoi4",
        "HOI4txt\ncountries={AAA={stability=0.6}} states={1={owner=AAA}}",
    );
    let saved = cmd()
        .arg("--pulse-run-save")
        .arg(f.0.join("sample.hoi4"))
        .args(["2", "AAA", "24", "24", "72"])
        .output()
        .unwrap();
    assert!(
        saved.status.success(),
        "{}",
        String::from_utf8_lossy(&saved.stderr)
    );
    let output = String::from_utf8_lossy(&saved.stdout);
    assert!(
        output.contains("Partial observed save world: 1 countries, 1 states"),
        "{output}"
    );
    assert!(
        output.contains("Committed pulses: 3; primitive effects: 3; hour: 72"),
        "{output}"
    );
}
