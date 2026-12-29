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

#[test]
fn literal_routing_is_explicit_and_preserves_cross_scope_tie_order() {
    let f = Fixture::new();
    f.write(
        "common/country_tags/00.txt",
        "AAA=\"countries/A.txt\" BBB=\"countries/B.txt\"",
    );
    f.write("history/countries/BBB - B.txt", "set_country_flag=present");
    f.write(
        "common/on_actions/00.txt",
        r#"on_actions={
        on_daily_AAA={effect={set_global_flag=shared
          BBB={if={limit={has_global_flag=shared} set_country_flag=remote}}
          1={if={limit={has_global_flag=shared} set_state_flag=scoped}}
          set_country_flag=local
        }}
        on_daily_BBB={effect={if={limit={has_country_flag=remote} set_country_flag=observed}}}
        on_daily_AAA={effect={BBB={set_country_flag=rolled_back 1={set_state_flag=nested}}}}
        on_daily_AAA={effect={BBB={set_country_flag=rolled_back ROOT={set_country_flag=dynamic}}}}
    }"#,
    );
    let rows = "0 AAA 0 0 0\n1 BBB 0 0 0\n";
    let local = f.run(rows, "gregorian");
    assert!(!local.status.success());
    assert!(
        stderr(&local).contains("UnsupportedEffect"),
        "{}",
        stderr(&local)
    );
    assert!(
        stdout(&local).contains("Committed pulses: 0; primitive effects: 0"),
        "{}",
        stdout(&local)
    );
    assert!(!stdout(&local).contains("Explicit caller routing"));
    let routed = f.run(
        &format!("routing literal\nglobal_flag seeded no\n{rows}"),
        "gregorian",
    );
    assert!(routed.status.success(), "{}", stderr(&routed));
    let out = stdout(&routed);
    assert!(
        out.contains("Explicit caller routing: literal country/state wrappers"),
        "{out}"
    );
    assert!(out.contains("Explicit caller observations: 1"), "{out}");
    assert!(out.contains("Plan line 3 selection 0 declaration 0: committed pulses: 1; primitive effects: 4; selected branches: 2"),"{out}");
    assert!(out.contains("Plan line 4 selection 1 declaration 1: committed pulses: 1; primitive effects: 1; selected branches: 1"),"{out}");
    assert!(
        out.contains("Committed pulses: 2; primitive effects: 5; hour: 0; pending series: 0"),
        "{out}"
    );
    for declaration in [2, 3] {
        let plan = format!("routing literal\n{declaration} AAA 0 0 0\n1 BBB 24 0 24\n");
        let failed = f.run(&plan, "gregorian");
        let err = stderr(&failed);
        let out = stdout(&failed);
        assert!(!failed.status.success());
        assert!(
            err.contains("stopped at plan line 2")
                && err.contains("UnsupportedEffect")
                && err.contains("path: [0, 1]"),
            "{err}"
        );
        assert!(
            out.contains("Committed pulses: 0; primitive effects: 0; hour: 0; pending series: 1"),
            "{out}"
        );
    }
}

#[test]
fn routing_directive_is_unique_and_must_precede_all_observations_and_selections() {
    let f = Fixture::new();
    for (prefix, expected) in [
        (
            "routing automatic\n",
            "plan line 1: expected routing literal",
        ),
        (
            "routing literal extra\n",
            "plan line 1: expected routing literal",
        ),
        (
            "routing literal\nrouting literal\n",
            "plan line 2: duplicate routing directive",
        ),
        (
            "global_flag seed yes\nrouting literal\n",
            "plan line 2: routing directive must precede observations and selections",
        ),
        (
            "0 AAA 0 0 0\nrouting literal\n",
            "plan line 2: routing directive must precede observations and selections",
        ),
    ] {
        let output = f.run(&format!("{prefix}0 AAA 0 0 0\n"), "gregorian");
        assert!(!output.status.success(), "accepted {prefix}");
        assert!(
            stderr(&output).contains(expected),
            "expected {expected}, got {}",
            stderr(&output)
        );
        assert!(!stdout(&output).contains("Committed pulses:"));
    }
}

