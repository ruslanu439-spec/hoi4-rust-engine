use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    time::{SystemTime, UNIX_EPOCH},
};
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let f = Self(
            std::env::temp_dir().join(format!("hoi4-scenario-cli-{}-{stamp}", std::process::id())),
        );
        fs::create_dir(&f.0).unwrap();
        f.write("common/country_tags/00.txt", "AAA=\"countries/A.txt\"");
        f.write("history/countries/AAA - A.txt", "set_variable={x=0}");
        f.write("history/states/1.txt", "state={id=1 history={owner=AAA}}");
        fs::create_dir_all(f.0.join("common/national_focus")).unwrap();
        f.write(
            "common/on_actions/00.txt",
            r#"on_actions={
          on_daily_AAA={effect={set_country_flag=ready}}
          on_daily_AAA={effect={if={limit={has_country_flag=done} add_to_variable={x=1}}}}
          on_daily_AAA={effect={unknown_effect=yes}}
        }"#,
        );
        f.write("events/test.txt",r#"add_namespace=cli
          country_event={id=cli.1 is_triggered_only=yes option={country_event={id=cli.2 hours=5} country_event={id=cli.3 hours=5}}}
          country_event={id=cli.2 is_triggered_only=yes trigger={has_country_flag=ready}
          immediate={set_country_flag=intermediate} option={set_country_flag=done}}
          country_event={id=cli.3 is_triggered_only=yes trigger={has_country_flag=ready}
          immediate={set_country_flag=intermediate} option={set_country_flag=done unknown_effect=yes}}
        "#);
        f
    }
    fn write(&self, path: &str, source: &str) {
        let p = self.0.join(path);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, source).unwrap();
    }
    fn run(&self, plan: &str) -> Output {
        self.write("plan.txt", plan);
        Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
            .arg(&self.0)
            .arg("--scenario-calendar")
            .arg(self.0.join("plan.txt"))
            .args(["1936.1.1", "gregorian"])
            .output()
            .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn stdout(r: &Output) -> String {
    String::from_utf8_lossy(&r.stdout).into_owned()
}
fn stderr(r: &Output) -> String {
    String::from_utf8_lossy(&r.stderr).into_owned()
}

#[test]
fn finite_scenario_rows_share_world_and_order_equal_hours() {
    let f = Fixture::new();
    let plan = "pulse 0 AAA 0\nevent 0 AAA 0 5 confirmed 0\npulse 1 AAA 5\n";
    let result = f.run(plan);
    assert!(
        result.status.success(),
        "stdout={} stderr={}",
        stdout(&result),
        stderr(&result)
    );
    let out = stdout(&result);
    assert!(out.contains("Scenario line 1 pulse declaration 0"));
    assert!(out.contains("Scenario line 2 event call 0"));
    assert!(out.contains("Scenario line 3 pulse declaration 1"));
    assert!(out.contains(
        "Committed scenario steps: 3; pulses: 2; events: 1; primitive effects: 4; hour: 5"
    ));
    let reversed = f.run("pulse 0 AAA 0\npulse 1 AAA 5\nevent 0 AAA 0 5 confirmed 0\n");
    assert!(!reversed.status.success());
    assert!(stderr(&reversed).contains("scenario stopped at plan line 2"));
    assert!(stdout(&reversed).contains("Committed scenario steps: 1"));
    assert!(!stdout(&reversed).contains("Scenario line 3 event"));
    let failed = f.run("pulse 0 AAA 0\nevent 1 AAA 0 5 confirmed 0\npulse 1 AAA 5\n");
    assert!(!failed.status.success());
    assert!(stderr(&failed).contains("scenario stopped at plan line 2"));
    assert!(stderr(&failed).contains("failed row rolled back"));
    assert!(stdout(&failed).contains(
        "Committed scenario steps: 1; pulses: 1; events: 0; primitive effects: 1; hour: 0"
    ));
}
#[test]
fn malformed_scenario_is_rejected_before_execution() {
    let f = Fixture::new();
    for (plan, diagnostic) in [
        ("pulse 0 AAA 1\npulse 1 AAA 0\n", "plan line 2"),
        (
            "pulse 0 AAA 0\nevent 0 AAA 0 4 confirmed 0\n",
            "plan line 2",
        ),
        (
            "pulse 0 AAA 0\nevent 0 AAA 0 5 confirmed none\n",
            "plan line 2",
        ),
        ("pulse 0 AAA 0\nevent 0 AAA 0 5 inferred 0\n", "plan line 2"),
        ("pulse 0 BBB 0\n", "plan line 1"),
        ("pulse 0 AAA 0\ncountry_flag AAA x no\n", "plan line 2"),
        (
            "pulse 0 AAA 0\nscripted_effect helper a.txt\n",
            "plan line 2",
        ),
    ] {
        let result = f.run(plan);
        assert!(!result.status.success(), "accepted {plan}");
        assert!(stderr(&result).contains(diagnostic), "{}", stderr(&result));
        assert!(!stdout(&result).contains("Committed scenario steps:"));
    }
}
#[test]
#[ignore = "installed stock, explicit synthetic observations and independent chosen occurrences; no auto dispatch"]
fn original_three_pulses_then_selected_den_event() {
    let f = Fixture::new();
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let plan = "dlc \"No Step Back\" no\ndlc \"Gotterdammerung\" no\ncountry_completed_focus AFG AFG_electrification no\ncountry_flag DEN DEN_has_foreign_support_flag yes\npulse 19 USA 0\npulse 41 AUS 0\npulse 42 AFG 0\nevent 30 DEN 0 48 confirmed 0\n";
    f.write("plan.txt", plan);
    let result = Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
        .arg(root)
        .arg("--scenario-calendar")
        .arg(f.0.join("plan.txt"))
        .args(["1936.1.1", "gregorian"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "stdout={} stderr={}",
        stdout(&result),
        stderr(&result)
    );
    let out = stdout(&result);
    println!("{out}");
    assert!(out.contains(
        "Committed scenario steps: 4; pulses: 3; events: 1; primitive effects: 1; hour: 48"
    ));
}

#[test]
fn scenario_scripted_bindings_are_explicit_pulse_only_and_preflighted() {
    let f = Fixture::new();
    f.write(
        "common/on_actions/00.txt",
        "on_actions={on_daily_AAA={effect={helper=yes}}}",
    );
    f.write(
        "common/scripted_effects/selected.txt",
        "helper={if={limit={eligible=yes} set_country_flag=ready}}",
    );
    f.write(
        "common/scripted_triggers/selected.txt",
        "eligible={has_country_flag=seed}",
    );
    let chosen=f.run("scripted_effect helper selected.txt\nscripted_trigger eligible selected.txt\ncountry_flag AAA seed yes\npulse 0 AAA 0\nevent 0 AAA 0 5 confirmed 0\n");
    assert!(
        chosen.status.success(),
        "stdout={} stderr={}",
        stdout(&chosen),
        stderr(&chosen)
    );
    let out = stdout(&chosen);
    assert!(out.contains(
        "Explicit caller pulse-only scripted-effect bindings: 1; scripted-trigger bindings: 1"
    ));
    assert!(out.contains(
        "Committed scenario steps: 2; pulses: 1; events: 1; primitive effects: 3; hour: 5"
    ));
    let missing=f.run("scripted_effect helper selected.txt\nscripted_trigger missing selected.txt\npulse 0 AAA 0\n");
    assert!(!missing.status.success());
    assert!(stderr(&missing).contains("plan line 2"));
    assert!(!stdout(&missing).contains("Committed scenario steps:"));
    let event_only = f.run("country_flag AAA ready yes\nevent 0 AAA 0 5 confirmed 0\n");
    assert!(event_only.status.success(), "{}", stderr(&event_only));
    assert!(stdout(&event_only).contains("Committed scenario steps: 1; pulses: 0; events: 1"));
    let too_many = "pulse 0 AAA 0\n".repeat(4097);
    let overflow = f.run(&too_many);
    assert!(!overflow.status.success());
    assert!(stderr(&overflow).contains("plan line 4097: scenario row count exceeds 4096"));
}
