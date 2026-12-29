use hoi4_data_engine::{
    WorldMap,
    country::{CountryDataset, read_country_snapshot},
    history::Date,
    navigation::{MovementError, NavigationGraph, PathLayer},
    topology::Topology,
    units::*,
};
use std::{collections::BTreeMap, path::PathBuf};

fn fixture() -> (CountryDataset, UnitsDataset) {
    let mut countries = CountryDataset::default();
    for tag in ["AAA", "BBB"] {
        countries.snapshots.insert(
            tag.into(),
            read_country_snapshot("oob=shared", Date(1936, 1, 1)).unwrap(),
        );
    }
    let mut units = UnitsDataset::default();
    units.history.insert("shared".into(),parse_history_file("shared.txt".into(),"division_template={name=Good} units={division={name=First location=1 division_template=Good} division={name=Second location=1 division_template=Good}} if={limit={has_dlc=X} units={division={location=1 division_template=Good}}}").unwrap());
    (countries, units)
}
fn graph() -> NavigationGraph {
    let topology = Topology {
        physical_borders: BTreeMap::from([((1, 2), 3), ((2, 3), 5)]),
        special_links: vec![],
        railways: vec![],
        supply_nodes: vec![],
        warnings: vec![],
    };
    NavigationGraph::from_topology([1, 2, 3], &topology, BTreeMap::new()).unwrap()
}
fn select<'a>(
    p: &DivisionPlacement<'a>,
    route: &[u32],
    hours: &[u64],
    start_hour: u64,
) -> UnitMovementSelection<'a> {
    UnitMovementSelection {
        placement: *p,
        layer: PathLayer::Physical,
        route: route.to_vec(),
        travel_hours: hours.to_vec(),
        start_hour,
    }
}

#[test]
fn stable_caller_tie_order_and_budgeted_resume_keep_distinct_source_paths() {
    let (countries, units) = fixture();
    let OobResolution::Projected(oob) =
        units.project_country_oob(&countries, "AAA", OobCommand::Oob, "shared")
    else {
        panic!("no explicit fixture")
    };
    let index = oob.project_division_placements([1, 2, 3]);
    let first = index
        .placement_by_path(&index.placements()[0].declaration().path)
        .unwrap();
    let second = index
        .placement_by_path(&index.placements()[1].declaration().path)
        .unwrap();
    assert_ne!(first.declaration().path, second.declaration().path);
    assert_eq!((first.province(), second.province()), (1, 1));
    let g = graph();
    // Reversed caller ordering versus source-file order, deliberately tied arrivals.
    let selections = vec![
        select(second, &[1, 2, 3], &[2, 3], 0),
        select(first, &[1, 2, 1], &[1, 3], 1),
    ];
    let mut roster = UnitMovementRoster::new(&g, selections.clone()).unwrap();
    assert_eq!(roster.clock(), 0);
    assert_eq!(roster.pending_routes(), 2);
    assert_eq!(roster.next_arrival_hour(), Some(2));
    assert_eq!(roster.len(), 2);
    assert!(roster.advance_budgeted(5, 0).is_err());
    assert_eq!(roster.clock(), 0);
    let mut log = Vec::new();
    for (selection, hour, to, complete) in [
        (0, 2, 2, false),
        (1, 2, 2, false),
        (0, 5, 3, false),
        (1, 5, 1, true),
    ] {
        let batch = roster.advance_budgeted(5, 1).unwrap();
        assert_eq!(batch.receipts.len(), 1);
        assert_eq!(
            (batch.clock, batch.reached_horizon, batch.roster_complete),
            (hour, complete, complete)
        );
        let receipt = batch.receipts[0];
        assert_eq!(receipt.selection, selection);
        assert_eq!(
            (receipt.arrival.arrive_hour, receipt.arrival.to),
            (hour, to)
        );
        assert_eq!(receipt.source.selected_country_tag, "AAA");
        assert_eq!(receipt.source.oob_key, "shared");
        assert_eq!(receipt.source.file_path, PathBuf::from("shared.txt"));
        assert_eq!(
            receipt.declaration_path,
            if selection == 0 {
                &second.declaration().path
            } else {
                &first.declaration().path
            }
        );
        assert_eq!(receipt.template_path, first.template().path.as_slice());
        log.push(receipt);
        assert_eq!(
            roster.advance_budgeted(hour - 1, 1).unwrap_err(),
            MovementError::BackwardTime {
                current: hour,
                requested: hour - 1
            }
        );
        assert_eq!(roster.clock(), hour);
    }
    assert_eq!(roster.pending_routes(), 0);
    assert_eq!(roster.next_arrival_hour(), None);
    assert_eq!(
        roster
            .selection(0)
            .unwrap()
            .projection()
            .last_arrived_province(),
        3
    );
    assert_eq!(
        roster
            .selection(1)
            .unwrap()
            .projection()
            .last_arrived_province(),
        1
    );
    assert_eq!(roster.selection(0).unwrap().placement().province(), 1);
    let idle = roster.advance_budgeted(20, 1).unwrap();
    assert!(idle.receipts.is_empty() && idle.reached_horizon && idle.roster_complete);
    assert_eq!(roster.clock(), 20);
    let mut one = UnitMovementRoster::new(&g, selections).unwrap();
    let once = one.advance_budgeted(5, usize::MAX).unwrap();
    assert_eq!(once.receipts, log);
}