#[test]
#[ignore = "requires installed original HOI4; explicit weekly GER route still stops at unmodeled core-state iterator"]
fn original_weekly_ger_literal_wrapper_stops_at_unsupported_iterator() {
    use hoi4_data_engine::{
        on_actions::{Period, PulseCatalog},
        script::{Entry, Value},
    };
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let original_file = root.join("common/on_actions/00_on_actions.txt");
    let mut catalog = PulseCatalog::default();
    catalog
        .add_text(&original_file, &fs::read_to_string(&original_file).unwrap())
        .unwrap();
    let declaration = &catalog.declarations()[4];
    assert_eq!(declaration.hook.period, Period::Weekly);
    assert_eq!(declaration.hook.tag.as_deref(), Some("GER"));
    let body = catalog.effect_entries(4, 0).unwrap();
    let Entry::Assign {
        key,
        value: Value::Block(inner),
        ..
    } = &body[0]
    else {
        panic!("expected exact GER wrapper")
    };
    assert_eq!(key, "GER");
    assert!(matches!(&inner[0],Entry::Assign{key,..} if key=="every_core_state"));
    let f = Fixture::new();
    for (plan, path) in [
        ("4 GER 0 0 0\n", "path: [0]"),
        ("routing literal\n4 GER 0 0 0\n", "path: [0, 0]"),
    ] {
        f.write("plan.txt", plan);
        let result = Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
            .arg(&root)
            .arg("--pulse-plan-calendar")
            .arg(f.0.join("plan.txt"))
            .args(["1936.1.1", "gregorian"])
            .output()
            .unwrap();
        let err = stderr(&result);
        let out = stdout(&result);
        println!("{out}{err}");
        assert!(!result.status.success());
        assert!(
            err.contains("UnsupportedEffect") && err.contains(path),
            "{err}"
        );
        assert!(
            out.contains("Committed pulses: 0; primitive effects: 0"),
            "{out}"
        );
    }
}

#[test]
fn scripted_effect_bindings_are_exact_bounded_and_never_implicit() {
    let f = Fixture::new();
    f.write(
        "common/on_actions/00.txt",
        "on_actions={on_daily_AAA={effect={outer=yes}}}",
    );
    f.write(
        "common/scripted_effects/a.txt",
        "outer={add_to_variable={x=1} inner=yes}",
    );
    f.write(
        "common/scripted_effects/b.txt",
        "inner={add_to_variable={x=2}}",
    );
    f.write(
        "common/scripted_effects/with space.txt",
        "outer={set_country_flag=chosen}",
    );
    let implicit = f.run("0 AAA 0 0 0\n", "gregorian");
    assert!(!implicit.status.success());
    assert!(
        stderr(&implicit).contains("UnsupportedEffect"),
        "{}",
        stderr(&implicit)
    );
    let missing = f.run("scripted_effect outer a.txt\n0 AAA 0 24 24\n", "gregorian");
    assert!(!missing.status.success());
    assert!(
        stderr(&missing).contains("scripted-effect preflight failed before execution"),
        "{}",
        stderr(&missing)
    );
    assert!(
        stderr(&missing).contains("UnselectedCall") && stderr(&missing).contains("inner"),
        "{}",
        stderr(&missing)
    );
    assert!(!stdout(&missing).contains("Committed pulses:"));
    let selected = f.run(
        "scripted_effect outer a.txt\nscripted_effect inner b.txt\n0 AAA 0 24 24\n",
        "gregorian",
    );
    assert!(selected.status.success(), "{}", stderr(&selected));
    let out = stdout(&selected);
    assert!(
        out.contains("scripted-effect binding outer -> common/scripted_effects")
            && out.contains("a.txt [root 0]"),
        "{out}"
    );
    assert!(out.contains("b.txt [root 0]"), "{out}");
    assert!(
        out.contains("Explicit caller scripted-effect bindings: 2"),
        "{out}"
    );
    assert!(
        out.contains("Committed pulses: 2; primitive effects: 4; hour: 24; pending series: 0"),
        "{out}"
    );
    let alternate = f.run(
        "scripted_effect outer \"with space.txt\"\n0 AAA 0 24 24\n",
        "gregorian",
    );
    assert!(alternate.status.success(), "{}", stderr(&alternate));
    let out = stdout(&alternate);
    assert!(out.contains("with space.txt [root 0]"), "{out}");
    assert!(
        out.contains("Committed pulses: 2; primitive effects: 2; hour: 24; pending series: 0"),
        "{out}"
    );
}

