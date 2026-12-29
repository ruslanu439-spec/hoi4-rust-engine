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

#[test]
fn monthly_calendar_rows_use_exact_labels_and_explicit_state_facts() {
    let f = Fixture::new();
    f.write("common/on_actions/a.txt","on_actions={on_monthly_AAA={effect={if={limit={1={is_fully_controlled_by=AAA} 2={NOT={has_dynamic_modifier=blocked}} NOT={has_dynamic_modifier=country_blocked}} add_to_variable={x=1}}}}}");
    f.write("history/states/2.txt", "state={id=2 history={owner=AAA}}");
    let headers = "routing literal\nstate_fully_controlled_by 1 AAA yes\nstate_dynamic_modifier 2 blocked no\ncountry_dynamic_modifier AAA country_blocked no\nreport_country_variable AAA x\n";
    let plan = format!("{headers}pulse_monthly 0 AAA 1936.1.1 0 3\n");
    let r = f.run(&plan);
    assert!(r.status.success(), "stdout={} stderr={}", out(&r), err(&r));
    let text = out(&r);
    assert!(text.contains("pulse declaration 0 hour 0"));
    assert!(text.contains("pulse declaration 0 hour 744"));
    assert!(text.contains("pulse declaration 0 hour 1440"));
    assert!(text.contains(
        "Committed recurring occurrences: 3; pulses: 3; events: 0; primitive effects: 3; hour: 1440"
    ));
    assert!(text.contains("Reported country variable AAA x: before=Some(0.0); after=Some(3.0)"));
    let false_gate = f.run(&plan.replace(
        "state_fully_controlled_by 1 AAA yes",
        "state_fully_controlled_by 1 AAA no",
    ));
    assert!(false_gate.status.success(), "{}", err(&false_gate));
    assert!(out(&false_gate).contains("primitive effects: 0; hour: 1440"));
    let unknown = f.run(&plan.replace("state_fully_controlled_by 1 AAA yes\n", ""));
    assert!(!unknown.status.success());
    assert!(err(&unknown).contains("UnknownCondition"));
}
#[test]
fn monthly_and_state_observations_are_strict() {
    let f = Fixture::new();
    f.write(
        "common/country_tags/a.txt",
        "AAA=\"countries/A.txt\" BBB=\"countries/B.txt\"",
    );
    f.write("history/countries/BBB - B.txt", "set_country_flag=known");
    for (plan, diag) in [
        (
            "state_fully_controlled_by 1 AAA yes\nstate_fully_controlled_by 1 BBB yes\npulse_series 0 AAA 0 0 0\n",
            "conflicting full controllers",
        ),
        (
            "state_fully_controlled_by 1 AAA yes\nstate_fully_controlled_by 1 AAA no\npulse_series 0 AAA 0 0 0\n",
            "conflicting observation",
        ),
        (
            "state_dynamic_modifier 01 a no\npulse_series 0 AAA 0 0 0\n",
            "canonical positive state ID",
        ),
        (
            "state_dynamic_modifier 999 a no\npulse_series 0 AAA 0 0 0\n",
            "unknown state 999",
        ),
        (
            "state_fully_controlled_by 1 123 yes\npulse_series 0 AAA 0 0 0\n",
            "literal country tag",
        ),
        (
            "country_dynamic_modifier AAA nope yes\ncountry_dynamic_modifier AAA nope no\npulse_series 0 AAA 0 0 0\n",
            "conflicting observation",
        ),
        ("pulse_monthly 2 AAA 1936.1.29 0 2\n", "calendar monthly"),
        ("pulse_monthly 2 AAA 1936.1.1 24 2\n", "monthly hour"),
        ("pulse_monthly 2 AAA 1936.1.1 0 0\n", "calendar monthly"),
        ("pulse_monthly 0 AAA 1936.1.1 0 2\n", "UnverifiedRecurrence"),
        (
            "pulse_monthly 2 AAA 1936.1.1 0 1000001\n",
            "total occurrences exceed 1000000",
        ),
        (
            "report_country_variable AAA x\nreport_country_variable AAA x\npulse_series 0 AAA 0 0 0\n",
            "duplicate variable report",
        ),
        (
            "state_dynamic_modifier 1 x no\ninteger_draw 0 0 0 AAA a.txt 0 0 0 0 r 1 100 42\npulse_series 0 AAA 0 0 0\n",
            "local-only",
        ),
    ] {
        let r = f.run(plan);
        assert!(!r.status.success(), "accepted {plan}");
        assert!(err(&r).contains(diag), "expected {diag}, got {}", err(&r));
    }
}
#[test]
#[ignore = "installed original monthly GER Narvik, caller synthetic full-control/dynamic-modifier facts, existing history counters only"]
fn original_narvik_three_calendar_months_and_factory_boundary() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let f = Fixture::new();
    let headers = "routing literal\nstate_fully_controlled_by 144 GER yes\nstate_dynamic_modifier 666 SWE_blown_up_mines no\ncountry_dynamic_modifier GER GER_mefo_bills_modifier no\ncountry_dynamic_modifier GER GER_economy_of_conquest_modifier no\nreport_country_variable GER GER_narvik_shipments\nreport_country_variable GER GER_narvik_civs\n";
    let run = |count: u32| {
        f.write(
            "plan.txt",
            &format!("{headers}pulse_monthly 5 GER 1936.1.1 0 {count}\n"),
        );
        Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
            .arg(&root)
            .arg("--recurring-scenario-calendar")
            .arg(f.0.join("plan.txt"))
            .args(["1936.1.1", "gregorian"])
            .output()
            .unwrap()
    };
    let r = run(3);
    assert!(r.status.success(), "stdout={} stderr={}", out(&r), err(&r));
    let text = out(&r);
    println!("{text}");
    assert!(text.contains(
        "Committed recurring occurrences: 3; pulses: 3; events: 0; primitive effects: 3; hour: 1440"
    ));
    assert!(text.contains(
        "Reported country variable GER GER_narvik_shipments: before=Some(0.0); after=Some(3.0)"
    ));
    assert!(text.contains(
        "Reported country variable GER GER_narvik_civs: before=Some(0.0); after=Some(0.0)"
    ));
    let halted = run(6);
    assert!(!halted.status.success());
    assert!(err(&halted).contains("UnsupportedEffect"));
    assert!(out(&halted).contains(
        "Committed recurring occurrences: 5; pulses: 5; events: 0; primitive effects: 5"
    ));
    assert!(out(&halted).contains(
        "Reported country variable GER GER_narvik_shipments: before=Some(0.0); after=Some(5.0)"
    ));
}

