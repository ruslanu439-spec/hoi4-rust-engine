use hoi4_data_engine::{scheduler::GameHour, timeline::Timeline};

#[test]
fn chronological_and_stable_across_pauses() {
    let mut t=Timeline::from_text("country SKY\n10 SKY multiply_variable={x=3}\n0 SKY set_variable={x=2}\n10 SKY add_to_variable={x=1}").unwrap();
    assert_eq!(t.advance_to(GameHour(9)).unwrap()[0].line, 3);
    assert_eq!(t.pending(), 2);
    assert!(t.advance_to(GameHour(8)).is_err());
    assert_eq!(t.now(), GameHour(9));
    assert_eq!(t.advance_to(GameHour(10)).unwrap().len(), 2);
    assert_eq!(t.world().countries["SKY"].variables["x"], 7.);
    assert!(t.advance_to(GameHour(10)).unwrap().is_empty());
}
#[test]
fn failed_action_is_atomic_and_stops_the_run() {
    let mut t=Timeline::from_text("country SKY\n1 SKY set_variable={x=2}\n2 SKY set_variable={x=5} bogus=yes\n3 SKY set_variable={x=9}").unwrap();
    let e = t.advance_to(GameHour(5)).unwrap_err();
    assert!(e.contains("line 3"));
    assert_eq!(t.advance_to(GameHour(6)).unwrap_err(), e);
    assert_eq!(t.now(), GameHour(2));
    assert_eq!(t.world().countries["SKY"].variables["x"], 2.);
}
#[test]
fn invalid_input_rejected_before_execution() {
    for bad in [
        "country SKY\ncountry SKY",
        "state 0",
        "0 SKY bogus=yes",
        "state 1\n1 1 # empty",
        "country BAY\n4 BAY if={",
        "state 2\n-1 2 set_state_flag=x",
    ] {
        assert!(Timeline::from_text(bad).is_err(), "{bad}");
    }
}
#[test]
fn bay_runs_with_isolated_scopes() {
    let mut t = Timeline::from_text(include_str!("../examples/bay.txt")).unwrap();
    assert_eq!(t.advance_to(GameHour(24)).unwrap().len(), 8);
    assert_eq!(t.world().countries["BAY"].variables["stock"], 9.);
    assert_eq!(t.world().countries["RIV"].variables["stock"], 13.);
    assert!(t.world().states[&7].state_flags["port_ready"]);
    assert_eq!(t.pending(), 0);
}

#[test]
fn timeline_starts_from_loaded_world_without_replacing_roster() {
    use hoi4_data_engine::{
        country::read_country_snapshot,
        history::{Date, read_state_snapshot},
        runtime::RuntimeWorld,
    };
    let date = Date(1936, 1, 1);
    let mut world = RuntimeWorld::default();
    world.insert_country(
        "GER",
        &read_country_snapshot("set_variable={x=4} set_country_flag=initial", date).unwrap(),
    );
    world.insert_state(&read_state_snapshot("state={id=64 history={owner=GER}}", date).unwrap());
    let mut timeline = Timeline::from_world(
        world,
        "1 GER add_to_variable={x=3}\n2 64 if={limit={is_owned_by=GER} set_state_flag=done}",
    )
    .unwrap();
    assert_eq!(timeline.advance_to(GameHour(2)).unwrap().len(), 2);
    assert_eq!(timeline.world().countries["GER"].variables["x"], 7.0);
    assert!(timeline.world().countries["GER"].triggers.country.flags["initial"]);
    assert!(timeline.world().states[&64].state_flags["done"]);
}

#[test]
fn loaded_world_rejects_declarations_and_unknown_targets() {
    use hoi4_data_engine::runtime::RuntimeWorld;
    for source in ["country GER", "state 7", "1 GER set_country_flag=test"] {
        assert!(Timeline::from_world(RuntimeWorld::default(), source).is_err());
    }
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn timeline_runs_against_original_1936_roster() {
    use hoi4_data_engine::{history::Date, runtime::RuntimeWorld};
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let world = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    let mut t = Timeline::from_world(world, "0 GER if={limit={tag=GER} set_country_flag=rust_timeline_regression}\n24 64 if={limit={is_owned_by=GER} set_state_flag=rust_timeline_regression}").unwrap();
    assert_eq!(t.advance_to(GameHour(24)).unwrap().len(), 2);
    assert_eq!(t.world().countries.len(), 364);
    assert_eq!(t.world().states.len(), 1081);
    assert!(t.world().countries["GER"].triggers.country.flags["rust_timeline_regression"]);
    assert!(
        !t.world().countries["FRA"]
            .triggers
            .country
            .flags
            .contains_key("rust_timeline_regression")
    );
    assert!(t.world().states[&64].state_flags["rust_timeline_regression"]);
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_timeline_cli_reports_explicit_actions() {
    let root = std::env::var_os("HOI4_DIR").expect("set HOI4_DIR");
    let script =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/original_1936.txt");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
        .arg(root)
        .arg("--timeline")
        .arg(script)
        .arg("24")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Original timeline: 364 countries, 1081 states"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Hour 24: 2 actions applied, 0 pending"),
        "{stdout}"
    );
}

