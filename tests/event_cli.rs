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
            std::env::temp_dir().join(format!("hoi4-event-cli-{}-{stamp}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let f = Self(root);
        f.write("common/country_tags/00.txt", "AAA=\"countries/A.txt\"");
        f.write(
            "history/countries/AAA - A.txt",
            "1936.2.28={set_country_flag=eligible set_variable={x=0}}",
        );
        f.write("history/states/01.txt", "state={id=1 history={owner=AAA}}");
        fs::create_dir_all(f.0.join("common/national_focus")).unwrap();
        f.write("events/fixture.txt",r#"
          add_namespace=cli
          country_event={id=cli.1 is_triggered_only=yes option={
            country_event={id=cli.2 hours=5}
            country_event={id=cli.3}
            country_event={id=cli.4}
            country_event={id=cli.5 random_hours=2}
            country_event={id=cli.6}
            country_event={id=cli.7}
          }}
          country_event={id=cli.2 is_triggered_only=yes trigger={has_country_flag=eligible}
            immediate={set_country_flag=ready}
            option={name=valid trigger={has_country_flag=ready} add_to_variable={x=1}}
            option={name=unknown trigger={has_country_flag=unobserved} set_country_flag=wrong}
            option={name=disabled trigger={always=no} set_country_flag=wrong}
            option={name=partial set_country_flag=prefix unknown_effect=yes set_country_flag=wrong}
          }
          country_event={id=cli.3 is_triggered_only=yes trigger={has_country_flag=unknown} option={set_country_flag=wrong}}
          country_event={id=cli.4 is_triggered_only=yes trigger={always=no} option={set_country_flag=wrong}}
          country_event={id=cli.5 is_triggered_only=yes option={set_country_flag=wrong}}
          country_event={id=cli.6 is_triggered_only=yes hidden=yes immediate={set_country_flag=hidden}}
          country_event={id=cli.7 is_triggered_only=yes immediate={set_country_flag=prefix unknown_effect=yes set_country_flag=wrong} option={set_country_flag=wrong}}
        "#);
        f
    }
    fn write(&self, rel: &str, data: &str) {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, data).unwrap();
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
            .arg(&self.0)
            .args(args)
            .output()
            .unwrap()
    }
    fn run_call(&self, index: &str, through: &str, option: Option<&str>) -> Output {
        let mut args = vec![
            "--event-run",
            index,
            "AAA",
            "1936.2.28",
            "10",
            through,
            "confirmed",
        ];
        if let Some(ordinal) = option {
            args.push(ordinal);
        }
        self.run(&args)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}
fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn bounded_event_list_and_exact_inspection_have_source_provenance() {
    let f = Fixture::new();
    let listed = f.run(&["--event-list", "0", "2"]);
    assert!(listed.status.success(), "{}", err(&listed));
    let text = out(&listed);
    assert!(text.contains("Indexed event calls: 6"), "{text}");
    assert!(
        text.contains("Event call 0:")
            && text.contains("Event call 1:")
            && !text.contains("Event call 2:"),
        "{text}"
    );
    assert!(
        text.contains("fixture.txt AST") && text.contains("Listed calls 0..2 (exclusive)"),
        "{text}"
    );
    let invalid = f.run(&["--event-list", "0", "257"]);
    assert!(!invalid.status.success());
    assert!(err(&invalid).contains("limit must be 1..256"));
    let inspected = f.run(&["--event-inspect", "0", "AAA", "1936.2.28"]);
    assert!(inspected.status.success(), "{}", err(&inspected));
    let text = out(&inspected);
    assert!(
        text.contains("Verified call index 0 event cli.2")
            && text.contains("delay_hours=5; options=4")
            && text.contains("definition=")
            && text.contains("Read-only call inspection"),
        "{text}"
    );
    for (args, diagnostic) in [
        (
            vec!["--event-inspect", "99", "AAA", "1936.2.28"],
            "MissingCall",
        ),
        (
            vec!["--event-inspect", "0", "BBB", "1936.2.28"],
            "unknown country BBB",
        ),
        (
            vec!["--event-inspect", "0", "AAA", "1936.2.30"],
            "invalid history epoch",
        ),
        (
            vec!["--event-inspect", "3", "AAA", "1936.2.28"],
            "RandomDrawsRequired",
        ),
    ] {
        let result = f.run(&args);
        assert!(!result.status.success());
        assert!(err(&result).contains(diagnostic), "{}", err(&result));
    }
}

#[test]
fn confirmed_delayed_event_executes_immediate_then_only_explicit_true_option() {
    let f = Fixture::new();
    let not_due = f.run_call("0", "14", None);
    assert!(not_due.status.success(), "{}", err(&not_due));
    assert!(
        out(&not_due).contains("due_hour=15; through_hour=14")
            && out(&not_due).contains("Event not due; no effects applied")
    );
    let early_option = f.run_call("0", "14", Some("0"));
    assert!(!early_option.status.success());
    assert!(err(&early_option).contains("not applicable before event is due"));
    let awaiting = f.run_call("0", "15", None);
    assert!(awaiting.status.success(), "{}", err(&awaiting));
    let text = out(&awaiting);
    assert!(
        text.contains("Immediate: primitive effects applied: 1")
            && text.contains("No option ordinal supplied; event remains incomplete")
            && !text.contains("Option(0):"),
        "{text}"
    );
    let chosen = f.run_call("0", "15", Some("0"));
    assert!(chosen.status.success(), "{}", err(&chosen));
    let text = out(&chosen);
    assert!(
        text.contains("Caller explicitly confirmed")
            && text.contains("Immediate: primitive effects applied: 1")
            && text.contains("Explicit option 0 has observed true gate")
            && text.contains("Option(0): primitive effects applied: 1")
            && text.contains("total primitive effects: 2"),
        "{text}"
    );
    for (ordinal, diagnostic) in [
        ("1", "OptionGate(Unknown)"),
        ("2", "OptionGate(False)"),
        ("99", "InvalidOption"),
    ] {
        let rejected = f.run_call("0", "15", Some(ordinal));
        assert!(!rejected.status.success());
        assert!(err(&rejected).contains(diagnostic), "{}", err(&rejected));
        assert!(
            out(&rejected).contains("Immediate: primitive effects applied: 1")
                && !out(&rejected).contains(&format!("Option({ordinal}):")),
            "{}",
            out(&rejected)
        );
    }
    let unconfirmed = f.run(&[
        "--event-run",
        "0",
        "AAA",
        "1936.2.28",
        "10",
        "15",
        "not-confirmed",
        "0",
    ]);
    assert_eq!(unconfirmed.status.code(), Some(2));
    assert!(err(&unconfirmed).contains("literal confirmed token"));
}

#[test]
fn event_unknown_false_gates_and_effect_halts_never_skip_or_autochoose() {
    let f = Fixture::new();
    for (index, diagnostic) in [
        ("1", "EventGate(Unknown)"),
        ("2", "EventGate(False)"),
        ("3", "RandomDrawsRequired"),
    ] {
        let stopped = f.run_call(index, "10", Some("0"));
        assert!(!stopped.status.success());
        assert!(err(&stopped).contains(diagnostic), "{}", err(&stopped));
        assert!(!out(&stopped).contains("primitive effects applied:"));
    }
    let hidden = f.run_call("4", "10", None);
    assert!(hidden.status.success(), "{}", err(&hidden));
    assert!(
        out(&hidden)
            .contains("Event completed without a pending option; total primitive effects: 1")
    );
    let hidden_option = f.run_call("4", "10", Some("0"));
    assert!(!hidden_option.status.success());
    assert!(err(&hidden_option).contains("option ordinal not applicable to completed event"));
    let halted = f.run_call("5", "10", Some("0"));
    assert!(!halted.status.success());
    let text = out(&halted);
    assert!(
        text.contains("Immediate: primitive effects applied: 1")
            && text.contains("UnsupportedEffect at AST [1]")
            && text.contains("Supported prefix retained in memory")
            && !text.contains("Option(0):"),
        "{text}"
    );
    let option_halt = f.run_call("0", "15", Some("3"));
    assert!(!option_halt.status.success());
    let text = out(&option_halt);
    assert!(
        text.contains("Immediate: primitive effects applied: 1")
            && text.contains("Option(3): primitive effects applied: 1")
            && text.contains("UnsupportedEffect at AST [1]"),
        "{text}"
    );
    assert!(
        err(&option_halt).contains("immediate and supported option prefix retained only in memory")
    );
}

#[test]
#[ignore = "requires original installed HOI4 event catalog; read-only exact inspect only; set HOI4_DIR"]
fn installed_exact_denmark_event_call_inspection_only() {
    use hoi4_data_engine::{
        event_runtime::{EventRuntime, EventScope},
        events::{Catalog, EventKind},
    };
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let catalog = Catalog::load(&root).unwrap();
    let scope = EventScope::Country("DEN".into());
    let runtime = EventRuntime::new(&catalog);
    let (index, info) = catalog
        .event_calls
        .iter()
        .enumerate()
        .filter(|(_, call)| {
            call.kind == EventKind::Country
                && call.target.as_deref() == Some("denmark_political_events.2")
                && catalog.files[call.source.file]
                    .path
                    .ends_with("AAT_Denmark.txt")
        })
        .find_map(|(i, _)| {
            runtime
                .inspect_call(i, &scope)
                .ok()
                .filter(|info| info.delay_hours == 24)
                .map(|info| (i, info))
        })
        .expect("exact supported original call index");
    let result = Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
        .arg(&root)
        .arg("--event-inspect")
        .arg(index.to_string())
        .args(["DEN", "1936.1.1"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{}", err(&result));
    let text = out(&result);
    println!("{text}");
    assert!(
        text.contains(&format!(
            "Verified call index {index} event {}",
            info.event_id
        )) && text.contains("AAT_Denmark.txt")
            && text.contains("delay_hours=24")
            && text.contains("Read-only call inspection"),
        "{text}"
    );
    assert!(!text.contains("primitive effects applied:"));
}

#[test]
fn event_observations_enable_only_explicit_true_gate_and_report_named_outcomes() {
    let f = Fixture::new();
    f.write("events/fixture.txt",r#"
        add_namespace=obs
        country_event={id=obs.1 is_triggered_only=yes option={country_event={id=obs.2 hours=2}}}
        country_event={id=obs.2 is_triggered_only=yes trigger={has_global_flag=launch has_country_flag=allow surrender_progress>0.30 check_variable={q=-1.125}}
          immediate={set_country_flag=ready}
          option={name=chosen trigger={has_country_flag=ready} clr_country_flag=allow}
        }
    "#);
    let missing = f.run_call("0", "12", Some("0"));
    assert!(!missing.status.success());
    assert!(
        err(&missing).contains("EventGate(Unknown)"),
        "{}",
        err(&missing)
    );
    let path = f.0.join("event observations.txt");
    f.write("event observations.txt", "global_flag launch no\n");
    let denied = f.run(&[
        "--event-run",
        "0",
        "AAA",
        "1936.2.28",
        "10",
        "12",
        "confirmed",
        "0",
        "--observations",
        path.to_str().unwrap(),
    ]);
    assert!(!denied.status.success());
    assert!(
        err(&denied).contains("EventGate(False)"),
        "{}",
        err(&denied)
    );
    assert!(!out(&denied).contains("primitive effects applied:"));
    let source = "global_flag launch yes\ncountry_flag AAA allow yes\ncountry_surrender AAA 0.31\ncountry_variable AAA q -1.125\n";
    f.write("event observations.txt", source);
    let awaiting = f.run(&[
        "--event-run",
        "0",
        "AAA",
        "1936.2.28",
        "10",
        "12",
        "confirmed",
        "--observations",
        path.to_str().unwrap(),
    ]);
    assert!(awaiting.status.success(), "{}", err(&awaiting));
    let text = out(&awaiting);
    assert!(
        text.contains("No option ordinal supplied")
            && text.contains(
                "Caller observation country_flag AAA allow: supplied=true; resulting=Some(true)"
            ),
        "{text}"
    );
    let chosen = f.run(&[
        "--event-run",
        "0",
        "AAA",
        "1936.2.28",
        "10",
        "12",
        "confirmed",
        "0",
        "--observations",
        path.to_str().unwrap(),
    ]);
    assert!(chosen.status.success(), "{}", err(&chosen));
    let text = out(&chosen);
    assert!(
        text.contains("Explicit caller observations: 4")
            && text.contains("total primitive effects: 2"),
        "{text}"
    );
    assert!(
        text.contains(
            "Caller observation country_flag AAA allow: supplied=true; resulting=Some(false)"
        ),
        "{text}"
    );
    assert!(
        text.contains("Caller observation global_flag launch: supplied=true; resulting=Some(true)"),
        "{text}"
    );
    assert!(
        text.contains(
            "Caller observation country_variable AAA q: supplied=-1.125; resulting=Some(-1.125)"
        ),
        "{text}"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
}

#[test]
fn event_observations_only_accept_selected_country_and_unambiguous_literals() {
    let f = Fixture::new();
    let path = f.0.join("obs.txt");
    let run = |source: &str| {
        f.write("obs.txt", source);
        f.run(&[
            "--event-run",
            "0",
            "AAA",
            "1936.2.28",
            "10",
            "15",
            "confirmed",
            "0",
            "--observations",
            path.to_str().unwrap(),
        ])
    };
    for (source, diagnostic) in [
        ("0 AAA 0 0 0\n", "observation line 1: only global_flag"),
        ("routing literal\n", "observation line 1: only global_flag"),
        (
            "scripted_effect test a.txt\n",
            "observation line 1: only global_flag",
        ),
        (
            "country_flag BBB flag yes\n",
            "observation line 1: country observation must target selected country AAA",
        ),
        (
            "state_dynamic_modifier 1 blocked no\n",
            "observation line 1: state-only observation is not supported",
        ),
        (
            "country_fuel BBB 100\n",
            "observation line 1: country observation must target selected country AAA",
        ),
        (
            "country_flag AAA eligible yes\n",
            "observation line 1: duplicate known observation",
        ),
        (
            "country_flag AAA eligible no\n",
            "observation line 1: conflicting known observation",
        ),
        (
            "country_variable AAA x 1\n",
            "observation line 1: conflicting known observation",
        ),
        (
            "country_variable AAA q 0.0001\n",
            "observation line 1: invalid decimal observation",
        ),
        (
            "country_surrender AAA 1.001\n",
            "observation line 1: country_surrender must be in the range 0..1",
        ),
        (
            "global_flag h junk\n",
            "observation line 1: expected yes or no",
        ),
        (
            "global_flag h yes\nglobal_flag h yes\n",
            "observation line 2: duplicate observation",
        ),
        (
            "global_flag h yes\nglobal_flag h no\n",
            "observation line 2: conflicting observation",
        ),
        (
            "# only comments\n",
            "event observations file contains no observations",
        ),
    ] {
        let result = run(source);
        assert!(!result.status.success(), "accepted {source:?}");
        assert!(
            err(&result).contains(diagnostic),
            "expected {diagnostic}, got {}",
            err(&result)
        );
        assert!(!out(&result).contains("primitive effects applied:"));
    }
    let too_many = (0..4097)
        .map(|i| format!("global_flag flag_{i} yes\n"))
        .collect::<String>();
    let result = run(&too_many);
    assert!(!result.status.success());
    assert!(err(&result).contains("observation line 4097: observation count exceeds 4096"));
    let too_large = run(&" ".repeat(1024 * 1024 + 1));
    assert!(!too_large.status.success());
    assert!(err(&too_large).contains("event observations exceed 1 MiB byte limit"));
    let missing_path = f.run(&[
        "--event-run",
        "0",
        "AAA",
        "1936.2.28",
        "10",
        "15",
        "confirmed",
        "--observations",
    ]);
    assert_eq!(missing_path.status.code(), Some(2));
    let inspect_file = f.run(&[
        "--event-inspect",
        "0",
        "AAA",
        "1936.2.28",
        "--observations",
        path.to_str().unwrap(),
    ]);
    assert_eq!(inspect_file.status.code(), Some(2));
}

#[test]
#[ignore = "installed original event call30; synthetic caller flag, explicit option, no original whole caller/campaign claim; set HOI4_DIR"]
fn original_denmark_event_option_clears_explicit_synthetic_flag() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let f = Fixture::new();
    let observation = "country_flag DEN DEN_has_foreign_support_flag yes\n";
    f.write("obs.txt", observation);
    let path = f.0.join("obs.txt");
    let result = Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
        .arg(&root)
        .args([
            "--event-run",
            "30",
            "DEN",
            "1936.1.1",
            "0",
            "48",
            "confirmed",
            "0",
            "--observations",
        ])
        .arg(&path)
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
    assert!(
        text.contains("Verified call index 30 event denmark_resistance_event.3")
            && text.contains("due_hour=48; through_hour=48"),
        "{text}"
    );
    assert!(
        text.contains("Immediate: primitive effects applied: 0")
            && text.contains("Explicit option 0 has observed true gate")
            && text.contains("Option(0): primitive effects applied: 1")
            && text.contains("total primitive effects: 1"),
        "{text}"
    );
    assert!(text.contains("Caller observation country_flag DEN DEN_has_foreign_support_flag: supplied=true; resulting=Some(false)"),"{text}");
    assert_eq!(fs::read_to_string(path).unwrap(), observation);
}

#[test]
fn event_observations_accept_ideas_and_points_and_restrict_country() {
    let f = Fixture::new();
    f.write("events/fixture.txt","add_namespace=cli country_event={id=cli.1 is_triggered_only=yes option={country_event={id=cli.2}}} country_event={id=cli.2 is_triggered_only=yes trigger={has_idea=known has_political_power>0} immediate={add_political_power=-1} option={set_country_flag=chosen}}");
    let path = f.0.join("obs.txt");
    let run = |obs: &str| {
        f.write("obs.txt", obs);
        f.run(&[
            "--event-run",
            "0",
            "AAA",
            "1936.2.28",
            "0",
            "0",
            "confirmed",
            "0",
            "--observations",
            path.to_str().unwrap(),
        ])
    };
    let ok = run("country_idea AAA known yes\ncountry_political_power AAA 0.125\n");
    assert!(
        ok.status.success(),
        "stdout={} stderr={}",
        out(&ok),
        err(&ok)
    );
    assert!(out(&ok).contains(
        "Caller observation country_idea AAA known: supplied=true; resulting=Some(true)"
    ));
    assert!(out(&ok).contains(
        "Caller observation country_political_power AAA: supplied=0.125; resulting=Some(-0.875)"
    ));
    for obs in [
        "country_idea BBB known no\n",
        "country_political_power BBB 1\n",
    ] {
        let rejected = run(obs);
        assert!(!rejected.status.success());
        assert!(
            err(&rejected).contains("country observation must target selected country AAA"),
            "{}",
            err(&rejected)
        );
    }
}

#[test]
fn event_explicit_dlc_and_focus_gate_and_selected_tag() {
    let f = Fixture::new();
    f.write("events/fixture.txt","add_namespace=cli country_event={id=cli.1 is_triggered_only=yes option={country_event={id=cli.2}}} country_event={id=cli.2 is_triggered_only=yes trigger={has_dlc=\"Test Pack\" has_completed_focus=chosen} option={set_country_flag=chosen}}");
    let path = f.0.join("obs.txt");
    let run = |obs: &str| {
        f.write("obs.txt", obs);
        f.run(&[
            "--event-run",
            "0",
            "AAA",
            "1936.2.28",
            "0",
            "0",
            "confirmed",
            "0",
            "--observations",
            path.to_str().unwrap(),
        ])
    };
    let ok = run("dlc \"Test Pack\" yes\ncountry_completed_focus AAA chosen yes\n");
    assert!(
        ok.status.success(),
        "stdout={} stderr={}",
        out(&ok),
        err(&ok)
    );
    assert!(out(&ok).contains(
        "Caller observation country_completed_focus AAA chosen: supplied=true; resulting=Some(true)"
    ));
    assert!(out(&ok).contains("Caller observation dlc \"Test Pack\": supplied=true"));
    let bad = run("country_completed_focus BBB chosen yes\n");
    assert!(!bad.status.success());
    assert!(err(&bad).contains("country observation must target selected country AAA"));
    let unknown = run("dlc \"Test Pack\" yes\n");
    assert!(!unknown.status.success());
}