#[test]
fn duplicate_source_across_selectors_wrong_start_and_unresolved_identity_are_rejected() {
    let (countries, units) = fixture();
    let OobResolution::Projected(a) =
        units.project_country_oob(&countries, "AAA", OobCommand::Oob, "shared")
    else {
        panic!("no fixture")
    };
    let OobResolution::Projected(b) =
        units.project_country_oob(&countries, "BBB", OobCommand::Oob, "shared")
    else {
        panic!("no fixture")
    };
    let ai = a.project_division_placements([1, 2, 3]);
    let bi = b.project_division_placements([1, 2, 3]);
    let unresolved = a.conditional_records(DeclarationKind::Division)[0];
    assert_eq!(ai.unresolved().len(), 1);
    assert!(ai.placement_by_path(&unresolved.path).is_none());
    assert!(ai.placement_by_path(&[999, 999]).is_none());
    let p = &ai.placements()[0];
    let same = &bi.placements()[0];
    let g = graph();
    assert_eq!(same.source().selected_country_tag, "BBB");
    assert!(matches!(
        UnitMovementRoster::new(
            &g,
            vec![select(p, &[1, 2], &[1], 0), select(same, &[1, 2], &[1], 0)]
        ),
        Err(UnitMovementPlanError::DuplicateSource {
            first: 0,
            duplicate: 1
        })
    ));
    assert!(matches!(
        UnitMovementRoster::new(&g, vec![select(p, &[2, 3], &[1], 0)]),
        Err(UnitMovementPlanError::Route {
            selection: 0,
            issue: PlacementMovementError::WrongStart {
                expected: 1,
                actual: 2
            }
        })
    ));
    assert!(matches!(
        UnitMovementRoster::new(&g, vec![select(p, &[1, 3], &[1], 0)]),
        Err(UnitMovementPlanError::Route {
            selection: 0,
            issue: PlacementMovementError::Navigation(MovementError::NonAdjacent { .. })
        })
    ));
    assert_eq!(p.province(), 1);
}

