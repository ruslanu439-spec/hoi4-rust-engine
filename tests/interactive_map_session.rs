use hoi4_data_engine::{
    Province, Raster, State, WorldMap,
    country::CountrySnapshot,
    history::{Date, Snapshot, read_state_snapshot},
    interactive::OriginalMapSession,
    map_preview::CountryPalette,
    navigation::{NavigationGraph, PathLayer},
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    topology::Topology,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::PathBuf,
};
fn calendar() -> CivilCalendar {
    CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap()
}
fn fixture() -> OriginalMapSession {
    let colors = [[1, 0, 0], [2, 0, 0], [3, 0, 0]];
    let map = WorldMap {
        provinces: (1..=3)
            .map(|id| {
                (
                    id,
                    Province {
                        id,
                        rgb: colors[id as usize - 1],
                        kind: "land".into(),
                        coastal: false,
                        terrain: "plains".into(),
                        continent: 1,
                    },
                )
            })
            .collect(),
        states: BTreeMap::from([
            (
                10,
                State {
                    id: 10,
                    name: "First".into(),
                    provinces: vec![1, 2],
                },
            ),
            (
                20,
                State {
                    id: 20,
                    name: "Second".into(),
                    provinces: vec![3],
                },
            ),
        ]),
        province_to_state: HashMap::from([(1, 10), (2, 10), (3, 20)]),
        raster: Raster {
            width: 4,
            height: 2,
            colors: vec![
                colors[0], colors[0], colors[1], colors[2], colors[0], colors[1], colors[1],
                colors[2],
            ],
        },
        pixels_by_province: HashMap::from([(1, 3), (2, 3), (3, 2)]),
        unknown_colors: HashMap::new(),
        warnings: vec![],
    };
    let history = Snapshot {
        states: BTreeMap::from([
            (
                10,
                read_state_snapshot(
                    "state={id=10 manpower=120 state_category=town history={owner=AAA}}",
                    Date(1936, 1, 1),
                )
                .unwrap(),
            ),
            (
                20,
                read_state_snapshot("state={id=20 history={owner=BBB}}", Date(1936, 1, 1)).unwrap(),
            ),
        ]),
        country_tags: BTreeSet::from(["AAA".into(), "BBB".into()]),
        unknown_owners: BTreeSet::new(),
        deferred_commands: 0,
    };
    let mut runtime = RuntimeWorld::default();
    for tag in ["AAA", "BBB"] {
        runtime.insert_country(tag, &CountrySnapshot::default());
    }
    for state in history.states.values() {
        runtime.insert_state(state);
    }
    let topology = Topology {
        physical_borders: BTreeMap::from([((1, 2), 2), ((2, 3), 2)]),
        special_links: vec![],
        railways: vec![],
        supply_nodes: vec![],
        warnings: vec![],
    };
    let nav = NavigationGraph::from_topology([1, 2, 3], &topology, BTreeMap::new()).unwrap();
    OriginalMapSession::from_parts(
        map,
        history,
        runtime,
        nav,
        CountryPalette::default(),
        calendar(),
    )
    .unwrap()
}
#[test]
fn verified_click_country_selection_and_static_route_clock_are_bounded() {
    let mut s = fixture();
    assert_eq!(s.map_dimensions(), (4, 2));
    assert_eq!(s.country_tags(), vec!["AAA", "BBB"]);
    assert_eq!(s.select_country("AAA").unwrap().declared_owned_states, 1);
    assert!(s.select_country("ZZZ").is_err());
    assert_eq!(s.status().selected_country.as_deref(), Some("AAA"));
    let click = s.click_province(2, 0).unwrap();
    assert_eq!(
        (
            click.id,
            click.state_id,
            click.owner.as_deref(),
            click.category.as_deref(),
            click.state_manpower
        ),
        (2, Some(10), Some("AAA"), Some("town"), Some(120))
    );
    assert!(s.click_province(4, 0).is_err());
    assert_eq!(s.status().selected_province, Some(2));
    let bmp = s.render_map_bmp().unwrap();
    assert_eq!(&bmp[..2], b"BM");
    assert!(s.start_route(1, 3, PathLayer::Physical, 0).is_err());
    assert!(
        s.start_explicit_route(PathLayer::Physical, &[1, 3], &[2])
            .is_err()
    );
    let path = s.start_route(1, 3, PathLayer::Physical, 2).unwrap();
    assert_eq!(path.provinces, vec![1, 2, 3]);
    assert!(path.points.iter().all(Option::is_some));
    assert!(s.start_route(3, 1, PathLayer::Physical, 1).is_err());
    let a = s.advance_to(GameHour(4), 1).unwrap();
    assert_eq!(a.clock, GameHour(2));
    assert!(!a.reached_horizon);
    assert_eq!(a.arrivals.len(), 1);
    assert_eq!(s.status().route.unwrap().last_arrived_province, 2);
    assert!(s.advance_to(GameHour(1), 1).is_err());
    assert_eq!(s.status().clock, GameHour(2));
    let a = s.advance_to(GameHour(4), 1).unwrap();
    assert!(a.reached_horizon);
    assert_eq!(a.arrivals[0].to, 3);
    assert_eq!(a.route_complete, Some(true));
    assert_eq!(s.advance_hours(24, 8).unwrap().clock, GameHour(28));
    assert_eq!(s.status().label.date, DateLabel::new(1936, 1, 2));
    assert!(s.advance_hours(0, 1).is_err());
    assert!(s.advance_hours(u64::MAX, 1).is_err());
    assert_eq!(s.status().clock, GameHour(28));
    s.clear_route();
    assert!(s.status().route.is_none());
    assert_eq!(
        s.world().states[&10].triggers.state.owner.as_deref(),
        Some("AAA")
    );
    assert_eq!(
        s.world().states[&20].triggers.state.owner.as_deref(),
        Some("BBB")
    );
}
#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn actual_original_map_click_and_caller_planned_rail_route_smoke() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").unwrap());
    let mut s = OriginalMapSession::load(&root, Date(1936, 1, 1), calendar()).unwrap();
    assert_eq!(s.map_dimensions(), (5632, 2048));
    assert!(s.select_country("GER").is_ok());
    let p = s.inspect_province(6402).unwrap();
    assert_eq!((p.state_id, p.owner.as_deref()), (Some(5), Some("GER")));
    let (x, y) = p.hit_pixel.unwrap();
    assert_eq!(s.click_province(x, y).unwrap().id, 6402);
    let p = s.inspect_province(362).unwrap();
    assert_eq!((p.state_id, p.owner.as_deref()), (Some(85), Some("POL")));
    let r = s
        .start_explicit_route(PathLayer::Rail, &[6402, 3380, 362], &[3, 2])
        .unwrap();
    assert_eq!(r.provinces, vec![6402, 3380, 362]);
    let first = s.advance_to(GameHour(5), 1).unwrap();
    assert_eq!(first.clock, GameHour(3));
    assert_eq!(first.arrivals[0].to, 3380);
    let last = s.advance_to(GameHour(5), 1).unwrap();
    assert_eq!(last.clock, GameHour(5));
    assert_eq!(last.arrivals[0].to, 362);
    assert_eq!(s.status().route.unwrap().last_arrived_province, 362);
    assert_eq!(
        s.inspect_province(362).unwrap().owner.as_deref(),
        Some("POL")
    );
    let bmp = s.render_map_bmp().unwrap();
    assert_eq!(&bmp[..2], b"BM");
}
