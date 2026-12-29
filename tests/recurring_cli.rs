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
            std::env::temp_dir().join(format!("hoi4-recurring-cli-{}-{stamp}", std::process::id())),
        );
        fs::create_dir(&f.0).unwrap();
        f.write("common/country_tags/a.txt", "AAA=\"countries/A.txt\"");
        f.write("history/countries/AAA - A.txt", "set_variable={x=0}");
        f.write("history/states/1.txt", "state={id=1 history={owner=AAA}}");
        fs::create_dir_all(f.0.join("common/national_focus")).unwrap();
        f.write("events/a.txt","add_namespace=cli country_event={id=cli.1 is_triggered_only=yes option={country_event={id=cli.2 hours=5} country_event={id=cli.3 hours=5}}} country_event={id=cli.2 is_triggered_only=yes trigger={has_country_flag=ready} option={set_country_flag=done}} country_event={id=cli.3 is_triggered_only=yes immediate={set_country_flag=prefix} option={unknown_effect=yes}}");
        f.write("common/on_actions/a.txt","on_actions={on_daily_AAA={effect={set_country_flag=ready}} on_daily_AAA={effect={if={limit={has_country_flag=done} add_to_variable={x=1}}}} on_monthly_AAA={effect={set_country_flag=monthly}}}");
        f
    }
    fn write(&self, path: &str, text: &str) {
        let p = self.0.join(path);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
    fn run(&self, plan: &str) -> Output {
        self.write("plan.txt", plan);
        Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
            .arg(&self.0)
            .arg("--recurring-scenario-calendar")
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
fn out(r: &Output) -> String {
    String::from_utf8_lossy(&r.stdout).into_owned()
}
fn err(r: &Output) -> String {
    String::from_utf8_lossy(&r.stderr).into_owned()
}
#[test]
fn recurring_rows_merge_by_due_hour_then_full_caller_ordinal() {
    let f = Fixture::new();
    let plan =
        "event 0 AAA 0 5 confirmed 0\npulse_series 0 AAA 0 5 10\npulse_series 1 AAA 5 5 10\n";
    let r = f.run(plan);
    assert!(r.status.success(), "stdout={} stderr={}", out(&r), err(&r));
    let text = out(&r);
    let positions = [
        "Recurring line 2 pulse declaration 0 hour 0",
        "Recurring line 1 event call 0",
        "Recurring line 2 pulse declaration 0 hour 5",
        "Recurring line 3 pulse declaration 1 hour 5",
        "Recurring line 2 pulse declaration 0 hour 10",
        "Recurring line 3 pulse declaration 1 hour 10",
    ]
    .map(|s| text.find(s).unwrap());
    assert!(positions.windows(2).all(|p| p[0] < p[1]), "{text}");
    assert!(text.contains(
        "Committed recurring occurrences: 6; pulses: 5; events: 1; primitive effects: 6; hour: 10"
    ));
    let reversed = f
        .run("pulse_series 1 AAA 5 5 10\nevent 0 AAA 0 5 confirmed 0\npulse_series 0 AAA 0 5 10\n");
    assert!(!reversed.status.success());
    assert!(err(&reversed).contains("recurring scenario stopped at plan line 1"));
    assert!(out(&reversed).contains("Committed recurring occurrences: 1"));
    let failed = f.run(
        "country_flag AAA prefix no\npulse_series 0 AAA 0 5 10\nevent 1 AAA 0 5 confirmed 0\n",
    );
    assert!(!failed.status.success());
    assert!(err(&failed).contains("recurring scenario stopped at plan line 3"));
    assert!(out(&failed).contains("Committed recurring occurrences: 2"));
    assert!(out(&failed).contains(
        "Caller observation country_flag AAA prefix: supplied=false; resulting=Some(false)"
    ));
}
#[test]
fn recurring_stdout_and_input_bounds_and_exact_sources() {
    let f = Fixture::new();
    let r = f.run("pulse_series 0 AAA 0 1 129\n");
    assert!(r.status.success(), "{}", err(&r));
    let text = out(&r);
    assert!(text.contains("Detailed receipts: shown 128; omitted 2"));
    assert!(text.contains("Committed recurring occurrences: 130"));
    assert_eq!(
        text.lines()
            .filter(|l| l.starts_with("Recurring line "))
            .count(),
        128
    );
    for (plan, diag) in [
        (
            "pulse_series 0 AAA 0 1 1000000\n",
            "total occurrences exceed 1000000",
        ),
        (
            "pulse_series 0 AAA 1 0 2\n",
            "zero interval requires equal first/last",
        ),
        ("pulse_series 2 AAA 0 1 10\n", "UnverifiedRecurrence"),
        ("event 0 AAA 0 4 confirmed 0\n", "plan line 1"),
        (
            "pulse_series 0 AAA 0 1 1\ncountry_flag AAA x no\n",
            "plan line 2",
        ),
        ("event 0 AAA 0 5 inferred 0\n", "plan line 1"),
    ] {
        let r = f.run(plan);
        assert!(!r.status.success(), "accepted {plan}");
        assert!(err(&r).contains(diag), "expected {diag}, got {}", err(&r));
        assert!(!out(&r).contains("Committed recurring occurrences:"));
    }
}
#[test]
#[ignore = "original installed data; synthetic GER surrender and DEN flag, independent explicit selected occurrences"]
fn original_ger_repeat_and_den_event_tie() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let f = Fixture::new();
    let plan = "country_surrender GER 0.31\ncountry_flag GER achievement_steiner_reached_surrender no\ncountry_flag DEN DEN_has_foreign_support_flag yes\nevent 30 DEN 0 48 confirmed 0\npulse_series 3 GER 0 24 48\n";
    f.write("plan.txt", plan);
    let r = Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
        .arg(root)
        .arg("--recurring-scenario-calendar")
        .arg(f.0.join("plan.txt"))
        .args(["1941.6.22", "gregorian"])
        .output()
        .unwrap();
    assert!(r.status.success(), "stdout={} stderr={}", out(&r), err(&r));
    let text = out(&r);
    println!("{text}");
    assert!(text.contains(
        "Committed recurring occurrences: 4; pulses: 3; events: 1; primitive effects: 2; hour: 48"
    ));
    assert!(
        text.find("Recurring line 4 event call 30").unwrap()
            < text
                .find("Recurring line 5 pulse declaration 3 hour 48")
                .unwrap()
    );
    assert!(text.contains("Caller observation country_flag DEN DEN_has_foreign_support_flag: supplied=true; resulting=Some(false)"));
}

#[test]
fn recurring_uses_explicit_pulse_script_bindings_and_combined_cap() {
    let f = Fixture::new();
    f.write(
        "common/on_actions/a.txt",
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
    let r=f.run("scripted_effect helper selected.txt\nscripted_trigger eligible selected.txt\ncountry_flag AAA seed yes\nevent 0 AAA 0 5 confirmed 0\npulse_series 0 AAA 0 5 10\n");
    assert!(r.status.success(), "stdout={} stderr={}", out(&r), err(&r));
    assert!(out(&r).contains(
        "Explicit caller pulse-only scripted-effect bindings: 1; scripted-trigger bindings: 1"
    ));
    assert!(out(&r).contains(
        "Committed recurring occurrences: 4; pulses: 3; events: 1; primitive effects: 4; hour: 10"
    ));
    let cap = f.run("pulse_series 0 AAA 0 1 999999\nevent 0 AAA 0 5 confirmed 0\n");
    assert!(!cap.status.success());
    assert!(err(&cap).contains("plan line 2: total occurrences exceed 1000000"));
    assert!(!out(&cap).contains("Committed recurring occurrences:"));
}

#[test]
fn recurring_draw_headers_use_full_ordinals_and_commit_only_exact_occurrences() {
    let f = Fixture::new();
    f.write("common/on_actions/a.txt","on_actions={on_daily_AAA={effect={set_variable_to_random={var=r min=1 max=100 integer=yes} set_country_flag=ready add_to_variable={x=1}}}}");
    let first = "integer_draw 1 0 0 AAA a.txt 0 0 0 0 r 1 100 42\n";
    let second = "integer_draw 1 24 0 AAA a.txt 0 0 0 0 r 1 100 43\n";
    let rows = "event 0 AAA 0 5 confirmed 0\npulse_series 0 AAA 0 24 24\n";
    let success = f.run(&format!("{first}{second}{rows}"));
    assert!(
        success.status.success(),
        "stdout={} stderr={}",
        out(&success),
        err(&success)
    );
    let text = out(&success);
    assert!(text.contains("Committed recurring occurrences: 3"));
    assert!(
        text.contains("Draw receipts: committed occurrences 2; witnesses 2; pending occurrences 0")
    );
    assert!(text.contains("Committed draw selection 1 hour 0 block 0 entry 0"));
    assert!(text.contains("Committed draw selection 1 hour 24 block 0 entry 0"));
    assert!(text.contains("Draw-scope variable AAA r: before=None; after=Some(43.0)"));
    assert!(text.contains("Draw-scope variable AAA x: before=Some(0.0); after=Some(2.0)"));
    let missing = f.run(&format!("{first}{rows}"));
    assert!(!missing.status.success());
    assert!(err(&missing).contains("recurring scenario stopped at plan line 3"));
    assert!(out(&missing).contains("Committed recurring occurrences: 2"));
    assert!(out(&missing).contains("Draw-scope variable AAA r: before=None; after=Some(42.0)"));
    assert!(
        out(&missing)
            .contains("Draw receipts: committed occurrences 1; witnesses 1; pending occurrences 0")
    );
}
#[test]
fn recurring_draw_stale_conflicting_and_mixed_witnesses_fail_preflight() {
    let f = Fixture::new();
    f.write("common/on_actions/a.txt","on_actions={on_daily_AAA={effect={set_variable_to_random={var=r min=1 max=100 integer=yes} set_country_flag=ready}}}");
    let first = "integer_draw 1 0 0 AAA a.txt 0 0 0 0 r 1 100 42\n";
    let rows = "event 0 AAA 0 5 confirmed 0\npulse_series 0 AAA 0 24 24\n";
    for (header, diag) in [
        (format!("{first}{first}"), "duplicate draw coordinate"),
        (
            format!("{first}integer_draw 1 0 0 AAA a.txt 0 1 0 1 s 1 100 42\n"),
            "conflicting draw occurrence",
        ),
        (first.replace("1 0 0 AAA", "0 0 0 AAA"), "MissingSelection"),
        (first.replace("a.txt", "wrong.txt"), "WitnessMismatch"),
        (first.replace("1 0 0 AAA", "1 1 0 AAA"), "OutsideSchedule"),
        (first.replace("42", "100"), "OutOfRange"),
        (
            first.replace("a.txt", "../a.txt"),
            "exact .txt source basename",
        ),
        (format!("routing literal\n{first}"), "local-only"),
        (format!("global_flag x no\n{first}"), "local-only"),
        (
            format!("scripted_effect helper a.txt\n{first}"),
            "local-only",
        ),
    ] {
        let r = f.run(&format!("{header}{rows}"));
        assert!(!r.status.success(), "accepted {header}");
        assert!(err(&r).contains(diag), "expected {diag}, got {}", err(&r));
        assert!(!out(&r).contains("Committed recurring occurrences:"));
    }
}
#[test]
#[ignore = "original loaded INS, caller-confirmed synthetic local observations and exact draw; no RNG or autonomous recurrence"]
fn original_ins_exact_draw_commit() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let f = Fixture::new();
    let plan = "country_completed_focus INS INS_the_three_year_plan yes\ncountry_flag INS INS_three_year_plan_capped no\ninteger_draw 0 24 55 INS 16_taog_on_actions.txt 0 2 0 0 INS_random_seed 1 100 42\npulse_series 55 INS 24 0 24\n";
    f.write("plan.txt", plan);
    let r = Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
        .arg(root)
        .arg("--recurring-scenario-calendar")
        .arg(f.0.join("plan.txt"))
        .args(["1936.1.1", "gregorian"])
        .output()
        .unwrap();
    assert!(r.status.success(), "stdout={} stderr={}", out(&r), err(&r));
    let text = out(&r);
    println!("{text}");
    assert!(text.contains(
        "Committed recurring occurrences: 1; pulses: 1; events: 0; primitive effects: 2; hour: 24"
    ));
    assert!(
        text.contains("Draw-scope variable INS INS_random_seed: before=None; after=Some(42.0)")
    );
    assert!(text.contains("Draw-scope variable INS INS_the_three_year_plan_modifier_production_speed_buildings_factor: before=Some(-0.1); after=Some(-0.09)"));
    assert!(
        text.contains("Draw receipts: committed occurrences 1; witnesses 1; pending occurrences 0")
    );
}

#[test]
fn recurring_multi_draw_group_consumes_native_source_order() {
    let f = Fixture::new();
    f.write("common/on_actions/a.txt","on_actions={on_daily_AAA={effect={set_variable_to_random={var=a min=1 max=100 integer=yes} set_variable_to_random={var=b min=1 max=100 integer=yes}}}}");
    let plan = "integer_draw 0 0 0 AAA a.txt 0 0 0 1 b 1 100 43\ninteger_draw 0 0 0 AAA a.txt 0 0 0 0 a 1 100 42\npulse_series 0 AAA 0 0 0\n";
    let r = f.run(plan);
    assert!(r.status.success(), "stdout={} stderr={}", out(&r), err(&r));
    let text = out(&r);
    assert!(
        text.contains("Draw receipts: committed occurrences 1; witnesses 2; pending occurrences 0")
    );
    assert!(
        text.find("Committed draw selection 0 hour 0 block 0 entry 0")
            .unwrap()
            < text
                .find("Committed draw selection 0 hour 0 block 0 entry 1")
                .unwrap()
    );
}