#[test]
fn recurring_timeline_keeps_one_pending_entry_per_series_and_includes_endpoint() {
    let mut t=Timeline::from_text("country SKY\n0 SKY set_variable={x=0}\nevery 24 0 72 SKY add_to_variable={x=1}\n24 SKY add_to_variable={x=10}").unwrap();
    assert_eq!(t.pending(), 3);
    let a = t.advance_to(GameHour(0)).unwrap();
    assert_eq!(a.iter().map(|r| r.line).collect::<Vec<_>>(), vec![2, 3]);
    assert_eq!(t.pending(), 2);
    let b = t.advance_to(GameHour(24)).unwrap();
    assert_eq!(b.iter().map(|r| r.line).collect::<Vec<_>>(), vec![4, 3]);
    assert_eq!(t.world().countries["SKY"].variables["x"], 12.0);
    assert_eq!(t.advance_to(GameHour(72)).unwrap().len(), 2);
    assert_eq!(t.world().countries["SKY"].variables["x"], 14.0);
    assert_eq!(t.pending(), 0);
}

#[test]
fn invalid_recurrences_fail_before_run_and_overflow_does_not_wrap() {
    for script in [
        "every 0 0 1 SKY set_country_flag=x",
        "every 1 2 1 SKY set_country_flag=x",
        "every 1 0 1 FRA set_country_flag=x",
        "every bad 0 1 SKY set_country_flag=x",
    ] {
        assert!(
            Timeline::from_text(&format!("country SKY\n{script}")).is_err(),
            "{script}"
        );
    }
    let mut t = Timeline::from_text(
        "country SKY\nevery 2 18446744073709551614 18446744073709551615 SKY set_country_flag=x",
    )
    .unwrap();
    assert_eq!(t.advance_to(GameHour(u64::MAX)).unwrap().len(), 1);
    assert_eq!(t.pending(), 0);
}

#[test]
fn recurring_failure_rolls_back_without_requeue() {
    let mut t = Timeline::from_text(
        "country SKY\n0 SKY set_variable={x=1}\nevery 1 1 9 SKY add_to_variable={x=1} unknown=yes",
    )
    .unwrap();
    assert!(t.advance_to(GameHour(9)).unwrap_err().contains("line 3"));
    assert_eq!(t.world().countries["SKY"].variables["x"], 1.0);
    assert_eq!(t.pending(), 0);
    assert!(t.advance_to(GameHour(10)).is_err());
}