#[test]
fn scripted_effect_plan_directives_reject_paths_duplicates_and_late_bindings() {
    let f = Fixture::new();
    f.write(
        "common/scripted_effects/a.txt",
        "outer={set_country_flag=chosen}",
    );
    f.write(
        "common/scripted_effects/parameter.txt",
        "param={set_variable={x=$VALUE$}}",
    );
    for (prefix, expected) in [
        (
            "scripted_effect outer ../a.txt\n",
            "plan line 1: expected an exact .txt scripted-effect basename",
        ),
        (
            "scripted_effect outer dir/a.txt\n",
            "plan line 1: expected an exact .txt scripted-effect basename",
        ),
        (
            "scripted_effect outer C:\\a.txt\n",
            "plan line 1: expected an exact .txt scripted-effect basename",
        ),
        (
            "scripted_effect outer a.bin\n",
            "plan line 1: expected an exact .txt scripted-effect basename",
        ),
        (
            "scripted_effect bad-name a.txt\n",
            "plan line 1: invalid scripted-effect literal identifier",
        ),
        (
            "scripted_effect outer a.txt\nscripted_effect outer a.txt\n",
            "plan line 2: duplicate scripted-effect binding",
        ),
        (
            "scripted_effect outer a.txt\nrouting literal\n",
            "plan line 2: routing directive must precede",
        ),
        (
            "global_flag key no\nscripted_effect outer a.txt\n",
            "plan line 2: scripted_effect mappings must precede observations and selections",
        ),
        (
            "0 AAA 0 0 0\nscripted_effect outer a.txt\n",
            "plan line 2: scripted_effect mappings must precede observations and selections",
        ),
        ("scripted_effect unknown a.txt\n", "MissingDefinition"),
        ("scripted_effect outer missing.txt\n", "MissingSource"),
        (
            "scripted_effect param parameter.txt\n",
            "ParameterizedDefinition",
        ),
    ] {
        let result = f.run(&format!("{prefix}0 AAA 0 0 0\n"), "gregorian");
        assert!(!result.status.success(), "accepted {prefix:?}");
        assert!(
            stderr(&result).contains(expected),
            "expected {expected}, got {}",
            stderr(&result)
        );
        assert!(!stdout(&result).contains("Committed pulses:"));
    }
}

