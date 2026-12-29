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
            std::env::temp_dir().join(format!("hoi4-draw-cli-{}-{stamp}", std::process::id())),
        );
        fs::create_dir(&f.0).unwrap();
        f.write("common/country_tags/a.txt", "AAA=\"countries/A.txt\"");
        f.write("history/countries/AAA - A.txt", "set_country_flag=known");
        f.write("history/states/1.txt", "state={id=1 history={owner=AAA}}");
        f.write("common/on_actions/a.txt","on_actions={on_daily_AAA={effect={set_variable_to_random={var=r min=1 max=100 integer=yes} if={limit={check_variable={r=42}} add_to_variable={x=1}}} effect={set_variable_to_random={var=s min=-5 max=5 integer=yes}}}}");
        f
    }
    fn write(&self, path: &str, text: &str) {
        let p = self.0.join(path);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
    fn run(&self, draws: &str, obs: Option<&str>, tag: &str) -> Output {
        self.write("draws.txt", draws);
        let mut c = Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"));
        c.arg(&self.0)
            .args(["--pulse-preview-draw", "0", tag, "1936.1.1"])
            .arg(self.0.join("draws.txt"));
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
const DRAWS: &str = "draw 1 0 s -5 5 -2\ndraw 0 0 r 1 100 42\n";
const OBS: &str = "country_variable AAA x 1\n";
#[test]
fn draw_preview_preserves_source_order_and_named_variables() {
    let f = Fixture::new();
    let r = f.run(DRAWS, Some(OBS), "AAA");
    assert!(r.status.success(), "stdout={} stderr={}", out(&r), err(&r));
    let text = out(&r);
    assert!(text.contains("Previewed primitive effects: 3"));
    assert!(
        text.find("Draw block 0 entry 0").unwrap() < text.find("Draw block 1 entry 0").unwrap()
    );
    assert!(text.contains("Projected variable x: before=Some(1.0); after=Some(2.0)"));
    assert!(text.contains("Projected variable r: before=None; after=Some(42.0)"));
    assert!(text.contains("Projected variable s: before=None; after=Some(-2.0)"));
    assert!(text.contains("Read-only"));
    let again = f.run(DRAWS, Some(OBS), "AAA");
    assert_eq!(text, out(&again));
    assert_eq!(fs::read_to_string(f.0.join("draws.txt")).unwrap(), DRAWS);
}
#[test]
fn invalid_draw_witnesses_are_refused_without_success_receipts() {
    let f = Fixture::new();
    for (draws, diag) in [
        ("", "MissingDraw"),
        ("draw 0 0 r 1 100 42\n", "MissingDraw"),
        (
            "draw 0 0 r 1 100 42\ndraw 0 0 r 1 100 42\n",
            "draw line 2: duplicate coordinate",
        ),
        (
            "draw 0 0 wrong 1 100 42\ndraw 1 0 s -5 5 -2\n",
            "WitnessMismatch",
        ),
        (
            "draw 0 0 r 1 101 42\ndraw 1 0 s -5 5 -2\n",
            "WitnessMismatch",
        ),
        ("draw 0 0 r 1 100 100\ndraw 1 0 s -5 5 -2\n", "OutOfRange"),
        (
            "draw 0 1 r 1 100 42\ndraw 1 0 s -5 5 -2\n",
            "UnexpectedDraw",
        ),
        ("draw 0 0 r 1 100 42.0\n", "bounded signed integer"),
        ("draw 0 0 r 1 100 9999999\n", "bounded signed integer"),
    ] {
        let r = f.run(draws, Some(OBS), "AAA");
        assert!(!r.status.success(), "accepted {draws:?}");
        assert!(err(&r).contains(diag), "expected {diag}, got {}", err(&r));
        assert!(!out(&r).contains("Previewed primitive effects:"));
    }
    let other = f.run(DRAWS, Some("country_variable BBB x 1\n"), "AAA");
    assert!(!other.status.success());
    assert!(err(&other).contains("selected country AAA"));
    let global = f.run(DRAWS, Some("global_flag ready yes\n"), "AAA");
    assert!(!global.status.success());
    assert!(err(&global).contains("local-only"));
    let capped = (0..65)
        .map(|i| format!("draw {i} 0 r 1 100 42\n"))
        .collect::<String>();
    let r = f.run(&capped, None, "AAA");
    assert!(!r.status.success());
    assert!(err(&r).contains("draw line 65: draw witness count exceeds 64"));
}
#[test]
#[ignore = "original loaded INS declaration55, explicit synthetic local observations and draw; no game RNG"]
fn original_ins_draw42_read_only_preview() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let f = Fixture::new();
    f.write("draws.txt", "draw 0 0 INS_random_seed 1 100 42\n");
    f.write("obs.txt","country_completed_focus INS INS_the_three_year_plan yes\ncountry_flag INS INS_three_year_plan_capped no\n");
    let r = Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
        .arg(&root)
        .args(["--pulse-preview-draw", "55", "INS", "1936.1.1"])
        .arg(f.0.join("draws.txt"))
        .arg("--observations")
        .arg(f.0.join("obs.txt"))
        .output()
        .unwrap();
    assert!(r.status.success(), "stdout={} stderr={}", out(&r), err(&r));
    let text = out(&r);
    println!("{text}");
    assert!(text.contains("Previewed primitive effects: 2"));
    assert!(text.contains("Projected variable INS_random_seed: before=None; after=Some(42.0)"));
    assert!(text.contains("Projected variable INS_the_three_year_plan_modifier_production_speed_buildings_factor: before=Some(-0.1); after=Some(-0.09)"));
    f.write("obs.txt","country_completed_focus INS INS_the_three_year_plan yes\ncountry_flag INS INS_three_year_plan_capped no\ncountry_variable INS INS_the_three_year_plan_modifier_production_speed_buildings_factor 0.25\n");
    let conflict = Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
        .arg(&root)
        .args(["--pulse-preview-draw", "55", "INS", "1936.1.1"])
        .arg(f.0.join("draws.txt"))
        .arg("--observations")
        .arg(f.0.join("obs.txt"))
        .output()
        .unwrap();
    assert!(!conflict.status.success());
    assert!(err(&conflict).contains("observation line 3: conflicting known observation"));
    assert!(!out(&conflict).contains("Previewed primitive effects:"));
}

#[test]
fn nested_draw_and_other_country_do_not_get_inferred() {
    let f = Fixture::new();
    f.write(
        "common/country_tags/a.txt",
        "AAA=\"countries/A.txt\" BBB=\"countries/B.txt\"",
    );
    f.write("history/countries/BBB - B.txt", "set_country_flag=known");
    let wrong = f.run(DRAWS, None, "BBB");
    assert!(!wrong.status.success());
    assert!(err(&wrong).contains("ScopeMismatch"));
    f.write("common/on_actions/a.txt","on_actions={on_daily_AAA={effect={if={limit={always=yes} set_variable_to_random={var=r min=1 max=100 integer=yes}}}}}");
    let nested = f.run("", None, "AAA");
    assert!(!nested.status.success());
    assert!(
        err(&nested).contains("UnsupportedEffect"),
        "{}",
        err(&nested)
    );
    assert!(!out(&nested).contains("Previewed primitive effects:"));
}

#[test]
fn state_only_observation_is_rejected_in_local_draw_preview() {
    let f = Fixture::new();
    let r = f.run(DRAWS, Some("state_dynamic_modifier 1 blocked no\n"), "AAA");
    assert!(!r.status.success());
    assert!(err(&r).contains("state-only observation is not supported"));
}
