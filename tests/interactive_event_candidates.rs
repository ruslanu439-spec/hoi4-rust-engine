use hoi4_data_engine::{
    Province, Raster, State, WorldMap,
    country::CountrySnapshot,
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
fn catalog(calls: &str, definitions: &str) -> Catalog {
    let mut c = Catalog::default();
    assert!(c.add_text("events/candidates.txt".into(), FileKind::Events, &format!("add_namespace=x country_event={{id=x.parent is_triggered_only=yes option={{name=x.parent.a {calls}}}}} {definitions}")));
    c.finish();
    c
}
#[test]
fn candidate_search_exact_source_order_and_bounds() {
    let mut s = fixture(true);
    let c = catalog(
        "FROM={ country_event={id=x.2 days=2} country_event={id=x.2 days=1} country_event={id=x.2 days=3 random_hours=1} country_event={id=x.2a hours=1} country_event={id=x.ambiguous days=1} country_event={id=other.2 days=1} } BBB={country_event={id=x.2 days=4}}",
        "country_event={id=x.2 is_triggered_only=yes option={name=x.2.a add_war_support=0.05}} country_event={id=x.2a is_triggered_only=yes option={name=x.2a.a}} country_event={id=x.ambiguous is_triggered_only=yes} country_event={id=x.ambiguous is_triggered_only=yes}",
    );
    assert!(matches!(
        s.list_event_candidates(&c, "x.2", GameHour(0), 128),
        Err(InteractiveEventError::NoSelectedCountry)
    ));
    s.select_country("AAA").unwrap();
    for query in ["", "x.*", "x 2", &"x".repeat(129)] {
        assert!(matches!(
            s.list_event_candidates(&c, query, GameHour(0), 128),
            Err(InteractiveEventError::InvalidQuery)
        ));
    }
    for limit in [0, 129] {
        assert!(matches!(
            s.list_event_candidates(&c, "x.2", GameHour(0), limit),
            Err(InteractiveEventError::InvalidLimit)
        ));
    }
    assert!(matches!(
        s.list_event_candidates(&c, "x.2", GameHour(1), 128),
        Err(InteractiveEventError::FutureInvocation)
    ));
    let p = s
        .list_event_candidates(&c, "x.2", GameHour(0), 128)
        .unwrap();
    assert_eq!(p.examined, 5);
    assert!(!p.truncated);
    assert_eq!(
        p.candidates
            .iter()
            .map(|x| (x.call_index, x.event_id.as_str(), x.due))
            .collect::<Vec<_>>(),
        vec![
            (0, "x.2", GameHour(48)),
            (1, "x.2", GameHour(24)),
            (3, "x.2a", GameHour(1))
        ]
    );
    for x in &p.candidates {
        let e = s
            .inspect_event_call(&c, x.call_index, GameHour(0), None)
            .unwrap();
        assert_eq!(
            (
                &x.country,
                &x.call_path,
                &x.call_source,
                &x.event_path,
                &x.event_source,
                x.option_count,
                x.due_label
            ),
            (
                &e.country().to_owned(),
                &e.call_path().to_path_buf(),
                e.call_source(),
                &e.event_path().to_path_buf(),
                e.event_source(),
                e.option_count(),
                e.due_label()
            )
        );
    }
    let p = s.list_event_candidates(&c, "x.2", GameHour(0), 1).unwrap();
    assert_eq!(p.examined, 1);
    assert!(p.truncated);
    assert_eq!(p.candidates.len(), 1);
    let p = s
        .list_event_candidates(&c, "x.ambiguous", GameHour(0), 128)
        .unwrap();
    assert_eq!(p.examined, 1);
    assert!(p.candidates.is_empty());
    assert!(!p.truncated);
    assert_eq!(s.inspect_country("AAA").unwrap().war_support, Some(0.1));
    assert_eq!(s.status().clock, GameHour(0));
}
#[test]
fn validation_attempt_bound_and_duplicate_index_rows() {
    let mut s = fixture(true);
    s.select_country("AAA").unwrap();
    let c = catalog(
        &"country_event={id=x.2 random_hours=2} ".repeat(513),
        "country_event={id=x.2 is_triggered_only=yes option={name=x.2.a}}",
    );
    let p = s
        .list_event_candidates(&c, "x.2", GameHour(0), 128)
        .unwrap();
    assert_eq!(p.examined, 512);
    assert!(p.truncated);
    assert!(p.candidates.is_empty());
    let mut c = catalog(
        "country_event={id=x.2 days=2}",
        "country_event={id=x.2 is_triggered_only=yes option={name=x.2.a}}",
    );
    let call = &c.event_calls[0];
    let duplicate = hoi4_data_engine::events::EventCall {
        kind: call.kind,
        target: call.target.clone(),
        source: call.source.clone(),
        delay: hoi4_data_engine::events::DelayMetadata::default(),
    };
    c.event_calls.push(duplicate);
    let p = s
        .list_event_candidates(&c, "x.2", GameHour(0), 128)
        .unwrap();
    assert_eq!(p.examined, 2);
    assert!(p.candidates.is_empty());
    assert!(!p.truncated);
}
#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_denmark_candidate_deterministic_due_and_explicit_projection() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").unwrap());
    let mut s = OriginalMapSession::load(&root, Date(1936, 1, 1), calendar()).unwrap();
    let c = Catalog::load(&root).unwrap();
    s.select_country("DEN").unwrap();
    let p = s
        .list_event_candidates(&c, "denmark_resistance_event.2", GameHour(0), 128)
        .unwrap();
    assert!(!p.truncated);
    let candidates: Vec<_> = p
        .candidates
        .iter()
        .filter(|x| {
            x.event_id == "denmark_resistance_event.2"
                && x.call_path.ends_with("AAT_Denmark.txt")
                && x.due == GameHour(48)
        })
        .collect();
    assert_eq!(candidates.len(), 1);
    let x = candidates[0];
    let e = s
        .inspect_event_call(&c, x.call_index, x.scheduled_at, None)
        .unwrap();
    assert_eq!(e.due(), x.due);
    assert_eq!(s.inspect_country("DEN").unwrap().war_support, Some(0.1));
    s.advance_hours(48, 8).unwrap();
    s.project_confirmed_event(&c, &e, Some(0), Truth::True)
        .unwrap();
    assert_eq!(s.inspect_country("DEN").unwrap().war_support, Some(0.15));
}

