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
        let f =
            Self(std::env::temp_dir().join(format!("hoi4-ai-cli-{}-{stamp}", std::process::id())));
        fs::create_dir(&f.0).unwrap();
        f.write("common/country_tags/00.txt", "AAA=\"countries/A.txt\"");
        f.write("history/countries/AAA - A.txt", "set_country_flag=seed");
        f.write("history/states/01.txt", "state={id=1 history={owner=AAA}}");
        f.write("events/empty.txt", "");
        f.write("common/national_focus/a.txt","focus_tree={id=tree focus={id=first completion_reward={set_country_flag=completed}} focus={id=next prerequisite={focus=first} completion_reward={set_country_flag=chosen}}}");
        f.write("common/ai_strategy_plans/selected.txt","p={allowed={original_tag=AAA} enable={is_historical_focus_on=yes has_game_rule={rule=behavior option=DEFAULT}} abort={always=no} ai_national_focuses={first next}}");
        f.write(
            "common/ai_strategy_plans/other.txt",
            "p={allowed={always=no}}",
        );
        f
    }
    fn write(&self, path: &str, text: &str) {
        let p = self.0.join(path);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
    fn run(&self, kind: &str, file: &str, id: &str, obs: Option<&str>) -> Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"));
        c.arg(&self.0)
            .args(["--ai-observe", kind, file, id, "AAA", "1936.1.1"]);
        if let Some(obs) = obs {
            self.write("obs.txt", obs);
            c.arg("--observations").arg(self.0.join("obs.txt"));
        }
        c.output().unwrap()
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
fn exact_ai_selected_source_and_explicit_observations() {
    let f = Fixture::new();
    let unknown = f.run("plan", "selected.txt", "p", None);
    assert!(unknown.status.success(), "{}", err(&unknown));
    assert!(out(&unknown).contains("candidate=Unresolved"));
    let obs = "country_original_tag AAA AAA\nhistorical_focus yes\ngame_rule behavior DEFAULT\ncountry_completed_focus AAA first yes\ncountry_completed_focus AAA next no\n";
    let chosen = f.run("plan", "selected.txt", "p", Some(obs));
    assert!(
        chosen.status.success(),
        "stdout={} stderr={}",
        out(&chosen),
        err(&chosen)
    );
    let text = out(&chosen);
    assert!(text.contains("candidate=PassWrittenChecks"));
    assert!(
        text.contains(
            "allowed=Some(True); enable=Some(True); abort=Some(False); enable_reverse=None"
        )
    );
    assert!(text.contains("focus first completion=True"));
    assert!(text.contains("focus next completion=False"));
    assert!(text.contains("selected.txt [root 0]"));
    let other = f.run("plan", "other.txt", "p", Some(obs));
    assert!(other.status.success(), "{}", err(&other));
    assert!(out(&other).contains("candidate=Rejected"));
    let no = f.run(
        "plan",
        "selected.txt",
        "p",
        Some("country_original_tag AAA AAA\nhistorical_focus no\ngame_rule behavior DEFAULT\n"),
    );
    assert!(no.status.success(), "{}", err(&no));
    assert!(out(&no).contains("candidate=Rejected"));
}
#[test]
fn ai_observer_refuses_unsafe_ambiguous_or_conflicting_inputs() {
    let f = Fixture::new();
    for (file, id, obs, diag) in [
        ("../selected.txt", "p", None, "exact .txt basename"),
        ("selected.txt", "missing", None, "MissingDefinition"),
        (
            "selected.txt",
            "p",
            Some("country_original_tag BBB AAA\n"),
            "selected country AAA",
        ),
        (
            "selected.txt",
            "p",
            Some("state_fully_controlled_by 1 AAA yes\n"),
            "state-only observation is not supported",
        ),
        (
            "selected.txt",
            "p",
            Some("country_fuel_ratio BBB 0.5\n"),
            "selected country AAA",
        ),
        (
            "selected.txt",
            "p",
            Some("country_original_tag AAA AAA\ncountry_original_tag AAA BBB\n"),
            "conflicting observation",
        ),
        (
            "selected.txt",
            "p",
            Some("historical_focus yes\nhistorical_focus no\n"),
            "conflicting historical_focus",
        ),
        (
            "selected.txt",
            "p",
            Some("game_rule behavior DEFAULT\ngame_rule behavior OTHER\n"),
            "conflicting game_rule",
        ),
        (
            "selected.txt",
            "p",
            Some("game_rule behavior var:bad\n"),
            "literal game-rule",
        ),
    ] {
        let r = f.run("plan", file, id, obs);
        assert!(!r.status.success(), "accepted {file} {id} {obs:?}");
        assert!(err(&r).contains(diag), "expected {diag}, got {}", err(&r));
    }
    f.write("common/ai_strategy_plans/selected.txt", "p={} p={}");
    let r = f.run("plan", "selected.txt", "p", None);
    assert!(!r.status.success());
    assert!(err(&r).contains("AmbiguousDefinition"));
}
#[test]
#[ignore = "installed original, synthetic identity observation, no inferred AI selection"]
fn original_english_selected_ai_strategy_written_checks() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let f = Fixture::new();
    f.write("obs.txt", "country_original_tag ENG ENG\n");
    let r = Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
        .arg(root)
        .args([
            "--ai-observe",
            "strategy",
            "ENG.txt",
            "ENG_unit_production",
            "ENG",
            "1936.1.1",
            "--observations",
        ])
        .arg(f.0.join("obs.txt"))
        .output()
        .unwrap();
    assert!(r.status.success(), "stdout={} stderr={}", out(&r), err(&r));
    let text = out(&r);
    println!("{text}");
    assert!(text.contains("candidate=PassWrittenChecks"));
    assert!(text.contains("allowed=Some(True); enable=Some(True)"));
}

