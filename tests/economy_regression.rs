use hoi4_data_engine::{
    State, WorldMap,
    economy::{Diagnostic, Economy, EconomyIndex},
    history::{Date, Snapshot, read_state_snapshot},
    production::Catalog,
};
use std::collections::{BTreeMap, BTreeSet};

fn snapshot(rows: &[&str]) -> Snapshot {
    let states: BTreeMap<_, _> = rows
        .iter()
        .map(|text| {
            let state = read_state_snapshot(text, Date(1936, 1, 1)).unwrap();
            (state.id, state)
        })
        .collect();
    let country_tags = BTreeSet::from(["AAA".to_owned(), "BBB".to_owned()]);
    let unknown_owners = states
        .values()
        .filter_map(|state| state.owner.as_ref())
        .filter(|owner| !country_tags.contains(*owner))
        .cloned()
        .collect();
    let deferred_commands = states.values().map(|state| state.deferred_commands).sum();
    Snapshot {
        states,
        country_tags,
        unknown_owners,
        deferred_commands,
    }
}

fn assert_economy(actual: &Economy, expected: &Economy) {
    assert_eq!(actual.countries, expected.countries);
    assert_eq!(actual.global, expected.global);
    assert_eq!(actual.unowned, expected.unowned);
    assert_eq!(actual.diagnostics, expected.diagnostics);
    assert_eq!(actual.deferred_commands, expected.deferred_commands);
}

#[test]
fn state_replacements_match_fresh_aggregation_in_order() {
    const ONE: &str = "state={id=1 resources={steel=10000000000000000} history={owner=AAA buildings={factory=1 10={base=2}}}}";
    const TWO: &str =
        "state={id=2 resources={steel=1 zero=0} history={owner=AAA buildings={factory=0}}}";
    const THREE: &str =
        "state={id=3 resources={steel=1} history={owner=BBB buildings={factory=3}}}";
    const THREE_MOVED: &str =
        "state={id=3 resources={steel=1} history={owner=AAA buildings={factory=3}}}";
    const ONE_LOST: &str = "state={id=1 resources={steel=10000000000000000} history={buildings={factory=1 10={base=2}}}}";
    const TWO_NEW: &str = "state={id=2 resources={steel=5} history={owner=ZZZ buildings={new_factory=8 99={base=4}} if={owner=AAA}}}";
    let initial = snapshot(&[ONE, TWO, THREE]);
    let moved = snapshot(&[ONE, TWO, THREE_MOVED]);
    let lost = snapshot(&[ONE_LOST, TWO, THREE_MOVED]);
    let changed = snapshot(&[ONE_LOST, TWO_NEW, THREE_MOVED]);
    let catalog = Catalog::default();
    let map = BTreeMap::from([
        (
            1,
            State {
                id: 1,
                name: "one".into(),
                provinces: vec![10],
            },
        ),
        (
            2,
            State {
                id: 2,
                name: "two".into(),
                provinces: vec![20],
            },
        ),
        (
            4,
            State {
                id: 4,
                name: "missing".into(),
                provinces: vec![],
            },
        ),
    ]);
    let mut index = EconomyIndex::new(&initial, &catalog, &map).unwrap();
    assert_economy(
        &index.materialize(),
        &Economy::from_snapshot(&initial, &catalog, &map),
    );

    index.replace(&moved.states[&3]).unwrap();
    assert!(index.country("BBB").is_none());
    assert_eq!(index.country("AAA").unwrap().resources["steel"], 1e16);
    assert_economy(
        &index.materialize(),
        &Economy::from_snapshot(&moved, &catalog, &map),
    );

    index.replace(&lost.states[&1]).unwrap();
    assert_eq!(index.country("AAA").unwrap().resources["steel"], 2.0);
    assert_economy(
        &index.materialize(),
        &Economy::from_snapshot(&lost, &catalog, &map),
    );

    index.replace(&changed.states[&2]).unwrap();
    let result = index.materialize();
    assert!(!result.global.resources.contains_key("zero"));
    assert!(!result.countries.contains_key("BBB"));
    assert!(result.diagnostics.contains(&Diagnostic::UnknownOwner {
        state: 2,
        owner: "ZZZ".into()
    }));
    assert_economy(&result, &Economy::from_snapshot(&changed, &catalog, &map));

    index.replace(&initial.states[&2]).unwrap();
    index.replace(&initial.states[&1]).unwrap();
    index.replace(&initial.states[&3]).unwrap();
    assert_economy(
        &index.materialize(),
        &Economy::from_snapshot(&initial, &catalog, &map),
    );
}