#[test]
fn future_starts_noop_routes_and_large_lazy_merge_are_bounded() {
    let (countries, units) = fixture();
    let OobResolution::Projected(oob) =
        units.project_country_oob(&countries, "AAA", OobCommand::Oob, "shared")
    else {
        panic!("no fixture")
    };
    let index = oob.project_division_placements([1, 2, 3]);
    let g = graph();
    let p = &index.placements()[0];
    let q = &index.placements()[1];
    let mut future = UnitMovementRoster::new(
        &g,
        vec![select(p, &[1, 2], &[2], 10), select(q, &[1], &[], 100)],
    )
    .unwrap();
    assert_eq!(future.pending_routes(), 1);
    assert!(future.advance_budgeted(11, 1).unwrap().receipts.is_empty());
    assert_eq!(future.clock(), 11);
    assert_eq!(future.selection(0).unwrap().placement().province(), 1);
    assert!(future.advance_budgeted(12, 1).unwrap().roster_complete);
    assert_eq!(
        future
            .selection(0)
            .unwrap()
            .projection()
            .last_arrived_province(),
        2
    );
    let mut empty = UnitMovementRoster::new(&g, vec![]).unwrap();
    assert!(empty.advance_budgeted(100, 1).unwrap().roster_complete);

    let route: Vec<_> = (0..=1000).map(|i| if i % 2 == 0 { 1 } else { 2 }).collect();
    let hours = vec![1; 1000];
    let selections = vec![select(p, &route, &hours, 0), select(q, &route, &hours, 0)];
    let mut roster = UnitMovementRoster::new(&g, selections).unwrap();
    assert_eq!(roster.pending_routes(), 2);
    let mut arrivals = 0usize;
    loop {
        let batch = roster.advance_budgeted(1000, 37).unwrap();
        assert!(batch.receipts.len() <= 37);
        for receipt in batch.receipts {
            assert_eq!(receipt.arrival.arrive_hour, (arrivals / 2 + 1) as u64);
            assert_eq!(receipt.selection, arrivals % 2);
            assert_eq!(receipt.arrival.edge, arrivals / 2);
            arrivals += 1;
        }
        assert!(roster.pending_routes() <= 2);
        if batch.reached_horizon {
            assert!(batch.roster_complete);
            break;
        }
    }
    assert_eq!(arrivals, 2000);
    assert_eq!(roster.clock(), 1000);
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_arg_same_province_distinct_declarations_and_explicit_tied_routes() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let countries = CountryDataset::load(&root, Date(1936, 1, 1)).unwrap();
    let units = UnitsDataset::load(&root).unwrap();
    let OobResolution::Projected(oob) =
        units.project_country_oob(&countries, "ARG", OobCommand::Oob, "ARG_1936")
    else {
        panic!("ARG original OOB missing")
    };
    let map = WorldMap::load(&root).unwrap();
    let topology = Topology::load(&root, &map).unwrap();
    let graph = NavigationGraph::load(&root, &map, &topology).unwrap();
    let index = oob.project_division_placements(map.provinces.keys().copied());
    let colocated: Vec<_> = index.at_province(12364).collect();
    assert_eq!(colocated.len(), 2);
    assert_ne!(
        colocated[0].declaration().path,
        colocated[1].declaration().path
    );
    let neighbor = graph
        .neighbors(12364)
        .unwrap()
        .iter()
        .find(|n| {
            n.physical_border_pixels.is_some()
                && !n.declared_impassable
                && map.provinces[&n.province].kind == "land"
        })
        .unwrap()
        .province;
    let routes: Vec<_> = colocated
        .iter()
        .rev()
        .map(|p| UnitMovementSelection {
            placement: **p,
            layer: PathLayer::PhysicalExcludingDeclaredImpassable,
            route: vec![12364, neighbor],
            travel_hours: vec![3],
            start_hour: 0,
        })
        .collect();
    let mut roster = UnitMovementRoster::new(&graph, routes).unwrap();
    let a = roster.advance_budgeted(3, 1).unwrap();
    let b = roster.advance_budgeted(3, 1).unwrap();
    assert!(!a.reached_horizon && b.roster_complete);
    assert_eq!(
        (
            a.receipts[0].arrival.arrive_hour,
            b.receipts[0].arrival.arrive_hour
        ),
        (3, 3)
    );
    assert_eq!(
        (a.receipts[0].arrival.from, a.receipts[0].arrival.to),
        (12364, neighbor)
    );
    assert_eq!(
        a.receipts[0].declaration_path,
        colocated[1].declaration().path
    );
    assert_eq!(
        b.receipts[0].declaration_path,
        colocated[0].declaration().path
    );
    assert_eq!(a.receipts[0].source.selected_country_tag, "ARG");
    assert_eq!(b.receipts[0].source.oob_key, "ARG_1936");
    assert!(colocated.iter().all(|p| p.province() == 12364));
}