#[test]
fn monthly_draw_witnesses_match_exact_calendar_due_and_noleap_policy() {
    let f = Fixture::new();
    f.write("common/on_actions/a.txt","on_actions={on_monthly_AAA={effect={set_variable_to_random={var=r min=1 max=100 integer=yes}}}}");
    let plan = "integer_draw 0 0 0 AAA a.txt 0 0 0 0 r 1 100 41\ninteger_draw 0 744 0 AAA a.txt 0 0 0 0 r 1 100 42\ninteger_draw 0 1416 0 AAA a.txt 0 0 0 0 r 1 100 43\npulse_monthly 0 AAA 1936.1.1 0 3\n";
    let gregorian = f.run(plan);
    assert!(!gregorian.status.success());
    assert!(err(&gregorian).contains("OutsideSchedule"));
    f.write("plan.txt", plan);
    let noleap = Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
        .arg(&f.0)
        .arg("--recurring-scenario-calendar")
        .arg(f.0.join("plan.txt"))
        .args(["1936.1.1", "noleap"])
        .output()
        .unwrap();
    assert!(
        noleap.status.success(),
        "stdout={} stderr={}",
        out(&noleap),
        err(&noleap)
    );
    assert!(out(&noleap).contains(
        "Committed recurring occurrences: 3; pulses: 3; events: 0; primitive effects: 3; hour: 1416"
    ));
    assert!(
        out(&noleap)
            .contains("Draw receipts: committed occurrences 3; witnesses 3; pending occurrences 0")
    );
}

