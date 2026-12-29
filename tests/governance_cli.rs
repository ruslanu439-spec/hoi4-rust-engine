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
        let f = Self(std::env::temp_dir().join(format!(
            "hoi4-governance-cli-{}-{stamp}",
            std::process::id()
        )));
        fs::create_dir(&f.0).unwrap();
        f.write("common/country_tags/a.txt", "AAA=\"countries/A.txt\"");
        f.write("history/countries/AAA - A.txt", "set_technology={known=1}");
        f.write("history/states/1.txt", "state={id=1 history={owner=AAA}}");
        f.write("events/empty.txt", "");
        f.write("common/national_focus/a.txt","focus_tree={id=tree focus={id=first completion_reward={add_political_power=60 set_global_flag=chosen}} focus={id=bad completion_reward={add_political_power=10 unknown_effect=yes}}}");
        f.write("common/on_actions/a.txt","on_actions={on_daily_AAA={effect={if={limit={has_completed_focus=first has_tech=second has_global_flag=chosen} set_country_flag=seen}}}}");
        for dir in [
            "common/buildings",
            "common/resources",
            "common/technologies",
            "common/units/equipment",
            "common/units/equipment/modules",
            "common/units/equipment/upgrades",
        ] {
            fs::create_dir_all(f.0.join(dir)).unwrap();
        }
        f.write(
            "common/technologies/a.txt",
            "technologies={base={path={leads_to_tech=second}} second={}}",
        );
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
fn out(r: &Output) -> String {
    String::from_utf8_lossy(&r.stdout).into_owned()
}
fn err(r: &Output) -> String {
    String::from_utf8_lossy(&r.stderr).into_owned()
}
const OBS: &str = "country_completed_focus AAA first no\ncountry_political_power AAA 50\nglobal_flag chosen no\ncountry_technology AAA base yes\ncountry_technology AAA second no\n";
#[test]
fn same_hour_focus_and_research_feed_exact_pulse() {
    let f = Fixture::new();
    let result=f.run(&format!("{OBS}focus_complete first AAA 24 confirmed\nresearch_complete second AAA 24 time_confirmed slot_confirmed tree_confirmed root_unbound\npulse 0 AAA 24\n"));
    assert!(
        result.status.success(),
        "stdout={} stderr={}",
        out(&result),
        err(&result)
    );
    let text = out(&result);
    assert!(text.contains("Scenario line 6 focus first AAA hour 24"));
    assert!(text.contains("Scenario line 7 research second AAA hour 24"));
    assert!(text.contains("Scenario line 8 pulse declaration 0"));
    assert!(text.contains("focuses: 1; research: 1"));
    assert!(text.contains("primitive effects: 3; hour: 24"));
    assert!(text.contains(
        "Caller observation country_political_power AAA: supplied=50; resulting=Some(110.0)"
    ));
    assert!(text.contains(
        "Caller observation country_technology AAA second: supplied=false; resulting=Some(true)"
    ));
    assert!(
        text.contains(
            "Caller observation global_flag chosen: supplied=false; resulting=Some(true)"
        )
    );
}
#[test]
fn governance_failed_row_rolls_back_and_preserves_prior_receipts() {
    let f = Fixture::new();
    let result=f.run(&format!("{OBS}country_completed_focus AAA bad no\nfocus_complete first AAA 24 confirmed\nfocus_complete bad AAA 48 confirmed\nresearch_complete second AAA 48 time_confirmed slot_confirmed tree_confirmed root_unbound\n"));
    assert!(!result.status.success());
    assert!(
        err(&result).contains("scenario stopped at plan line 8"),
        "{}",
        err(&result)
    );
    assert!(err(&result).contains("failed row rolled back"));
    assert!(out(&result).contains("Committed scenario steps: 1"));
    assert!(out(&result).contains(
        "Caller observation country_political_power AAA: supplied=50; resulting=Some(110.0)"
    ));
    assert!(out(&result).contains(
        "Caller observation country_completed_focus AAA bad: supplied=false; resulting=Some(false)"
    ));
    assert!(out(&result).contains(
        "Caller observation country_technology AAA second: supplied=false; resulting=Some(false)"
    ));
}
#[test]
fn strict_governance_inputs_and_history_conflicts() {
    let f = Fixture::new();
    for (plan, diagnostic) in [
        (
            "country_technology AAA known yes\nfocus_complete first AAA 0 confirmed\n",
            "duplicate known observation",
        ),
        (
            "country_technology AAA known no\nfocus_complete first AAA 0 confirmed\n",
            "conflicting known observation",
        ),
        (
            "country_technology AAA second yes\ncountry_technology AAA second no\nfocus_complete first AAA 0 confirmed\n",
            "conflicting observation",
        ),
        ("focus_complete first AAA 0 inferred\n", "plan line 1"),
        (
            "research_complete second AAA 0 time_confirmed slot_confirmed tree_confirmed guessed\n",
            "plan line 1",
        ),
        (
            "research_complete second AAA 0 time_confirmed slot_confirmed\n",
            "plan line 1",
        ),
        (
            "focus_complete first AAA 1 confirmed\nresearch_complete second AAA 0 time_confirmed slot_confirmed tree_confirmed root_unbound\n",
            "plan line 2",
        ),
        (
            "focus_complete first SPA 0 confirmed\n",
            "unknown or unverified country SPA",
        ),
    ] {
        let result = f.run(plan);
        assert!(!result.status.success(), "accepted {plan}");
        assert!(
            err(&result).contains(diagnostic),
            "expected {diagnostic}: {}",
            err(&result)
        );
    }
}
#[test]
#[ignore = "installed original HUN, explicit synthetic inputs, no actual focus/research timing claim"]
fn original_hun_focus_and_research_in_loaded_world() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let f = Fixture::new();
    let plan = "country_completed_focus HUN HUN_balanced_budget no\ncountry_completed_focus HUN HUN_economic_intervention no\ncountry_political_power HUN 50\ncountry_technology HUN construction1 yes\ncountry_technology HUN construction2 no\nfocus_complete HUN_balanced_budget HUN 24 confirmed\nresearch_complete construction2 HUN 24 time_confirmed slot_confirmed tree_confirmed root_unbound\n";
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
        out(&result),
        err(&result)
    );
    let text = out(&result);
    println!("{text}");
    assert!(text.contains("focuses: 1; research: 1"));
    assert!(text.contains("primitive effects: 1; hour: 24"));
    assert!(text.contains(
        "Caller observation country_political_power HUN: supplied=50; resulting=Some(170.0)"
    ));
    assert!(text.contains("Caller observation country_technology HUN construction2: supplied=false; resulting=Some(true)"));
}
