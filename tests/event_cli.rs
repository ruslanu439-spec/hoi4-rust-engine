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