#[test]
fn explicit_war_capitulation_and_manpower_observations_are_canonical() {
    let f = Fixture::new();
    f.write(
        "common/country_tags/a.txt",
        "AAA=\"countries/A.txt\" BBB=\"countries/B.txt\"",
    );
    f.write("history/countries/BBB - B.txt", "set_country_flag=known");
    f.write("common/on_actions/a.txt","on_actions={on_daily_AAA={effect={if={limit={NOT={has_war_with=BBB} has_capitulated=yes has_manpower>5} set_country_flag=seen}}} on_daily_BBB={effect={if={limit={has_war_with=AAA} set_country_flag=seen}}}}");
    let plan = "country_has_war_with AAA BBB no\ncountry_capitulated AAA yes\ncountry_manpower AAA 6\npulse_series 0 AAA 0 0 0\n";
    let r = f.run(plan);
    assert!(r.status.success(), "stdout={} stderr={}", out(&r), err(&r));
    assert!(out(&r).contains(
        "Committed recurring occurrences: 1; pulses: 1; events: 0; primitive effects: 1"
    ));
    assert!(
        out(&r).contains("Caller observation country_manpower AAA: supplied=6; resulting=Some(6)")
    );
    let reverse = f.run(&format!("{plan}pulse_series 1 BBB 1 0 1\n"));
    assert!(!reverse.status.success());
    assert!(err(&reverse).contains("UnknownCondition"));
    for (header, diag) in [
        (
            "country_has_war_with AAA AAA yes\n",
            "distinct country tags",
        ),
        (
            "country_has_war_with AAA BBB no\ncountry_has_war_with BBB AAA yes\n",
            "conflicting reciprocal war observation",
        ),
        (
            "country_has_war_with AAA BBB yes\ncountry_has_war_with AAA BBB no\n",
            "conflicting observation",
        ),
        (
            "country_capitulated AAA no\ncountry_capitulated AAA no\n",
            "duplicate observation",
        ),
        ("country_manpower AAA -1\n", "unsigned integer"),
        (
            "country_manpower AAA 18446744073709551616\n",
            "overflowing manpower",
        ),
    ] {
        let r = f.run(&format!("{header}pulse_series 0 AAA 0 0 0\n"));
        assert!(!r.status.success(), "accepted {header}");
        assert!(err(&r).contains(diag), "expected {diag}, got {}", err(&r));
    }
}
#[test]
#[ignore = "installed original SWE selected declaration29; synthetic caller observations only, not campaign state"]
fn original_swe_prepared_cap_correction() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let f = Fixture::new();
    let plan = "routing literal\nscripted_effect SWE_calc_communist_folkhemmet SWE_scripted_effects.txt\nscripted_effect SWE_is_norway_mostly_occupied SWE_scripted_effects.txt\nscripted_effect SWE_is_finland_mostly_occupied SWE_scripted_effects.txt\nscripted_effect SWE_is_denmark_mostly_occupied SWE_scripted_effects.txt\nscripted_effect SWE_is_ice_mostly_occupied SWE_scripted_effects.txt\nscripted_trigger is_eligible_for_train_the_sheltered SWE_scripted_triggers.txt\ncountry_dynamic_modifier SWE SWE_folkhemmet_communism no\ncountry_flag SWE SWE_has_unlocked_vattenfall_upgrade yes\ncountry_flag SWE SWE_has_activated_train_the_sheltered no\ncountry_completed_focus SWE SWE_strike_the_capitalist_beast_down no\ncountry_completed_focus SWE SWE_train_the_sheltered yes\ncountry_has_war_with SWE DEN no\ncountry_capitulated DEN yes\ncountry_flag NOR SWE_already_capped_once yes\ncountry_flag FIN SWE_already_capped_once yes\ncountry_flag DEN SWE_already_capped_once yes\ncountry_flag ICE SWE_already_capped_once yes\ncountry_variable SWE SWE_train_the_sheltered_manpower_current_manpower 120\ncountry_variable SWE SWE_train_the_sheltered_manpower_current_cap 100\nreport_country_variable SWE SWE_train_the_sheltered_manpower_current_manpower\nreport_country_variable SWE SWE_train_the_sheltered_manpower_current_cap\npulse_series 29 SWE 0 0 0\n";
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
        "Committed recurring occurrences: 1; pulses: 1; events: 0; primitive effects: 1; hour: 0"
    ));
    assert!(text.contains("Reported country variable SWE SWE_train_the_sheltered_manpower_current_manpower: before=Some(120.0); after=Some(100.0)"));
}

