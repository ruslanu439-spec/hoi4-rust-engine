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
        let root =
            std::env::temp_dir().join(format!("hoi4-pulse-plan-{}-{stamp}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let fixture = Self(root);
        fixture.write("common/country_tags/00.txt", "AAA=\"countries/A.txt\"");
        // x is supplied only at the requested calendar epoch, not at 1936.1.1.
        fixture.write(
            "history/countries/AAA - A.txt",
            "1936.2.28={set_variable={x=0}}",
        );
        fixture.write("history/states/01.txt", "state={id=1 history={owner=AAA}}");
        fixture.write("common/on_actions/00.txt", r#"on_actions={
            on_daily_AAA={effect={if={limit={date>1936.2.29} set_country_flag=ready}}}
            on_daily_AAA={effect={if={limit={date>1936.2.29 has_country_flag=ready} add_to_variable={x=1}}}}
            on_daily_AAA={effect={unknown_effect=yes}}
            on_daily_AAA={effect={add_to_variable={x=1}}}
            on_monthly_AAA={effect={set_country_flag=monthly}}
        }"#);
        fixture
    }
    fn write(&self, rel: &str, data: &str) {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, data).unwrap();
    }
    fn command(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"));
        c.arg(&self.0);
        c
    }
    fn run(&self, plan: &str, policy: &str) -> Output {
        self.write("plan.txt", plan);
        self.command()
            .arg("--pulse-plan-calendar")
            .arg(self.0.join("plan.txt"))
            .args(["1936.2.28", policy])
            .output()
            .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}
fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

#[test]
fn multi_selection_calendar_plan_respects_explicit_policy_and_tied_caller_order() {
    let f = Fixture::new();
    let plan =
        "# first declaration supplies flag before tied consumer\n0 AAA 0 24 48\n\n1 AAA 0 24 48\n";
    let gregorian = f.run(plan, "gregorian");
    assert!(gregorian.status.success(), "{}", stderr(&gregorian));
    let out = stdout(&gregorian);
    assert!(
        out.contains("Explicit caller calendar: Gregorian, epoch 1936.2.28"),
        "{out}"
    );
    assert!(
        out.contains(
            "Plan line 2 selection 0 declaration 0: committed pulses: 3; primitive effects: 1"
        ),
        "{out}"
    );
    assert!(
        out.contains(
            "Plan line 4 selection 1 declaration 1: committed pulses: 3; primitive effects: 1"
        ),
        "{out}"
    );
    assert!(
        out.contains("Committed pulses: 6; primitive effects: 2; hour: 48; pending series: 0"),
        "{out}"
    );
    assert!(out.contains("No original game tick equivalence or autonomous hook dispatch"));
    let noleap = f.run(plan, "noleap");
    assert!(noleap.status.success(), "{}", stderr(&noleap));
    let out = stdout(&noleap);
    assert!(
        out.contains("Explicit caller calendar: NoLeap, epoch 1936.2.28"),
        "{out}"
    );
    assert!(
        out.contains(
            "Plan line 2 selection 0 declaration 0: committed pulses: 3; primitive effects: 2"
        ),
        "{out}"
    );
    assert!(
        out.contains(
            "Plan line 4 selection 1 declaration 1: committed pulses: 3; primitive effects: 2"
        ),
        "{out}"
    );
    assert!(
        out.contains("Committed pulses: 6; primitive effects: 4; hour: 48; pending series: 0"),
        "{out}"
    );
    assert_eq!(fs::read_to_string(f.0.join("plan.txt")).unwrap(), plan);
    let reversed = f.run("1 AAA 0 24 48\n0 AAA 0 24 48\n", "gregorian");
    assert!(!reversed.status.success());
    assert!(
        stderr(&reversed).contains("stopped at plan line 1"),
        "{}",
        stderr(&reversed)
    );
    assert!(
        stderr(&reversed).contains("UnknownCondition"),
        "{}",
        stderr(&reversed)
    );
    assert!(
        stdout(&reversed).contains("Committed pulses: 4; primitive effects: 0; hour: 48"),
        "{}",
        stdout(&reversed)
    );
}

