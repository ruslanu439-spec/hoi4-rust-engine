use std::{
    fs,
    path::PathBuf,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

#[test]
fn save_observation_and_timeline_use_only_restored_explicit_facts() {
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
        std::env::temp_dir().join(format!("hoi4-save-runtime-{}-{stamp}", std::process::id())),
    );
    fs::create_dir(&f.0).unwrap();
    let input = b"HOI4txt\nplayer=AAA date=1936.1.1.12 countries={AAA={stability=0.6}} states={5={owner=AAA}}";
    let save = f.0.join("text.hoi4");
    fs::write(&save, input).unwrap();
    let script = f.0.join("actions.txt");
    fs::write(&script,"1 AAA if={limit={has_stability>0.5} set_country_flag=verified}\n2 5 if={limit={is_owned_by=AAA} set_state_flag=verified}\n").unwrap();
    let unknown = f.0.join("unknown.txt");
    fs::write(
        &unknown,
        "1 AAA if={limit={has_war=yes} set_country_flag=never}\n",
    )
    .unwrap();
    let cmd = || {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"));
        c.arg("unused-installation");
        c
    };
    let observe = cmd().arg("--save-observe").arg(&save).output().unwrap();
    assert!(
        observe.status.success(),
        "{}",
        String::from_utf8_lossy(&observe.stderr)
    );
    let obs = String::from_utf8_lossy(&observe.stdout);
    assert!(
        obs.contains("Observed save scopes: 1 countries, 1 states"),
        "{obs}"
    );
    let timeline = cmd()
        .arg("--timeline-save")
        .arg(&save)
        .arg(&script)
        .arg("2")
        .output()
        .unwrap();
    assert!(
        timeline.status.success(),
        "{}",
        String::from_utf8_lossy(&timeline.stderr)
    );
    let result = String::from_utf8_lossy(&timeline.stdout);
    assert!(
        result.contains("Hour 2: 2 actions applied, 0 pending"),
        "{result}"
    );
    let rejected = cmd()
        .arg("--timeline-save")
        .arg(&save)
        .arg(&unknown)
        .arg("2")
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert_eq!(fs::read(&save).unwrap(), input);
}