#[test]
fn scripted_trigger_only_and_combined_bindings_preserve_tri_state_projection() {
    let f = Fixture::new();
    f.write(
        "common/on_actions/00.txt",
        "on_actions={on_daily_AAA={effect={if={limit={eligible=yes} add_to_variable={x=1}}}}}",
    );
    f.write(
        "common/scripted_triggers/t.txt",
        "eligible={has_country_flag=allowed} other={always=yes}",
    );
    f.write(
        "common/scripted_triggers/alternate source.txt",
        "eligible={always=no}",
    );
    let legacy = f.run("country_flag AAA allowed yes\n0 AAA 0 0 0\n", "gregorian");
    assert!(!legacy.status.success());
    assert!(
        stderr(&legacy).contains("UnknownCondition"),
        "{}",
        stderr(&legacy)
    );
    let true_gate = f.run(
        "scripted_trigger eligible t.txt\ncountry_flag AAA allowed yes\n0 AAA 0 0 0\n",
        "gregorian",
    );
    assert!(true_gate.status.success(), "{}", stderr(&true_gate));
    let out = stdout(&true_gate);
    assert!(
        out.contains("scripted-trigger binding eligible -> common/scripted_triggers")
            && out.contains("t.txt [root 0]"),
        "{out}"
    );
    assert!(out.contains("Explicit caller scripted-effect bindings: 0; scripted-trigger bindings: 1; combined prepared usage"),"{out}");
    assert!(
        out.contains("Committed pulses: 1; primitive effects: 1; hour: 0"),
        "{out}"
    );
    let false_gate = f.run(
        "scripted_trigger eligible t.txt\ncountry_flag AAA allowed no\n0 AAA 0 0 0\n",
        "gregorian",
    );
    assert!(false_gate.status.success(), "{}", stderr(&false_gate));
    assert!(stdout(&false_gate).contains("Committed pulses: 1; primitive effects: 0"));
    let unknown = f.run(
        "scripted_trigger eligible t.txt\n0 AAA 0 0 0\n",
        "gregorian",
    );
    assert!(!unknown.status.success());
    assert!(
        stderr(&unknown).contains("UnknownCondition"),
        "{}",
        stderr(&unknown)
    );
    let unselected = f.run("scripted_trigger other t.txt\n0 AAA 0 0 0\n", "gregorian");
    assert!(!unselected.status.success());
    assert!(
        stderr(&unselected).contains("preflight failed before execution")
            && stderr(&unselected).contains("UnselectedCall"),
        "{}",
        stderr(&unselected)
    );
    assert!(!stdout(&unselected).contains("Committed pulses:"));
    let alternate=f.run("scripted_trigger eligible \"alternate source.txt\"\ncountry_flag AAA allowed yes\n0 AAA 0 0 0\n","gregorian");
    assert!(alternate.status.success(), "{}", stderr(&alternate));
    assert!(stdout(&alternate).contains("alternate source.txt [root 0]"));
    assert!(stdout(&alternate).contains("Committed pulses: 1; primitive effects: 0"));
    // Both independently selected namespaces share the prepared-plan budget.
    f.write(
        "common/on_actions/00.txt",
        "on_actions={on_daily_AAA={effect={outer=yes}}}",
    );
    f.write(
        "common/scripted_effects/e.txt",
        "outer={if={limit={eligible=yes} add_to_variable={x=1}}}",
    );
    let both=f.run("scripted_effect outer e.txt\nscripted_trigger eligible t.txt\ncountry_flag AAA allowed yes\n0 AAA 0 24 24\n","gregorian");
    assert!(both.status.success(), "{}", stderr(&both));
    let out = stdout(&both);
    assert!(out.contains("Explicit caller scripted-effect bindings: 1; scripted-trigger bindings: 1; combined prepared usage"),"{out}");
    assert!(
        out.contains("Committed pulses: 2; primitive effects: 2; hour: 24"),
        "{out}"
    );
}

#[test]
fn scripted_trigger_directives_are_exact_and_combined_binding_limit_is_enforced() {
    let f = Fixture::new();
    f.write(
        "common/scripted_triggers/t.txt",
        "eligible={always=yes} param={has_country_flag=$FLAG$} always={has_country_flag=bogus}",
    );
    for (prefix, expected) in [
        (
            "scripted_trigger eligible ../t.txt\n",
            "plan line 1: expected an exact .txt scripted-trigger basename",
        ),
        (
            "scripted_trigger eligible C:\\t.txt\n",
            "plan line 1: expected an exact .txt scripted-trigger basename",
        ),
        (
            "scripted_trigger invalid-name t.txt\n",
            "plan line 1: invalid scripted-trigger literal identifier",
        ),
        (
            "scripted_trigger eligible t.txt\nscripted_trigger eligible t.txt\n",
            "plan line 2: duplicate scripted-trigger binding",
        ),
        (
            "global_flag x yes\nscripted_trigger eligible t.txt\n",
            "plan line 2: scripted_trigger mappings must precede observations and selections",
        ),
        (
            "0 AAA 0 0 0\nscripted_trigger eligible t.txt\n",
            "plan line 2: scripted_trigger mappings must precede observations and selections",
        ),
        (
            "scripted_trigger eligible t.txt\nrouting literal\n",
            "plan line 2: routing directive must precede",
        ),
        ("scripted_trigger eligible missing.txt\n", "MissingSource"),
        ("scripted_trigger missing t.txt\n", "MissingDefinition"),
        ("scripted_trigger param t.txt\n", "ParameterizedDefinition"),
        ("scripted_trigger always t.txt\n", "ReservedName"),
    ] {
        let output = f.run(&format!("{prefix}0 AAA 0 0 0\n"), "gregorian");
        assert!(!output.status.success(), "accepted {prefix}");
        assert!(
            stderr(&output).contains(expected),
            "expected {expected}, got {}",
            stderr(&output)
        );
        assert!(!stdout(&output).contains("Committed pulses:"));
    }
    let mut many = String::from("scripted_effect outer e.txt\n");
    for i in 0..1024 {
        many.push_str(&format!("scripted_trigger name_{i} t.txt\n"));
    }
    many.push_str("0 AAA 0 0 0\n");
    let output = f.run(&many, "gregorian");
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("plan line 1025: combined scripted mapping count exceeds 1024"),
        "{}",
        stderr(&output)
    );
    assert!(!stdout(&output).contains("Committed pulses:"));
}