#[test]
fn duplicate_actual_source_path_and_slot_are_rejected_even_with_distinct_file_indices() {
    let mut session = fixture(true);
    session.select_country("AAA").unwrap();
    let mut c = Catalog::default();
    let source = "add_namespace=x country_event={id=x.parent is_triggered_only=yes option={name=x.parent.a country_event={id=x.2 days=2}}}";
    for _ in 0..2 {
        assert!(c.add_text("events/duplicate.txt".into(), FileKind::Events, source));
    }
    assert!(c.add_text(
        "events/target.txt".into(),
        FileKind::Events,
        "country_event={id=x.2 is_triggered_only=yes option={name=x.2.a add_war_support=0.05}}"
    ));
    c.finish();
    assert_eq!(c.event_calls.len(), 2);
    assert_ne!(c.event_calls[0].source.file, c.event_calls[1].source.file);
    assert_eq!(
        c.event_calls[0].source.entry_path,
        c.event_calls[1].source.entry_path
    );
    assert_eq!(
        c.files[c.event_calls[0].source.file].path,
        c.files[c.event_calls[1].source.file].path
    );
    for i in 0..2 {
        assert!(
            session
                .inspect_event_call(&c, i, GameHour(0), None)
                .is_err()
        );
    }
    let page = session
        .list_event_candidates(&c, "x.2", GameHour(0), 128)
        .unwrap();
    assert_eq!(page.examined, 2);
    assert!(!page.truncated);
    assert!(page.candidates.is_empty());
    // Duplicate source still refuses the matching row even if the forged
    // second row carries a different target and falls outside the query.
    c.event_calls[1].target = Some("x.other".into());
    let page = session
        .list_event_candidates(&c, "x.2", GameHour(0), 128)
        .unwrap();
    assert_eq!(page.examined, 1);
    assert!(!page.truncated);
    assert!(page.candidates.is_empty());
    let page = session
        .list_event_candidates(&c, "missing", GameHour(0), 128)
        .unwrap();
    assert_eq!(page.examined, 0);
    assert!(!page.truncated);
    assert!(page.candidates.is_empty());
}