#[test]
fn explicit_partition_routes_only_scripted_rows_and_refuses_overlap() {
    let f = Fixture::new();
    f.write("common/on_actions/a.txt","on_actions={on_daily_AAA={effect={macro=yes}} on_daily_AAA={effect={set_variable_to_random={var=r min=1 max=100 integer=yes}}}}");
    f.write(
        "common/scripted_effects/selected.txt",
        "macro={1={set_state_flag=macro_seen} set_country_flag=ready}",
    );
    let headers = "routing literal\nscripted_effect macro selected.txt\nscripted_selection 0\ninteger_draw 1 24 1 AAA a.txt 0 1 0 0 r 1 100 42\n";
    let rows = "pulse_series 0 AAA 0 0 0\npulse_series 1 AAA 24 0 24\n";
    let r = f.run(&format!("{headers}{rows}"));
    assert!(r.status.success(), "stdout={} stderr={}", out(&r), err(&r));
    let text = out(&r);
    assert!(text.contains("Explicit partitioned scripted/draw preflight"));
    assert!(text.contains(
        "Committed recurring occurrences: 2; pulses: 2; events: 0; primitive effects: 3; hour: 24"
    ));
    assert!(
        text.contains("Draw receipts: committed occurrences 1; witnesses 1; pending occurrences 0")
    );
    let overlapping = f.run(&format!(
        "{}{}pulse_series 1 AAA 48 0 48\n",
        headers.replace("scripted_selection 0\n", "scripted_selection 2\n"),
        rows
    ));
    assert!(!overlapping.status.success());
    assert!(
        err(&overlapping).contains("Overlap"),
        "{}",
        err(&overlapping)
    );
    let duplicate = f.run(&format!("{}{}{}", headers, "scripted_selection 0\n", rows));
    assert!(!duplicate.status.success());
    assert!(err(&duplicate).contains("duplicate scripted_selection"));
    let missing = f.run(&format!(
        "{}{}",
        headers.replace("scripted_selection 0\n", ""),
        rows
    ));
    assert!(!missing.status.success());
    assert!(err(&missing).contains("local-only"));
    let mixed = f.run(&format!(
        "{}{}{}",
        headers, "global_flag shared yes\n", rows
    ));
    assert!(!mixed.status.success());
    assert!(err(&mixed).contains("global/state"));
}
#[test]
#[ignore = "installed original SWE prepared and INS explicit monthly draws; independent caller-selected inputs, not actual dispatch"]
fn original_partitioned_swe_and_ins_calendar() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let f = Fixture::new();
    let plan = "routing literal\nscripted_effect SWE_calc_communist_folkhemmet SWE_scripted_effects.txt\nscripted_effect SWE_is_norway_mostly_occupied SWE_scripted_effects.txt\nscripted_effect SWE_is_finland_mostly_occupied SWE_scripted_effects.txt\nscripted_effect SWE_is_denmark_mostly_occupied SWE_scripted_effects.txt\nscripted_effect SWE_is_ice_mostly_occupied SWE_scripted_effects.txt\nscripted_trigger is_eligible_for_train_the_sheltered SWE_scripted_triggers.txt\nscripted_selection 0\ncountry_dynamic_modifier SWE SWE_folkhemmet_communism no\ncountry_flag SWE SWE_has_unlocked_vattenfall_upgrade yes\ncountry_flag SWE SWE_has_activated_train_the_sheltered no\ncountry_completed_focus SWE SWE_strike_the_capitalist_beast_down no\ncountry_completed_focus SWE SWE_train_the_sheltered yes\ncountry_has_war_with SWE DEN no\ncountry_capitulated DEN yes\ncountry_flag NOR SWE_already_capped_once yes\ncountry_flag FIN SWE_already_capped_once yes\ncountry_flag DEN SWE_already_capped_once yes\ncountry_flag ICE SWE_already_capped_once yes\ncountry_variable SWE SWE_train_the_sheltered_manpower_current_manpower 120\ncountry_variable SWE SWE_train_the_sheltered_manpower_current_cap 100\ncountry_completed_focus INS INS_the_three_year_plan yes\ncountry_flag INS INS_three_year_plan_capped no\ninteger_draw 1 0 55 INS 16_taog_on_actions.txt 0 2 0 0 INS_random_seed 1 100 42\ninteger_draw 1 744 55 INS 16_taog_on_actions.txt 0 2 0 0 INS_random_seed 1 100 42\ninteger_draw 1 1440 55 INS 16_taog_on_actions.txt 0 2 0 0 INS_random_seed 1 100 42\nreport_country_variable SWE SWE_train_the_sheltered_manpower_current_manpower\nreport_country_variable INS INS_the_three_year_plan_modifier_production_speed_buildings_factor\npulse_series 29 SWE 0 0 0\npulse_monthly 55 INS 1936.1.1 0 3\n";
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
        "Committed recurring occurrences: 4; pulses: 4; events: 0; primitive effects: 7; hour: 1440"
    ));
    assert!(text.contains("Reported country variable SWE SWE_train_the_sheltered_manpower_current_manpower: before=Some(120.0); after=Some(100.0)"));
    assert!(text.contains("Reported country variable INS INS_the_three_year_plan_modifier_production_speed_buildings_factor: before=Some(-0.1); after=Some(-0.07)"));
    assert!(
        text.contains("Draw receipts: committed occurrences 3; witnesses 3; pending occurrences 0")
    );
}