#[test]
fn budgeted_advancement_resumes_same_hour_without_skipping_or_replaying() {
    let mut t=Timeline::from_text("country SKY\n0 SKY set_variable={x=0}\n2 SKY add_to_variable={x=1}\n2 SKY multiply_variable={x=2}\nevery 1 3 5 SKY add_to_variable={x=1}").unwrap();
    let batch = t.advance_budgeted(GameHour(5), 2).unwrap();
    assert_eq!(
        batch.receipts.iter().map(|r| r.line).collect::<Vec<_>>(),
        vec![2, 3]
    );
    assert!(!batch.reached_end);
    assert_eq!(t.now(), GameHour(2));
    assert_eq!(t.next_hour(), Some(GameHour(2)));
    let batch = t.advance_budgeted(GameHour(5), 2).unwrap();
    assert_eq!(
        batch.receipts.iter().map(|r| r.line).collect::<Vec<_>>(),
        vec![4, 5]
    );
    assert!(!batch.reached_end);
    assert_eq!(t.now(), GameHour(3));
    assert!(t.advance_budgeted(GameHour(5), 0).is_err());
    assert_eq!(t.now(), GameHour(3));
    let batch = t.advance_budgeted(GameHour(5), 2).unwrap();
    assert!(batch.reached_end);
    assert_eq!(batch.receipts.len(), 2);
    assert_eq!(t.now(), GameHour(5));
    assert_eq!(t.world().countries["SKY"].variables["x"], 5.0);
}
#[test]
fn budgeted_advancement_advances_over_idle_time_and_stops_on_failure() {
    let mut t = Timeline::from_text(
        "country SKY\n1 SKY set_variable={x=1}\n10 SKY set_variable={x=2} bogus=yes",
    )
    .unwrap();
    let batch = t.advance_budgeted(GameHour(9), 1).unwrap();
    assert!(batch.reached_end);
    assert_eq!(t.now(), GameHour(9));
    assert!(
        t.advance_budgeted(GameHour(10), 1)
            .unwrap_err()
            .contains("line 3")
    );
    assert_eq!(t.world().countries["SKY"].variables["x"], 1.0);
    assert!(t.advance_budgeted(GameHour(11), 10).is_err());
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_cli_streams_across_more_than_one_action_budget() {
    let root = std::env::var_os("HOI4_DIR").expect("set HOI4_DIR");
    let p = std::env::temp_dir().join(format!(
        "hoi4-timeline-batches-{}-{}.txt",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(
        &p,
        "0 GER set_variable={x=0}\nevery 1 1 5000 GER add_to_variable={x=1}\n",
    )
    .unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_hoi4-data-engine"))
        .arg(root)
        .arg("--timeline")
        .arg(&p)
        .arg("5000")
        .output();
    std::fs::remove_file(p).unwrap();
    let output = output.unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Hour 5000: 5001 actions applied, 0 pending"));
    assert_eq!(
        stdout
            .lines()
            .filter(|line| line.starts_with("  hour "))
            .count(),
        5001
    );
}

#[test]
fn literal_relation_actions_are_explicit_and_atomic() {
    use hoi4_data_engine::{script::parse, triggers::Truth};
    let mut t = Timeline::from_text("country AAA\ncountry BBB\nstate 7\nrelation 1 AAA set_state_controller=7\nrelation 2 7 set_state_owner_to=BBB\n3 AAA if={limit={controls_state=7} set_country_flag=observed}\nrelation 4 BBB transfer_state=7\nrelation 5 AAA transfer_state=7 set_state_controller=999\n").unwrap();
    assert_eq!(t.advance_to(GameHour(3)).unwrap().len(), 3);
    assert_eq!(
        t.world().eval_state(7, &parse("is_owned_by=BBB").unwrap()),
        Truth::True
    );
    assert_eq!(
        t.world().eval_country(
            "AAA",
            &parse("controls_state=7 has_country_flag=observed").unwrap()
        ),
        Truth::True
    );
    assert_eq!(
        t.advance_budgeted(GameHour(4), 1).unwrap().receipts[0].applied,
        1
    );
    assert_eq!(
        t.world()
            .eval_country("AAA", &parse("controls_state=7").unwrap()),
        Truth::False
    );
    assert_eq!(
        t.world()
            .eval_country("BBB", &parse("controls_state=7").unwrap()),
        Truth::True
    );
    assert!(t.advance_to(GameHour(5)).unwrap_err().contains("relation"));
    assert_eq!(
        t.world().eval_state(7, &parse("is_owned_by=BBB").unwrap()),
        Truth::True
    );
    assert_eq!(
        t.world()
            .eval_country("BBB", &parse("controls_state=7").unwrap()),
        Truth::True
    );
    assert!(
        Timeline::from_text("country AAA\nstate 7\n1 AAA transfer_state=7")
            .unwrap()
            .advance_to(GameHour(1))
            .is_err()
    );
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_world_projects_two_literal_relation_occurrences() {
    use hoi4_data_engine::{history::Date, runtime::RuntimeWorld, script::parse, triggers::Truth};
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let world = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    let original_owner = world.states[&28].triggers.state.owner.clone();
    let mut t=Timeline::from_world(world,"relation 1 FRA set_state_controller=28\n2 FRA if={limit={controls_state=28} set_country_flag=observed_control}\nrelation 3 DEN transfer_state=99\n4 99 if={limit={is_owned_by=DEN} set_state_flag=observed_owner}\n").unwrap();
    assert_eq!(t.advance_to(GameHour(4)).unwrap().len(), 4);
    assert_eq!(t.world().states[&28].triggers.state.owner, original_owner);
    assert_eq!(
        t.world().eval_country(
            "FRA",
            &parse("controls_state=28 has_country_flag=observed_control").unwrap()
        ),
        Truth::True
    );
    assert_eq!(
        t.world().eval_state(99, &parse("is_owned_by=DEN").unwrap()),
        Truth::True
    );
    assert_eq!(
        t.world().states[&99].state_flags.get("observed_owner"),
        Some(&true)
    );
    assert_eq!(
        t.world()
            .eval_country("DEN", &parse("controls_state=99").unwrap()),
        Truth::True
    );
}

#[test]
fn shared_global_observation_is_visible_to_timeline_without_becoming_local_state() {
    use hoi4_data_engine::{country::CountrySnapshot, runtime::RuntimeWorld};
    let mut world = RuntimeWorld::default();
    world.insert_country("AAA", &CountrySnapshot::default());
    world.insert_country("BBB", &CountrySnapshot::default());
    world.global_flags.insert("known_global".into(), true);
    world.global_flags.insert("known_absent".into(), false);
    let mut t=Timeline::from_world(world,"1 AAA if={limit={has_global_flag=known_global} set_variable={x=1}}\n2 BBB if={limit={NOT={has_global_flag=known_absent}} set_variable={x=2}}\n3 AAA add_to_variable={x=4} if={limit={has_global_flag=unobserved} set_variable={x=9}}\n").unwrap();
    assert_eq!(t.advance_to(GameHour(2)).unwrap().len(), 2);
    assert_eq!(t.world().countries["AAA"].variables["x"], 1.0);
    assert_eq!(t.world().countries["BBB"].variables["x"], 2.0);
    assert!(t.advance_to(GameHour(3)).is_err());
    assert_eq!(t.world().countries["AAA"].variables["x"], 1.0);
    assert_eq!(t.world().global_flags.get("known_global"), Some(&true));
    assert_eq!(t.world().global_flags.get("known_absent"), Some(&false));
    assert!(!t.world().global_flags.contains_key("unobserved"));
    assert!(
        !t.world().countries["AAA"]
            .triggers
            .country
            .flags
            .contains_key("known_global")
    );
}