#[test]
fn idea_and_political_power_observations_are_explicit_and_bounded() {
    let f = Fixture::new();
    f.write("common/on_actions/00.txt", "on_actions={on_daily_AAA={effect={if={limit={has_idea=known has_political_power>0} add_political_power=-1}}}}");
    for (observations, effects) in [
        (
            "country_idea AAA known yes\ncountry_political_power AAA 0.125\n",
            1,
        ),
        (
            "country_idea AAA known no\ncountry_political_power AAA 0.125\n",
            0,
        ),
        (
            "country_idea AAA known yes\ncountry_political_power AAA -500\n",
            0,
        ),
        (
            "country_idea AAA known yes\ncountry_political_power AAA 2000\n",
            1,
        ),
    ] {
        let result = f.run(&format!("{observations}0 AAA 0 0 0\n"), "gregorian");
        assert!(result.status.success(), "{}", stderr(&result));
        assert!(stdout(&result).contains(&format!(
            "Committed pulses: 1; primitive effects: {effects}"
        )));
    }
    let unknown = f.run("country_idea AAA known yes\n0 AAA 0 0 0\n", "gregorian");
    assert!(!unknown.status.success());
    assert!(stderr(&unknown).contains("UnknownCondition"));
    f.write("history/countries/AAA - A.txt", "add_ideas=history_idea");
    for (obs, diagnostic) in [
        (
            "country_idea AAA history_idea yes\n",
            "duplicate known observation",
        ),
        (
            "country_idea AAA history_idea no\n",
            "conflicting known observation",
        ),
        (
            "country_idea AAA known yes\ncountry_idea AAA known no\n",
            "conflicting observation",
        ),
        (
            "country_political_power AAA 1\ncountry_political_power AAA 1.000\n",
            "duplicate observation",
        ),
        (
            "country_idea AAA var:name yes\n",
            "invalid observation symbol",
        ),
        ("country_idea FRA known no\n", "unknown country FRA"),
        (
            "country_political_power AAA 2000.001\n",
            "country_political_power must be in the range",
        ),
        (
            "country_political_power AAA -500.001\n",
            "country_political_power must be in the range",
        ),
        (
            "country_political_power AAA 1.0001\n",
            "invalid decimal observation",
        ),
    ] {
        let result = f.run(&format!("{obs}0 AAA 0 0 0\n"), "gregorian");
        assert!(!result.status.success(), "accepted {obs}");
        assert!(stderr(&result).contains(diagnostic), "{}", stderr(&result));
    }
}

#[test]
#[ignore = "requires installed original HOI4, explicit synthetic MTG ideas; no automatic dispatch"]
fn original_mtg_selected_trigger_and_effect_bindings_one_explicit_noop() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let f = Fixture::new();
    let plan = "scripted_effect MTG_naval_treaty_sync_ui_compliance_effect 00_scripted_effects.txt\nscripted_effect MTG_naval_treaty_mark_over_allowance_effect 00_scripted_effects.txt\nscripted_effect MTG_naval_treaty_clear_over_allowance_effect 00_scripted_effects.txt\nscripted_trigger has_naval_treaty_trigger 00_scripted_triggers.txt\nscripted_trigger has_naval_treaty_over_allowance_trigger 00_scripted_triggers.txt\ncountry_idea GER MTG_naval_treaty_adherent no\ncountry_idea GER MTG_naval_treaty_cheating no\ncountry_idea GER MTG_naval_treaty_adherent_reduced no\ncountry_idea GER MTG_naval_treaty_cheating_reduced no\n9 GER 0 0 0\n";
    f.write("plan.txt", plan);
    let result = Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
        .arg(root)
        .arg("--pulse-plan-calendar")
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
    assert!(out.contains("Explicit caller observations: 4"));
    assert!(
        out.contains("Explicit caller scripted-effect bindings: 3; scripted-trigger bindings: 2")
    );
    assert!(out.contains("Committed pulses: 1; primitive effects: 0; hour: 0"));
}

