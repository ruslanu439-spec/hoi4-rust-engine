use hoi4_data_engine::{
    Province, Raster, State, WorldMap,
    country::CountrySnapshot,
    event_runtime::EventProjectionError,
    events::{Catalog, FileKind},
    history::{Date, Snapshot, read_state_snapshot},
    interactive::{InteractiveEventError, OriginalMapSession},
    map_preview::CountryPalette,
    navigation::NavigationGraph,
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    topology::Topology,
    triggers::Truth,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::PathBuf,
};
fn calendar() -> CivilCalendar {
    CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap()
}
fn fixture(known: bool) -> OriginalMapSession {
    let map = WorldMap {
        provinces: BTreeMap::from([(
            1,
            Province {
                id: 1,
                rgb: [1, 2, 3],
                kind: "land".into(),
                coastal: false,
                terrain: "plains".into(),
                continent: 1,
            },
        )]),
        states: BTreeMap::from([(
            7,
            State {
                id: 7,
                name: "fixture".into(),
                provinces: vec![1],
            },
        )]),
        province_to_state: HashMap::from([(1, 7)]),
        raster: Raster {
            width: 1,
            height: 1,
            colors: vec![[1, 2, 3]],
        },
        pixels_by_province: HashMap::from([(1, 1)]),
        unknown_colors: HashMap::new(),
        warnings: vec![],
    };
    let history = Snapshot {
        states: BTreeMap::from([(
            7,
            read_state_snapshot("state={id=7 history={owner=AAA}}", Date(1936, 1, 1)).unwrap(),
        )]),
        country_tags: BTreeSet::from(["AAA".into(), "BBB".into()]),
        unknown_owners: BTreeSet::new(),
        deferred_commands: 0,
    };
    let mut w = RuntimeWorld::default();
    for tag in ["AAA", "BBB"] {
        let mut snapshot = CountrySnapshot::default();
        if known && tag == "AAA" {
            snapshot
                .explicit
                .insert("set_war_support".into(), "0.1".into());
        }
        w.insert_country(tag, &snapshot);
    }
    for state in history.states.values() {
        w.insert_state(state);
    }
    let topology = Topology {
        physical_borders: BTreeMap::new(),
        special_links: vec![],
        railways: vec![],
        supply_nodes: vec![],
        warnings: vec![],
    };
    let nav = NavigationGraph::from_topology([1], &topology, BTreeMap::new()).unwrap();
    let session =
        OriginalMapSession::from_parts(map, history, w, nav, CountryPalette::default(), calendar())
            .unwrap();
    session
}
fn catalog(delay: u64, reward: &str) -> Catalog {
    catalog_with_parent(delay, reward, "FROM", "")
}
fn catalog_with_parent(delay: u64, reward: &str, parent: &str, child: &str) -> Catalog {
    let mut c = Catalog::default();
    assert!(c.add_text("events/fixture.txt".into(), FileKind::Events, &format!("add_namespace=x country_event={{id=x.1 is_triggered_only=yes option={{name=x.1.a {parent}={{{child} country_event={{id=x.2 days={delay}}}}}}}}} country_event={{id=x.2 is_triggered_only=yes trigger={{date>1936.1.1}} option={{name=x.2.a {reward}}} option={{name=x.2.b add_war_support=0.1}}}}")));
    c.finish();
    c
}
fn call(c: &Catalog) -> usize {
    c.event_calls
        .iter()
        .position(|c| c.target.as_deref() == Some("x.2"))
        .unwrap()
}
#[test]
fn event_selection_due_source_country_and_replay_are_checked() {
    let mut s = fixture(true);
    let c = catalog(2, "add_war_support=0.05");
    assert!(
        s.inspect_event_call(&c, call(&c), GameHour(0), None)
            .is_err()
    );
    s.select_country("AAA").unwrap();
    let e = s
        .inspect_event_call(&c, call(&c), GameHour(0), None)
        .unwrap();
    assert_eq!(e.due(), GameHour(48));
    assert!(
        s.project_confirmed_event(&c, &e, Some(0), Truth::True)
            .is_err()
    );
    s.advance_hours(48, 8).unwrap();
    s.select_country("BBB").unwrap();
    assert!(
        s.project_confirmed_event(&c, &e, Some(0), Truth::True)
            .is_err()
    );
    s.select_country("AAA").unwrap();
    for replacement in [
        catalog(2, "add_war_support=0.3"),
        catalog(3, "add_war_support=0.05"),
    ] {
        assert_eq!(
            s.project_confirmed_event(&replacement, &e, Some(0), Truth::True),
            Err(InteractiveEventError::StaleSelection)
        );
    }
    assert!(
        s.project_confirmed_event(&c, &e, Some(0), Truth::Unknown)
            .is_err()
    );
    assert!(
        s.project_confirmed_event(&c, &e, Some(9), Truth::True)
            .is_err()
    );
    assert_eq!(s.inspect_country("AAA").unwrap().war_support, Some(0.1));
    let r = s
        .project_confirmed_event(&c, &e, Some(0), Truth::True)
        .unwrap();
    assert_eq!(
        (r.event_id.as_str(), r.applied, r.due),
        ("x.2", 1, GameHour(48))
    );
    assert_eq!(s.inspect_country("AAA").unwrap().war_support, Some(0.15));
    assert!(
        s.project_confirmed_event(&c, &e, Some(1), Truth::True)
            .is_err()
    );
    assert_eq!(s.status().clock, GameHour(48));
    s.advance_hours(1, 8).unwrap();
    assert!(
        s.project_confirmed_event(&c, &e, Some(0), Truth::True)
            .is_err()
    );
    assert_eq!(s.inspect_country("AAA").unwrap().war_support, Some(0.15));
}
#[test]
fn unknown_and_unsupported_event_projection_do_not_commit_prefix() {
    for (known, reward) in [
        (false, "set_global_flag=bad add_war_support=0.05"),
        (
            true,
            "set_global_flag=bad add_war_support=0.05 unsupported_fixture=yes",
        ),
    ] {
        let mut s = fixture(known);
        let c = catalog(2, reward);
        s.select_country("AAA").unwrap();
        let e = s
            .inspect_event_call(&c, call(&c), GameHour(0), None)
            .unwrap();
        s.advance_hours(48, 8).unwrap();
        assert!(matches!(
            s.project_confirmed_event(&c, &e, Some(0), Truth::True),
            Err(InteractiveEventError::Native(
                EventProjectionError::Halt { .. }
            ))
        ));
        assert!(!s.world().global_flags.contains_key("bad"));
        assert_eq!(
            s.inspect_country("AAA").unwrap().war_support,
            if known { Some(0.1) } else { None }
        );
        assert_eq!(s.status().clock, GameHour(48));
    }
}
#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_denmark_selected_explicit_dated_event() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").unwrap());
    let mut s = OriginalMapSession::load(&root, Date(1936, 1, 1), calendar()).unwrap();
    let c = Catalog::load(&root).unwrap();
    s.select_country("DEN").unwrap();
    let candidates: Vec<_> = c
        .event_calls
        .iter()
        .enumerate()
        .filter(|(_, call)| {
            call.target.as_deref() == Some("denmark_resistance_event.2")
                && c.files[call.source.file].path.ends_with("AAT_Denmark.txt")
        })
        .filter_map(|(i, _)| s.inspect_event_call(&c, i, GameHour(0), None).ok())
        .filter(|e| e.due() == GameHour(48))
        .collect();
    assert_eq!(candidates.len(), 1);
    let e = &candidates[0];
    assert_eq!(s.inspect_country("DEN").unwrap().war_support, Some(0.1));
    assert!(
        s.project_confirmed_event(&c, e, Some(0), Truth::True)
            .is_err()
    );
    s.advance_hours(48, 8).unwrap();
    let r = s
        .project_confirmed_event(&c, e, Some(0), Truth::True)
        .unwrap();
    assert_eq!(
        (r.event_id.as_str(), r.applied, r.due),
        ("denmark_resistance_event.2", 1, GameHour(48))
    );
    assert_eq!(s.inspect_country("DEN").unwrap().war_support, Some(0.15));
    assert!(
        s.project_confirmed_event(&c, e, Some(0), Truth::True)
            .is_err()
    );
    assert_eq!(s.status().clock, GameHour(48));
}

#[test]
fn known_literal_recipient_cannot_be_overridden_by_caller_selection() {
    let mut s = fixture(true);
    let c = catalog_with_parent(2, "set_global_flag=done", "BBB", "");
    s.select_country("AAA").unwrap();
    assert!(
        s.inspect_event_call(&c, call(&c), GameHour(0), None)
            .is_err()
    );
    s.select_country("BBB").unwrap();
    let e = s
        .inspect_event_call(&c, call(&c), GameHour(0), None)
        .unwrap();
    s.advance_hours(48, 8).unwrap();
    assert_eq!(
        s.project_confirmed_event(&c, &e, Some(0), Truth::True)
            .unwrap()
            .scope,
        hoi4_data_engine::event_runtime::EventScope::Country("BBB".into())
    );
    assert_eq!(s.world().global_flags.get("done"), Some(&true));
}