#[test]
fn malformed_plans_fail_before_execution_with_line_diagnostics_and_limits() {
    let f = Fixture::new();
    for (plan, expected) in [
        ("# comment\n0 AAA 0 0 1\n", "plan line 2: invalid schedule"),
        (
            "0 AAA 0 0 0 extra\n",
            "plan line 1: expected index TAG first_hour interval_hours last_hour",
        ),
        ("0 AAA -1 0 0\n", "plan line 1: invalid first hour"),
        (
            "0 aaa 0 0 0\n",
            "plan line 1: expected a three-character uppercase country tag",
        ),
        (
            "0 AAA 0 1 1000000\n",
            "plan line 1: total occurrences exceed 1000000 limit",
        ),
        (
            "999 AAA 0 0 0\n",
            "plan line 1: invalid selected pulse: MissingDeclaration",
        ),
        (
            "0 FRA 0 0 0\n",
            "plan line 1: invalid selected pulse: ScopeMismatch",
        ),
        (
            "4 AAA 0 24 24\n",
            "plan line 1: invalid selected pulse: UnverifiedRecurrence",
        ),
        (
            "0 AAA 18446744073709551615 0 18446744073709551615\n",
            "plan line 1: hour 18446744073709551615 outside caller calendar",
        ),
    ] {
        let result = f.run(plan, "gregorian");
        assert!(!result.status.success(), "accepted {plan:?}");
        assert!(
            stderr(&result).contains(expected),
            "expected {expected}, got {}",
            stderr(&result)
        );
        assert!(!stdout(&result).contains("Committed pulses:"));
    }
    let too_many = f.run(&"0 AAA 0 0 0\n".repeat(4097), "gregorian");
    assert!(!too_many.status.success());
    assert!(
        stderr(&too_many).contains("plan line 4097: selection count exceeds 4096"),
        "{}",
        stderr(&too_many)
    );
    let too_large = f.run(&" ".repeat(1024 * 1024 + 1), "gregorian");
    assert!(!too_large.status.success());
    assert!(
        stderr(&too_large).contains("plan exceeds 1 MiB byte limit"),
        "{}",
        stderr(&too_large)
    );
    let no_policy = f
        .command()
        .arg("--pulse-plan-calendar")
        .arg(f.0.join("plan.txt"))
        .arg("1936.2.28")
        .output()
        .unwrap();
    assert_eq!(no_policy.status.code(), Some(2));
    assert!(stderr(&no_policy).contains("gregorian|noleap"));
    let bad_policy = f.run("0 AAA 0 0 0\n", "automatic");
    assert!(!bad_policy.status.success());
    assert!(stderr(&bad_policy).contains("calendar policy must be gregorian or noleap"));
}

#[test]
fn plan_crosses_receipt_batch_boundary_then_stops_without_later_occurrences() {
    let f = Fixture::new();
    let plan = "3 AAA 0 1 4096\n2 AAA 4097 0 4097\n3 AAA 4098 0 4098\n";
    let result = f.run(plan, "gregorian");
    assert!(!result.status.success());
    let out = stdout(&result);
    assert!(
        out.contains(
            "Plan line 1 selection 0 declaration 3: committed pulses: 4097; primitive effects: 4097"
        ),
        "{out}"
    );
    assert!(
        out.contains(
            "Plan line 2 selection 1 declaration 2: committed pulses: 0; primitive effects: 0"
        ),
        "{out}"
    );
    assert!(
        out.contains(
            "Plan line 3 selection 2 declaration 3: committed pulses: 0; primitive effects: 0"
        ),
        "{out}"
    );
    assert!(
        out.contains(
            "Committed pulses: 4097; primitive effects: 4097; hour: 4097; pending series: 1"
        ),
        "{out}"
    );
    let err = stderr(&result);
    assert!(err.contains("stopped at plan line 2"), "{err}");
    assert!(err.contains("UnsupportedEffect"), "{err}");
    assert!(
        err.contains("prior pulses retained in memory, no replay"),
        "{err}"
    );
}

#[test]
fn caller_observations_are_explicit_and_only_supported_facts_enable_pulses() {
    let f = Fixture::new();
    f.write("common/on_actions/00.txt",r#"on_actions={on_daily_AAA={effect={if={
        limit={has_global_flag=launch NOT={has_country_flag=done} surrender_progress>0.30 check_variable={q<-2}}
        set_country_flag=done add_to_variable={q=0.125}
    }}}}"#);
    let absent = f.run("0 AAA 0 0 0\n", "gregorian");
    assert!(!absent.status.success());
    assert!(
        stderr(&absent).contains("UnknownCondition"),
        "{}",
        stderr(&absent)
    );
    let false_global = f.run("global_flag launch no\n0 AAA 0 0 0\n", "gregorian");
    assert!(false_global.status.success(), "{}", stderr(&false_global));
    assert!(stdout(&false_global).contains("Committed pulses: 1; primitive effects: 0"));
    let plan = "global_flag launch yes\ncountry_flag AAA done no\ncountry_surrender AAA 0.310\ncountry_variable AAA q -2.125\n0 AAA 0 0 0\n0 AAA 24 0 24\n0 AAA 48 0 48\n";
    let result = f.run(plan, "gregorian");
    assert!(result.status.success(), "{}", stderr(&result));
    let out = stdout(&result);
    assert!(out.contains("Explicit caller observations: 4; supplied input facts only, missing observations remain unknown. No campaign or historical accuracy inferred."),"{out}");
    assert!(
        out.contains(
            "Plan line 5 selection 0 declaration 0: committed pulses: 1; primitive effects: 2"
        ),
        "{out}"
    );
    assert!(
        out.contains(
            "Plan line 6 selection 1 declaration 0: committed pulses: 1; primitive effects: 0"
        ),
        "{out}"
    );
    assert!(
        out.contains(
            "Plan line 7 selection 2 declaration 0: committed pulses: 1; primitive effects: 0"
        ),
        "{out}"
    );
    assert!(
        out.contains("Committed pulses: 3; primitive effects: 2; hour: 48; pending series: 0"),
        "{out}"
    );
    // A preexisting known value cannot be replaced even by another caller claim.
    f.write("history/countries/AAA - A.txt", "set_country_flag=done");
    let conflict = f.run(plan, "gregorian");
    assert!(!conflict.status.success());
    assert!(
        stderr(&conflict)
            .contains("plan line 2: conflicting known observation from initialized history/world"),
        "{}",
        stderr(&conflict)
    );
    assert!(!stdout(&conflict).contains("Committed pulses:"));
}