#[test]
fn rejects_unknown_state_without_mutation() {
    let initial = snapshot(&["state={id=1 history={owner=AAA}}"]);
    let unknown = snapshot(&["state={id=2 history={owner=BBB}}"]);
    let catalog = Catalog::default();
    let map = BTreeMap::new();
    let mut index = EconomyIndex::new(&initial, &catalog, &map).unwrap();
    assert!(index.replace(&unknown.states[&2]).is_err());
    assert_economy(
        &index.materialize(),
        &Economy::from_snapshot(&initial, &catalog, &map),
    );
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn dated_original_declarations_match_fresh_aggregation() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let map = WorldMap::load(&root).unwrap();
    let catalog = Catalog::load(&root).unwrap();
    let initial = Snapshot::load(&root, Date(1936, 1, 1)).unwrap();
    let later = Snapshot::load(&root, Date(1939, 4, 12)).unwrap();
    let mut index = EconomyIndex::new(&initial, &catalog, &map.states).unwrap();
    let mut changed = 0;
    for (id, state) in &later.states {
        if &initial.states[id] != state {
            index.replace(state).unwrap();
            changed += 1;
        }
    }
    assert!(changed > 0);
    assert_economy(
        &index.materialize(),
        &Economy::from_snapshot(&later, &catalog, &map.states),
    );
    eprintln!("verified {changed} changed states against full rebuild");
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR; release benchmark"]
fn benchmark_original_state_updates_against_full_rebuilds() {
    use std::time::{Duration, Instant};

    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let map = WorldMap::load(&root).unwrap();
    let catalog = Catalog::load(&root).unwrap();
    let initial = Snapshot::load(&root, Date(1936, 1, 1)).unwrap();
    let later = Snapshot::load(&root, Date(1939, 4, 12)).unwrap();
    let changes: Vec<_> = later
        .states
        .iter()
        .filter(|(id, state)| &initial.states[id] != *state)
        .map(|(&id, _)| id)
        .collect();
    assert!(!changes.is_empty());
    let mut init_ms = Vec::new();
    let mut update_ms = Vec::new();
    let mut report_ms = Vec::new();
    let mut full_ms = Vec::new();
    let ms = |duration: Duration| duration.as_secs_f64() * 1000.0;

    for _ in 0..3 {
        // Both paths have parsed data ready before timing. The fresh path owns a
        // separate set of input records so replacing its states need not clone
        // fields in the timed aggregation region.
        let mut fresh_input = Snapshot::load(&root, Date(1936, 1, 1)).unwrap();
        let mut replacements = Snapshot::load(&root, Date(1939, 4, 12)).unwrap();
        let start = Instant::now();
        let mut index = EconomyIndex::new(&initial, &catalog, &map.states).unwrap();
        init_ms.push(ms(start.elapsed()));
        let mut update_time = Duration::ZERO;
        let mut report_time = Duration::ZERO;
        let mut full_time = Duration::ZERO;
        for &id in &changes {
            let replacement = replacements.states.remove(&id).unwrap();
            fresh_input.states.insert(id, replacement).unwrap();

            let start = Instant::now();
            index.replace(&later.states[&id]).unwrap();
            update_time += start.elapsed();

            let start = Instant::now();
            let full = Economy::from_snapshot(&fresh_input, &catalog, &map.states);
            full_time += start.elapsed();

            let start = Instant::now();
            let reported = index.materialize();
            report_time += start.elapsed();

            // Every intermediate result, not just the final one, must match.
            // Comparison and disposal are outside all timed sections.
            assert_economy(&reported, &full);
        }
        update_ms.push(ms(update_time));
        report_ms.push(ms(report_time));
        full_ms.push(ms(full_time));
    }

    let median = |values: &[f64]| {
        let mut sorted = values.to_vec();
        sorted.sort_by(f64::total_cmp);
        sorted[sorted.len() / 2]
    };
    let update_and_report_ms: Vec<_> = update_ms
        .iter()
        .zip(&report_ms)
        .map(|(update, report)| update + report)
        .collect();
    eprintln!(
        "{} observed state changes/repeat, {} intermediate parity checks",
        changes.len(),
        changes.len() * 3
    );
    eprintln!(
        "index init ms: {:?}, median {:.3}",
        init_ms,
        median(&init_ms)
    );
    eprintln!(
        "fresh aggregate ms: {:?}, median {:.3}",
        full_ms,
        median(&full_ms)
    );
    eprintln!(
        "index updates ms: {:?}, median {:.3}",
        update_ms,
        median(&update_ms)
    );
    eprintln!(
        "index report ms: {:?}, median {:.3}",
        report_ms,
        median(&report_ms)
    );
    eprintln!(
        "update+report ms: {:?}, median {:.3}",
        update_and_report_ms,
        median(&update_and_report_ms)
    );
    eprintln!(
        "speedup without report {:.3}x; with report {:.3}x",
        median(&full_ms) / median(&update_ms),
        median(&full_ms) / median(&update_and_report_ms)
    );
}

#[test]
fn runtime_owner_projection_moves_only_explicit_declarations() {
    use hoi4_data_engine::{
        country::CountrySnapshot,
        runtime::{RuntimeAction, RuntimeWorld},
        script::parse,
    };
    let initial = snapshot(&[
        "state={id=7 resources={steel=10} history={owner=AAA buildings={factory=3 70={base=2}}}}",
        "state={id=8 resources={steel=1} history={owner=BBB buildings={factory=1}}}",
    ]);
    let expected = snapshot(&[
        "state={id=7 resources={steel=10} history={owner=BBB buildings={factory=3 70={base=2}}}}",
        "state={id=8 resources={steel=1} history={owner=BBB buildings={factory=1}}}",
    ]);
    let mut world = RuntimeWorld::default();
    for tag in ["AAA", "BBB"] {
        world.insert_country(tag, &CountrySnapshot::default());
    }
    for state in initial.states.values() {
        world.insert_state(state);
    }
    let map = BTreeMap::from([
        (
            7,
            State {
                id: 7,
                name: "seven".into(),
                provinces: vec![70],
            },
        ),
        (
            8,
            State {
                id: 8,
                name: "eight".into(),
                provinces: vec![80],
            },
        ),
    ]);
    let catalog = Catalog::default();
    let base = Economy::from_snapshot(&initial, &catalog, &map);
    assert_economy(
        &Economy::from_runtime(&initial, &catalog, &map, &world).unwrap(),
        &base,
    );
    let effects = parse("transfer_state=7").unwrap();
    assert_eq!(
        world
            .project_literal_state_relations(&[RuntimeAction::Country("BBB", &effects)])
            .unwrap(),
        1
    );
    // A control-only observation of the other state must not move owner totals.
    let control = parse("set_state_controller=8").unwrap();
    assert_eq!(
        world
            .project_literal_state_relations(&[RuntimeAction::Country("AAA", &control)])
            .unwrap(),
        1
    );
    let projected = Economy::from_runtime(&initial, &catalog, &map, &world).unwrap();
    assert_economy(
        &projected,
        &Economy::from_snapshot(&expected, &catalog, &map),
    );
    assert_eq!(projected.global, base.global);
    assert!(projected.country("AAA").is_none());
    assert_eq!(projected.country("BBB").unwrap().resources["steel"], 11.0);
    assert_eq!(
        projected.country("BBB").unwrap().state_buildings["factory"],
        4
    );
    assert_eq!(initial.states[&7].owner.as_deref(), Some("AAA"));
}

#[test]
fn runtime_projection_does_not_fall_back_to_stale_history_owners() {
    use hoi4_data_engine::{country::CountrySnapshot, runtime::RuntimeWorld, triggers::Scope};
    let initial = snapshot(&[
        "state={id=1 resources={steel=1} history={owner=AAA}}",
        "state={id=2 resources={steel=2} history={owner=AAA}}",
        "state={id=3 resources={steel=3} history={owner=AAA}}",
        "state={id=4 resources={steel=4} history={owner=AAA}}",
        "state={id=5 resources={steel=5} history={owner=AAA}}",
    ]);
    let catalog = Catalog::default();
    let map = BTreeMap::new();
    let mut world = RuntimeWorld::default();
    world.insert_country("AAA", &CountrySnapshot::default());
    for id in [2, 3, 4, 5] {
        world.insert_state(&initial.states[&id]);
    }
    world.states.get_mut(&2).unwrap().triggers.state.owner = None;
    world.states.get_mut(&3).unwrap().triggers.scope = Scope::Country;
    world.states.get_mut(&4).unwrap().triggers.state.owner = Some("ZZZ".into());
    world.states.get_mut(&5).unwrap().triggers.state.owner = Some("not-a-tag".into());
    world.insert_state(
        &read_state_snapshot("state={id=99 history={owner=AAA}}", Date(1936, 1, 1)).unwrap(),
    );

    let projected = Economy::from_runtime(&initial, &catalog, &map, &world).unwrap();
    assert_eq!(projected.unowned.state_ids, vec![1, 2, 3, 5]);
    assert_eq!(projected.unowned.resources["steel"], 11.0);
    assert!(projected.country("AAA").is_none());
    assert_eq!(projected.country("ZZZ").unwrap().resources["steel"], 4.0);
    assert_eq!(projected.global.resources["steel"], 15.0);
    for d in [
        Diagnostic::MissingRuntimeState { state: 1 },
        Diagnostic::MissingOwner { state: 2 },
        Diagnostic::InvalidRuntimeStateScope {
            state: 3,
            observed_id: Some(3),
        },
        Diagnostic::RuntimeOwnerScopeUnavailable {
            state: 4,
            owner: "ZZZ".into(),
        },
        Diagnostic::UnknownOwner {
            state: 4,
            owner: "ZZZ".into(),
        },
        Diagnostic::InvalidRuntimeOwner {
            state: 5,
            owner: "not-a-tag".into(),
        },
        Diagnostic::MissingStateHistory { state: 99 },
    ] {
        assert!(
            projected.diagnostics.contains(&d),
            "missing diagnostic {d:?}"
        );
    }
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_runtime_owner_transfer_matches_separate_declared_snapshot() {
    use hoi4_data_engine::{
        runtime::{RuntimeAction, RuntimeWorld},
        script::parse,
    };
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let map = WorldMap::load(&root).unwrap();
    let catalog = Catalog::load(&root).unwrap();
    let initial = Snapshot::load(&root, Date(1936, 1, 1)).unwrap();
    let mut world = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    let base = Economy::from_snapshot(&initial, &catalog, &map.states);
    // An explicitly declared owner can lack a loaded country scope. Compute
    // those cases independently from the expected history and runtime roster,
    // and insist that all their quantities are retained in the complete totals.
    let check_original = |mut actual: Economy,
                          expected: &Economy,
                          declarations: &Snapshot,
                          runtime: &RuntimeWorld| {
        use hoi4_data_engine::triggers::Scope;
        for (tag, facts) in &runtime.countries {
            assert_eq!(facts.triggers.scope, Scope::Country);
            assert_eq!(facts.triggers.country.tag.as_ref(), Some(tag));
        }
        let expected_extra: Vec<_> = declarations
            .states
            .values()
            .filter_map(|state| state.owner.as_ref().map(|owner| (state.id, owner)))
            .filter(|(_, owner)| !runtime.countries.contains_key(*owner))
            .map(|(state, owner)| Diagnostic::RuntimeOwnerScopeUnavailable {
                state,
                owner: owner.clone(),
            })
            .collect();
        let extra: Vec<_> = actual
            .diagnostics
            .iter()
            .filter(|d| matches!(d, Diagnostic::RuntimeOwnerScopeUnavailable { .. }))
            .cloned()
            .collect();
        assert_eq!(extra, expected_extra);
        eprintln!(
            "independently verified {} unavailable owner scopes: {:?}",
            extra.len(),
            extra
        );
        actual
            .diagnostics
            .retain(|d| !matches!(d, Diagnostic::RuntimeOwnerScopeUnavailable { .. }));
        assert_economy(&actual, expected);
    };
    check_original(
        Economy::from_runtime(&initial, &catalog, &map.states, &world).unwrap(),
        &base,
        &initial,
        &world,
    );
    assert_eq!(initial.states[&64].owner.as_deref(), Some("GER"));
    let effect = parse("transfer_state=64").unwrap();
    assert_eq!(
        world
            .project_literal_state_relations(&[RuntimeAction::Country("POL", &effect)])
            .unwrap(),
        1
    );
    let projected = Economy::from_runtime(&initial, &catalog, &map.states, &world).unwrap();
    let mut expected_input = Snapshot::load(&root, Date(1936, 1, 1)).unwrap();
    expected_input.states.get_mut(&64).unwrap().owner = Some("POL".into());
    let expected = Economy::from_snapshot(&expected_input, &catalog, &map.states);
    assert_eq!(projected.global, base.global);
    assert!(!projected.country("GER").unwrap().state_ids.contains(&64));
    assert!(projected.country("POL").unwrap().state_ids.contains(&64));
    assert_eq!(initial.states[&64].owner.as_deref(), Some("GER"));
    check_original(projected, &expected, &expected_input, &world);
}