#[test]
fn explicit_dlc_and_focus_observations_preserve_scope_and_unknowns() {
    let f = Fixture::new();
    f.write(
        "common/country_tags/00.txt",
        "AAA=\"countries/A.txt\" BBB=\"countries/B.txt\"",
    );
    f.write("history/countries/BBB - B.txt", "set_country_flag=present");
    f.write("common/on_actions/00.txt", "on_actions={on_daily_AAA={effect={if={limit={has_dlc=\"Test Pack\" has_completed_focus=chosen} set_country_flag=chosen 1={if={limit={has_dlc=\"Test Pack\"} set_state_flag=chosen}}}}} on_daily_BBB={effect={if={limit={has_dlc=\"Test Pack\"} set_country_flag=present}}}}");
    let run = |obs: &str| {
        f.run(
            &format!("routing literal\n{obs}0 AAA 0 0 0\n1 BBB 0 0 0\n"),
            "gregorian",
        )
    };
    let yes = run("dlc \"Test Pack\" yes\ncountry_completed_focus AAA chosen yes\n");
    assert!(
        yes.status.success(),
        "stdout={} stderr={}",
        stdout(&yes),
        stderr(&yes)
    );
    assert!(stdout(&yes).contains("Committed pulses: 2; primitive effects: 3"));
    let no = run("dlc \"Test Pack\" no\n");
    assert!(no.status.success(), "{}", stderr(&no));
    assert!(stdout(&no).contains("Committed pulses: 2; primitive effects: 0"));
    let unknown = run("dlc \"Test Pack\" yes\n");
    assert!(!unknown.status.success());
    assert!(stderr(&unknown).contains("UnknownCondition"));
    for (obs, diagnostic) in [
        ("dlc Test Pack yes\n", "expected quoted DLC name"),
        ("dlc \"\" yes\n", "invalid DLC name"),
        ("dlc \"Test Pack\" yes extra\n", "expected yes or no"),
        (
            "dlc \"Test Pack\" yes\ndlc \"Test Pack\" no\n",
            "conflicting observation",
        ),
        (
            "country_completed_focus AAA chosen yes\ncountry_completed_focus AAA chosen yes\n",
            "duplicate observation",
        ),
        (
            "country_completed_focus FRA chosen no\n",
            "unknown country FRA",
        ),
        (
            "country_completed_focus AAA var:chosen yes\n",
            "invalid observation symbol",
        ),
    ] {
        let result = run(obs);
        assert!(!result.status.success(), "accepted {obs}");
        assert!(stderr(&result).contains(diagnostic), "{}", stderr(&result));
    }
    let many = (0..65)
        .map(|i| format!("dlc \"Pack {i}\" no\n"))
        .collect::<String>();
    let result = run(&many);
    assert!(!result.status.success());
    assert!(
        stderr(&result).contains("DLC observation count exceeds 64"),
        "{}",
        stderr(&result)
    );
}

#[test]
#[ignore = "installed original; explicit synthetic DLC and focus negatives, no actual entitlement/dispatch"]
fn original_dlc_and_focus_negatives_allow_three_caller_selected_noops() {
    let f = Fixture::new();
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let plan = "dlc \"No Step Back\" no\ndlc \"Gotterdammerung\" no\ncountry_completed_focus AFG AFG_electrification no\n19 USA 0 0 0\n41 AUS 0 0 0\n42 AFG 0 0 0\n";
    f.write("plan.txt", plan);
    let result = Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
        .arg(root)
        .arg("--pulse-plan-calendar")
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
    assert!(out.contains("Explicit caller observations: 3"));
    assert!(out.contains("Committed pulses: 3; primitive effects: 0; hour: 0"));
}