#[test]
fn malformed_observations_duplicate_or_conflicting_history_and_late_directives_are_refused() {
    let f = Fixture::new();
    for (directive, expected) in [
        ("global_flag key true\n", "plan line 1: expected yes or no"),
        (
            "global_flag a.b yes\n",
            "plan line 1: invalid observation symbol",
        ),
        (
            "country_variable AAA ROOT 1\n",
            "plan line 1: reserved or dynamic variable name",
        ),
        (
            "country_variable AAA q 1.0001\n",
            "plan line 1: invalid decimal observation",
        ),
        (
            "country_variable AAA q 1000000\n",
            "plan line 1: invalid decimal observation",
        ),
        (
            "country_variable AAA q 1e3\n",
            "plan line 1: invalid decimal observation",
        ),
        (
            "country_variable AAA q 1.\n",
            "plan line 1: invalid decimal observation",
        ),
        (
            "country_surrender AAA -0.001\n",
            "plan line 1: country_surrender must be in the range 0..1",
        ),
        (
            "country_surrender AAA 1.001\n",
            "plan line 1: country_surrender must be in the range 0..1",
        ),
        (
            "country_surrender FRA 0.2\n",
            "plan line 1: unknown country FRA",
        ),
        (
            "country_surrender aaa 0.2\n",
            "plan line 1: expected a three-character uppercase country tag",
        ),
        (
            "global_flag key yes\nglobal_flag key yes\n",
            "plan line 2: duplicate observation (previous plan line 1)",
        ),
        (
            "global_flag key yes\nglobal_flag key no\n",
            "plan line 2: conflicting observation (previous plan line 1)",
        ),
        (
            "country_variable AAA q -2.125\ncountry_variable AAA q -2.125\n",
            "plan line 2: duplicate observation (previous plan line 1)",
        ),
        (
            "country_variable AAA x 0\n",
            "plan line 1: duplicate known observation from initialized history/world",
        ),
        (
            "country_variable AAA x 1\n",
            "plan line 1: conflicting known observation from initialized history/world",
        ),
        (
            "0 AAA 0 0 0\nglobal_flag key yes\n",
            "plan line 2: observation directives must precede selections",
        ),
        (
            "country_flag AAA key\n",
            "plan line 1: invalid country_flag directive",
        ),
    ] {
        let result = f.run(&format!("{directive}0 AAA 0 0 0\n"), "gregorian");
        assert!(!result.status.success(), "accepted {directive:?}");
        assert!(
            stderr(&result).contains(expected),
            "expected {expected}, got {}",
            stderr(&result)
        );
        assert!(!stdout(&result).contains("Committed pulses:"));
    }
    let many = (0..4097)
        .map(|i| format!("global_flag flag_{i} yes\n"))
        .collect::<String>()
        + "0 AAA 0 0 0\n";
    let too_many = f.run(&many, "gregorian");
    assert!(!too_many.status.success());
    assert!(
        stderr(&too_many).contains("plan line 4097: observation count exceeds 4096"),
        "{}",
        stderr(&too_many)
    );
}

#[test]
#[ignore = "requires installed original HOI4: explicit synthetic observations, no save or campaign claim"]
fn original_ger_pulse_cli_explicit_observations_at_caller_1941_epoch() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let f = Fixture::new();
    let plan = "country_surrender GER 0.31\ncountry_flag GER achievement_steiner_reached_surrender no\n3 GER 0 0 0\n3 GER 24 0 24\n3 GER 48 0 48\n";
    f.write("plan.txt", plan);
    let result = Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
        .arg(&root)
        .arg("--pulse-plan-calendar")
        .arg(f.0.join("plan.txt"))
        .args(["1941.6.22", "gregorian"])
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
    assert!(out.contains("Explicit caller observations: 2"), "{out}");
    assert!(
        out.contains(
            "Plan line 3 selection 0 declaration 3: committed pulses: 1; primitive effects: 0"
        ),
        "{out}"
    );
    assert!(
        out.contains(
            "Plan line 4 selection 1 declaration 3: committed pulses: 1; primitive effects: 1"
        ),
        "{out}"
    );
    assert!(
        out.contains(
            "Plan line 5 selection 2 declaration 3: committed pulses: 1; primitive effects: 0"
        ),
        "{out}"
    );
    assert!(
        out.contains("Committed pulses: 3; primitive effects: 1; hour: 48; pending series: 0"),
        "{out}"
    );
    assert_eq!(fs::read_to_string(f.0.join("plan.txt")).unwrap(), plan);
}
