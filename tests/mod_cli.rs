use std::{
    fs,
    path::PathBuf,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

#[test]
fn explicit_layered_timeline_applies_only_validated_direct_history() {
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
    let f =
        Fixture(std::env::temp_dir().join(format!("hoi4-mod-cli-{}-{stamp}", std::process::id())));
    let write = |rel: &str, data: &str| {
        let p = f.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, data).unwrap();
    };
    write(
        "base/common/country_tags/00.txt",
        "AAA=\"countries/A.txt\" BBB=\"countries/B.txt\"",
    );
    write("base/history/countries/AAA - A.txt", "set_variable={x=4}");
    write(
        "base/history/countries/BBB - B.txt",
        "set_country_flag=preserved",
    );
    write(
        "base/history/states/old1.txt",
        "state={id=1 history={owner=AAA}}",
    );
    write(
        "base/history/states/old2.txt",
        "state={id=2 history={owner=AAA}}",
    );
    write(
        "layer/history/states/new1.txt",
        "state={id=1 history={owner=BBB}}",
    );
    write(
        "layer/descriptor.mod",
        "name=\"fixture\" replace_path=\"history/states\"",
    );
    write("bad.mod", "replace_path=\"../history/states\"");
    write(
        "scenario.txt",
        "1 1 if={limit={is_owned_by=BBB} set_state_flag=verified}\n",
    );
    write("removed.txt", "1 2 set_state_flag=never\n");
    let run = |script: &str, descriptor: &str| {
        Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
            .arg(f.0.join("base"))
            .arg("--timeline-layered")
            .arg(f.0.join(script))
            .arg("1")
            .arg("--layer")
            .arg(f.0.join("layer"))
            .arg(f.0.join(descriptor))
            .output()
            .unwrap()
    };
    let good = run("scenario.txt", "layer/descriptor.mod");
    assert!(
        good.status.success(),
        "{}",
        String::from_utf8_lossy(&good.stderr)
    );
    let out = String::from_utf8_lossy(&good.stdout);
    assert!(
        out.contains("Explicit layered timeline: 2 countries, 1 states"),
        "{out}"
    );
    assert!(
        out.contains("Hour 1: 1 actions applied, 0 pending"),
        "{out}"
    );
    let absent = run("removed.txt", "layer/descriptor.mod");
    assert!(!absent.status.success());
    assert!(String::from_utf8_lossy(&absent.stderr).contains("unknown target 2"));
    let bad = run("scenario.txt", "bad.mod");
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("descriptor"));
    assert!(f.0.join("base/history/states/old2.txt").is_file());
}