#[test]
fn recurring_root_literal_is_independent_tied_row_and_sticky_on_halt() {
    let f = Fixture::new();
    let plan = "root_literal state:1 country:AAA 5 confirmed ROOT={set_country_flag=ready}\nevent 0 AAA 0 5 confirmed 0\npulse_series 1 AAA 5 5 10\n";
    let r = f.run(plan);
    assert!(r.status.success(), "stdout={} stderr={}", out(&r), err(&r));
    let text = out(&r);
    assert!(
        text.find("Recurring line 1 root literal hour 5").unwrap()
            < text.find("Recurring line 2 event call 0").unwrap()
    );
    assert!(text.contains("Committed recurring occurrences: 4; pulses: 2; events: 1; root literal rows: 1; primitive effects: 4; hour: 10"));
    let malformed = f.run("root_literal AAA country:AAA 0 confirmed set_country_flag=x\n");
    assert!(!malformed.status.success());
    assert!(err(&malformed).contains("typed scope"));
    let fail=f.run("country_flag AAA prefix no\npulse_series 0 AAA 0 5 10\nroot_literal state:1 country:AAA 5 confirmed ROOT={set_country_flag=prefix} unknown_effect=yes\n");
    assert!(!fail.status.success());
    assert!(err(&fail).contains("recurring scenario stopped at plan line 3"));
    assert!(out(&fail).contains(
        "Committed recurring occurrences: 2; pulses: 2; events: 0; root literal rows: 0"
    ));
    assert!(out(&fail).contains(
        "Caller observation country_flag AAA prefix: supplied=false; resulting=Some(false)"
    ));
}