#[test]
fn ai_observer_focus_listing_keeps_order_and_bounds_output() {
    let f = Fixture::new();
    let body = (0..70).map(|i| format!("focus_{i} ")).collect::<String>();
    f.write(
        "common/ai_strategy_plans/selected.txt",
        &format!(
            "p={{allowed={{always=yes}} enable={{always=yes}} ai_national_focuses={{{body}}}}}"
        ),
    );
    let r = f.run("plan", "selected.txt", "p", None);
    assert!(r.status.success(), "{}", err(&r));
    let text = out(&r);
    assert!(text.contains("rows: 70; shown: 64; omitted: 6"));
    assert!(text.contains("focus focus_0 completion=Unknown"));
    assert!(text.contains("focus focus_63 completion=Unknown"));
    assert!(!text.contains("focus focus_64 completion="));
}

#[test]
#[ignore = "installed original selected HUN plan, synthetic explicit inputs, no actual AI choice"]
fn original_hungarian_ai_plan_reports_first_focus_and_all_written_gates() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let f = Fixture::new();
    f.write("obs.txt","country_original_tag HUN HUN\ndlc \"Death or Dishonor\" yes\ndlc \"Gotterdammerung\" no\ngame_rule HUN_ai_behavior AUSTRIA_HUNGARY\ncountry_completed_focus HUN HUN_balanced_budget no\n");
    let r = Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
        .arg(root)
        .args([
            "--ai-observe",
            "plan",
            "HUN_alternate.txt",
            "HUN_alternate_AH",
            "HUN",
            "1936.1.1",
            "--observations",
        ])
        .arg(f.0.join("obs.txt"))
        .output()
        .unwrap();
    assert!(r.status.success(), "stdout={} stderr={}", out(&r), err(&r));
    let text = out(&r);
    println!("{text}");
    assert!(text.contains("allowed=Some(True); enable=Some(True); abort=Some(True); enable_reverse=None; candidate=Rejected"));
    assert!(text.contains("focus HUN_balanced_budget completion=False"));
}