#[test]
fn fuel_observations_and_read_only_reports_preserve_independent_facts() {
    let f = Fixture::new();
    f.write("common/on_actions/a.txt","on_actions={on_daily_AAA={effect={if={limit={fuel_ratio>0.6} set_country_flag=ratio_seen}}} on_daily_AAA={effect={if={limit={has_fuel>0} set_country_flag=amount_seen}}}}");
    let headers = "country_fuel AAA 100.125\ncountry_fuel_ratio AAA 0.2\nreport_country_fuel AAA\nreport_country_fuel_ratio AAA\n";
    let committed=f.run(&format!("{headers}root_literal country:AAA country:AAA 0 confirmed set_fuel_ratio=0.625\npulse_series 0 AAA 0 0 0\n"));
    assert!(
        committed.status.success(),
        "stdout={} stderr={}",
        out(&committed),
        err(&committed)
    );
    let text = out(&committed);
    assert!(text.contains("Reported country fuel AAA: before=Some(100.125); after=None"));
    assert!(text.contains("Reported country fuel ratio AAA: before=Some(0.2); after=Some(0.625)"));
    assert!(text.contains("Caller observation country_fuel AAA: supplied=100.125; resulting=None"));
    let failed=f.run(&format!("{headers}root_literal country:AAA country:AAA 0 confirmed set_fuel_ratio=0.625 unknown_effect=yes\n"));
    assert!(!failed.status.success());
    assert!(
        out(&failed)
            .contains("Reported country fuel AAA: before=Some(100.125); after=Some(100.125)")
    );
    assert!(
        out(&failed).contains("Reported country fuel ratio AAA: before=Some(0.2); after=Some(0.2)")
    );
    let unknown=f.run(&format!("{headers}root_literal country:AAA country:AAA 0 confirmed set_fuel_ratio=0.625\npulse_series 1 AAA 1 0 1\n"));
    assert!(!unknown.status.success());
    assert!(err(&unknown).contains("UnknownCondition"));
    assert!(out(&unknown).contains("Committed recurring occurrences: 1"));
    assert!(out(&unknown).contains("Reported country fuel AAA: before=Some(100.125); after=None"));
}
#[test]
fn fuel_observations_are_strict_and_report_cap_is_shared() {
    let f = Fixture::new();
    for (headers, diag) in [
        (
            "country_fuel_ratio AAA 1.001\n",
            "country_fuel_ratio must be in the range 0..1",
        ),
        ("country_fuel AAA -1\n", "nonnegative bounded fuel"),
        ("country_fuel AAA 4294967296\n", "nonnegative bounded fuel"),
        ("country_fuel AAA 1.0001\n", "nonnegative bounded fuel"),
        ("country_fuel AAA 1e3\n", "nonnegative bounded fuel"),
        (
            "country_fuel_ratio AAA 0.1\ncountry_fuel_ratio AAA 0.100\n",
            "duplicate observation",
        ),
        (
            "country_fuel AAA 10\ncountry_fuel AAA 20\n",
            "conflicting observation",
        ),
        (
            "report_country_fuel AAA\nreport_country_fuel AAA\n",
            "duplicate",
        ),
    ] {
        let r = f.run(&format!("{headers}pulse_series 0 AAA 0 0 0\n"));
        assert!(!r.status.success(), "accepted {headers}");
        assert!(err(&r).contains(diag), "expected {diag}, got {}", err(&r));
    }
    let mut cap = "report_country_fuel AAA\nreport_country_fuel_ratio AAA\n".to_owned();
    for i in 0..127 {
        cap.push_str(&format!("report_country_variable AAA v{i}\n"));
    }
    cap.push_str("pulse_series 0 AAA 0 0 0\n");
    let r = f.run(&cap);
    assert!(!r.status.success());
    assert!(err(&r).contains("report count exceeds 128"));
    let max = f.run(
        "country_fuel AAA 4294967295.999\nreport_country_fuel AAA\npulse_series 0 AAA 0 0 0\n",
    );
    assert!(max.status.success(), "{}", err(&max));
}
#[test]
#[ignore = "original GER/JAP history loaded; synthetic caller-written ROOT effects, no original history dispatch or capacity calculation"]
fn loaded_ger_jap_caller_fuel_ratios_and_amount_invalidation() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let f = Fixture::new();
    let headers = "country_fuel GER 123.5\ncountry_fuel_ratio GER 0.2\ncountry_fuel JAP 789\ncountry_fuel_ratio JAP 0.5\nreport_country_fuel GER\nreport_country_fuel_ratio GER\nreport_country_fuel JAP\nreport_country_fuel_ratio JAP\n";
    let run = |last: &str| {
        f.write("plan.txt",&format!("{headers}root_literal country:GER country:GER 24 confirmed set_fuel_ratio=0.625\n{last}\n"));
        Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
            .arg(&root)
            .arg("--recurring-scenario-calendar")
            .arg(f.0.join("plan.txt"))
            .args(["1936.1.1", "gregorian"])
            .output()
            .unwrap()
    };
    let r = run("root_literal country:JAP country:JAP 24 confirmed ROOT={set_fuel_ratio=0.75}");
    assert!(r.status.success(), "stdout={} stderr={}", out(&r), err(&r));
    let text = out(&r);
    println!("{text}");
    assert!(text.contains("Reported country fuel GER: before=Some(123.5); after=None"));
    assert!(text.contains("Reported country fuel ratio GER: before=Some(0.2); after=Some(0.625)"));
    assert!(text.contains("Reported country fuel JAP: before=Some(789.0); after=None"));
    assert!(text.contains("Reported country fuel ratio JAP: before=Some(0.5); after=Some(0.75)"));
    let failed = run(
        "root_literal country:JAP country:JAP 24 confirmed ROOT={set_fuel_ratio=0.75} unknown_effect=yes",
    );
    assert!(!failed.status.success());
    let info = out(&failed);
    assert!(info.contains("Committed recurring occurrences: 1"));
    assert!(info.contains("Reported country fuel GER: before=Some(123.5); after=None"));
    assert!(info.contains("Reported country fuel JAP: before=Some(789.0); after=Some(789.0)"));
    assert!(info.contains("Reported country fuel ratio JAP: before=Some(0.5); after=Some(0.5)"));
}
