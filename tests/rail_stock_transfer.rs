use hoi4_data_engine::{
    Province, Raster, WorldMap,
    country::CountrySnapshot,
    history::{Date, Snapshot, read_state_snapshot},
    logistics::{
        EndpointWitnessError, LogisticsIndex, StockRailError, SupplyError, TimedSupplyError,
    },
    navigation::NavigationGraph,
    production::{CreditProgress, LineCredit, ProductionBook, ProductionKey},
    runtime::RuntimeWorld,
    topology::{Railway, Topology},
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::PathBuf,
};

fn fixture() -> (LogisticsIndex, RuntimeWorld) {
    fixture_with_size(4)
}

fn fixture_with_size(size: u32) -> (LogisticsIndex, RuntimeWorld) {
    let ids = 1..=size;
    let topology = Topology {
        physical_borders: BTreeMap::new(),
        special_links: vec![],
        railways: vec![Railway {
            level: 5,
            provinces: ids.clone().collect(),
        }],
        supply_nodes: vec![],
        warnings: vec![],
    };
    let nav = NavigationGraph::from_topology(ids.clone(), &topology, BTreeMap::new()).unwrap();
    let world = WorldMap {
        provinces: ids
            .map(|id| {
                (
                    id,
                    Province {
                        id,
                        rgb: [id as u8, 0, 0],
                        kind: "land".into(),
                        coastal: false,
                        terrain: "fixture".into(),
                        continent: 1,
                    },
                )
            })
            .collect(),
        states: BTreeMap::new(),
        province_to_state: HashMap::from([(1, 10), (2, 20), (3, 30)]),
        raster: Raster {
            width: 1,
            height: 1,
            colors: vec![[1, 0, 0]],
        },
        pixels_by_province: HashMap::new(),
        unknown_colors: HashMap::new(),
        warnings: vec![],
    };
    // Initial owner history deliberately empty. Only the explicitly supplied
    // RuntimeWorld owner observations, not the rail index or rail levels, are
    // accepted as the current endpoint owner witness.
    let snapshot = Snapshot {
        states: BTreeMap::new(),
        country_tags: BTreeSet::new(),
        unknown_owners: BTreeSet::new(),
        deferred_commands: 0,
    };
    let index = LogisticsIndex::from_original(&world, &nav, &snapshot).unwrap();
    let mut current = RuntimeWorld::default();
    for tag in ["AAA", "BBB", "CCC"] {
        current.insert_country(tag, &CountrySnapshot::default());
    }
    for (id, owner) in [(10, "AAA"), (20, "CCC"), (30, "BBB")] {
        current.insert_state(
            &read_state_snapshot(
                &format!("state={{id={id} history={{owner={owner}}}}}"),
                Date(1936, 1, 1),
            )
            .unwrap(),
        );
    }
    (index, current)
}
fn key(country: &str, equipment: &str) -> ProductionKey {
    ProductionKey {
        country: country.into(),
        equipment: equipment.into(),
    }
}
fn make_book(source: u64, destination: u64) -> ProductionBook {
    let mut book = ProductionBook::new(10);
    for (country, token, qty) in [
        ("AAA", "v0", source),
        ("BBB", "v0", destination),
        ("AAA", "base", 100),
        ("BBB", "v1", 25),
    ] {
        book.observe_initial_stock(key(country, token), qty)
            .unwrap();
    }
    book
}
#[test]
fn full_capacity_and_escrow_debit_at_dispatch_destination_credit_only_once_at_exact_hour() {
    let (index, mut current) = fixture();
    let mut capacity = index
        .project_supply_capacity(&[(1, 2, 10), (2, 3, 8)])
        .unwrap();
    let mut book = make_book(20, 5);
    let mut shipment = capacity
        .dispatch_equipment_transfer(
            &current,
            &mut book,
            &key("AAA", "v0"),
            &key("BBB", "v0"),
            6,
            &[1, 2, 3],
            &[2, 3],
            10,
        )
        .unwrap();
    assert_eq!(book.stock_count(&key("AAA", "v0")), Some(14));
    assert_eq!(
        book.pending_stock_escrow_count(),
        if shipment.shipment().complete() { 0 } else { 1 }
    );
    assert_eq!(book.stock_count(&key("BBB", "v0")), Some(5));
    assert_eq!(capacity.residual_capacity(1, 2).unwrap(), Some(4));
    assert_eq!(capacity.residual_capacity(2, 3).unwrap(), Some(2));
    let dispatch = shipment.dispatch_receipt();
    assert_eq!(
        (dispatch.dispatch_hour, dispatch.due_hour, dispatch.quantity),
        (10, 15, 6)
    );
    assert_eq!(
        (
            dispatch.departure.province,
            dispatch.departure.state,
            dispatch.departure.owner.as_str()
        ),
        (1, 10, "AAA")
    );
    assert_eq!(
        (
            dispatch.destination.province,
            dispatch.destination.state,
            dispatch.destination.owner.as_str()
        ),
        (3, 30, "BBB")
    );
    assert_eq!(
        (
            dispatch.source_before,
            dispatch.source_after,
            dispatch.destination_at_dispatch
        ),
        (20, 14, 5)
    );
    let id = dispatch.id;
    let pending = book.clone();
    let first = shipment
        .advance_budgeted(&current, &mut book, 15, 1)
        .unwrap();
    assert_eq!(first.timed.clock, 12);
    assert!(!first.timed.reached_horizon);
    assert!(!first.timed.receipts[0].destination);
    assert_eq!(first.timed.delivered_quantity, 0);
    assert!(first.import.is_none());
    assert_eq!(book, pending);
    assert!(matches!(
        shipment.advance_budgeted(&current, &mut book, 15, 1),
        Err(StockRailError::Stock(_))
    ));
    assert_eq!(shipment.shipment().clock(), 12);
    assert_eq!(book, pending);
    book.apply_slice(15, &[]).unwrap();
    let before = book.clone();
    current.states.get_mut(&30).unwrap().triggers.state.owner = Some("CCC".into());
    assert!(matches!(
        shipment.advance_budgeted(&current, &mut book, 15, 1),
        Err(StockRailError::Endpoint(
            EndpointWitnessError::OwnerMismatch { .. }
        ))
    ));
    assert_eq!(book, before);
    assert_eq!(shipment.shipment().clock(), 12);
    current.states.get_mut(&30).unwrap().triggers.state.owner = Some("BBB".into());
    // Source ownership after dispatch is not inferred to cancel or duplicate
    // an already escrowed transfer.
    current.states.get_mut(&10).unwrap().triggers.state.owner = Some("CCC".into());
    let last = shipment
        .advance_budgeted(&current, &mut book, 15, 1)
        .unwrap();
    assert!(last.timed.complete && last.timed.reached_horizon);
    assert_eq!(last.timed.delivered_quantity, 6);
    let import = last.import.unwrap();
    assert_eq!(
        (
            import.id,
            import.quantity,
            import.destination_before,
            import.destination_after
        ),
        (id, 6, 5, 11)
    );
    assert_eq!(book.stock_count(&key("AAA", "v0")), Some(14));
    assert_eq!(
        book.pending_stock_escrow_count(),
        if shipment.shipment().complete() { 0 } else { 1 }
    );
    assert_eq!(book.stock_count(&key("BBB", "v0")), Some(11));
    assert_eq!(book.stock_count(&key("AAA", "base")), Some(100));
    assert_eq!(book.stock_count(&key("BBB", "v1")), Some(25));
    let settled = book.clone();
    let later = shipment
        .advance_budgeted(&current, &mut book, 20, 3)
        .unwrap();
    assert!(later.timed.receipts.is_empty() && later.import.is_none());
    assert_eq!(later.timed.delivered_quantity, 6);
    assert_eq!(book, settled);
}

#[test]
fn invalid_dispatch_never_changes_stock_or_capacity_and_uses_explicit_owner_observations() {
    let (index, mut current) = fixture();
    let mut capacity = index
        .project_supply_capacity(&[(1, 2, 10), (2, 3, 8), (3, 4, 8)])
        .unwrap();
    let mut book = make_book(20, 5);
    let before_book = book.clone();
    let before_capacity = capacity.observed_residuals().clone();
    assert!(matches!(
        capacity.dispatch_equipment_transfer(
            &current,
            &mut book,
            &key("AAA", "v0"),
            &key("BBB", "v0"),
            9,
            &[1, 2, 3],
            &[2, 3],
            10
        ),
        Err(StockRailError::CapacityShortfall {
            requested: 9,
            allocated: 8
        })
    ));
    assert!(matches!(
        capacity.dispatch_equipment_transfer(
            &current,
            &mut book,
            &key("AAA", "v0"),
            &key("BBB", "v0"),
            0,
            &[1, 2, 3],
            &[2, 3],
            10
        ),
        Err(StockRailError::ZeroQuantity)
    ));
    assert!(matches!(
        capacity.dispatch_equipment_transfer(
            &current,
            &mut book,
            &key("AAA", "v0"),
            &key("BBB", "v0"),
            6,
            &[1, 2, 3],
            &[0, 3],
            10
        ),
        Err(StockRailError::Timed(TimedSupplyError::ZeroTravelHours {
            edge: 0
        }))
    ));
    assert!(matches!(
        capacity.dispatch_equipment_transfer(
            &current,
            &mut book,
            &key("AAA", "v0"),
            &key("BBB", "v0"),
            6,
            &[1, 2, 1, 2, 3],
            &[2, 2, 2, 3],
            10
        ),
        Err(StockRailError::Timed(TimedSupplyError::Supply(
            SupplyError::RepeatedProvince(1)
        )))
    ));
    assert!(matches!(
        capacity.dispatch_equipment_transfer(
            &current,
            &mut book,
            &key("AAA", "v0"),
            &key("BBB", "v1"),
            6,
            &[1, 2, 3],
            &[2, 3],
            10
        ),
        Err(StockRailError::Stock(_))
    ));
    assert!(matches!(
        capacity.dispatch_equipment_transfer(
            &current,
            &mut book,
            &key("AAA", "unknown"),
            &key("BBB", "unknown"),
            6,
            &[1, 2, 3],
            &[2, 3],
            10
        ),
        Err(StockRailError::Stock(_))
    ));
    assert!(matches!(
        capacity.dispatch_equipment_transfer(
            &current,
            &mut book,
            &key("AAA", "v0"),
            &key("BBB", "v0"),
            6,
            &[1, 2, 3],
            &[2, 3],
            11
        ),
        Err(StockRailError::Stock(_))
    ));
    assert!(matches!(
        capacity.dispatch_equipment_transfer(
            &current,
            &mut book,
            &key("AAA", "v0"),
            &key("BBB", "v0"),
            6,
            &[1, 2, 3, 4],
            &[2, 3, 1],
            10
        ),
        Err(StockRailError::Endpoint(
            EndpointWitnessError::MissingState { province: 4 }
        ))
    ));
    current.states.get_mut(&30).unwrap().triggers.state.owner = None;
    assert!(matches!(
        capacity.dispatch_equipment_transfer(
            &current,
            &mut book,
            &key("AAA", "v0"),
            &key("BBB", "v0"),
            6,
            &[1, 2, 3],
            &[2, 3],
            10
        ),
        Err(StockRailError::Endpoint(
            EndpointWitnessError::UnknownOwner { .. }
        ))
    ));
    current.states.get_mut(&30).unwrap().triggers.state.owner = Some("CCC".into());
    assert!(matches!(
        capacity.dispatch_equipment_transfer(
            &current,
            &mut book,
            &key("AAA", "v0"),
            &key("BBB", "v0"),
            6,
            &[1, 2, 3],
            &[2, 3],
            10
        ),
        Err(StockRailError::Endpoint(
            EndpointWitnessError::OwnerMismatch { .. }
        ))
    ));
    assert_eq!(book, before_book);
    assert_eq!(capacity.observed_residuals(), &before_capacity);
    current.states.get_mut(&30).unwrap().triggers.state.owner = Some("BBB".into());
    let mut poor = make_book(2, 5);
    let original = poor.clone();
    assert!(matches!(
        capacity.dispatch_equipment_transfer(
            &current,
            &mut poor,
            &key("AAA", "v0"),
            &key("BBB", "v0"),
            6,
            &[1, 2, 3],
            &[2, 3],
            10
        ),
        Err(StockRailError::Stock(_))
    ));
    assert_eq!(poor, original);
    assert_eq!(capacity.observed_residuals(), &before_capacity);
}

#[test]
fn independent_escrow_witness_prevents_wrong_book_progress_and_double_import() {
    let (index, current) = fixture();
    let mut first_capacity = index
        .project_supply_capacity(&[(1, 2, 10), (2, 3, 8)])
        .unwrap();
    let mut second_capacity = index
        .project_supply_capacity(&[(1, 2, 10), (2, 3, 8)])
        .unwrap();
    let mut first_book = make_book(20, 5);
    let mut second_book = make_book(20, 5);
    let mut first = first_capacity
        .dispatch_equipment_transfer(
            &current,
            &mut first_book,
            &key("AAA", "v0"),
            &key("BBB", "v0"),
            6,
            &[1, 2, 3],
            &[2, 3],
            10,
        )
        .unwrap();
    let mut second = second_capacity
        .dispatch_equipment_transfer(
            &current,
            &mut second_book,
            &key("AAA", "v0"),
            &key("BBB", "v0"),
            6,
            &[1, 2, 3],
            &[2, 3],
            10,
        )
        .unwrap();
    assert_eq!(first.dispatch_receipt().id, second.dispatch_receipt().id);
    let wrong = second_book.clone();
    assert!(matches!(
        first.advance_budgeted(&current, &mut second_book, 12, 1),
        Err(StockRailError::Stock(_))
    ));
    assert_eq!(first.shipment().clock(), 10);
    assert_eq!(second_book, wrong);
    first_book.apply_slice(15, &[]).unwrap();
    second_book.apply_slice(15, &[]).unwrap();
    let wrong = second_book.clone();
    assert!(matches!(
        first.advance_budgeted(&current, &mut second_book, 15, 2),
        Err(StockRailError::Stock(_))
    ));
    assert_eq!(second_book, wrong);
    assert_eq!(first.shipment().clock(), 10);
    assert!(
        first
            .advance_budgeted(&current, &mut first_book, 15, 2)
            .unwrap()
            .import
            .is_some()
    );
    assert!(
        second
            .advance_budgeted(&current, &mut second_book, 15, 2)
            .unwrap()
            .import
            .is_some()
    );
    assert_eq!(first_book.stock_count(&key("BBB", "v0")), Some(11));
    assert_eq!(second_book.stock_count(&key("BBB", "v0")), Some(11));
    assert!(
        first
            .advance_budgeted(&current, &mut first_book, 16, 2)
            .unwrap()
            .import
            .is_none()
    );
    assert_eq!(first_book.stock_count(&key("BBB", "v0")), Some(11));
}

#[test]
fn final_overflow_leaves_entire_pending_advance_and_escrow_unchanged() {
    let (index, current) = fixture();
    let mut capacity = index
        .project_supply_capacity(&[(1, 2, 10), (2, 3, 8)])
        .unwrap();
    let mut book = make_book(20, u64::MAX - 6);
    let mut shipment = capacity
        .dispatch_equipment_transfer(
            &current,
            &mut book,
            &key("AAA", "v0"),
            &key("BBB", "v0"),
            6,
            &[1, 2, 3],
            &[2, 3],
            10,
        )
        .unwrap();
    book.add_line(
        "explicit_one",
        key("BBB", "v0"),
        CreditProgress::from_observed_effective_cost(1000, 10).unwrap(),
    )
    .unwrap();
    book.apply_slice(
        15,
        &[LineCredit {
            line: "explicit_one",
            credit_milli: 1000,
        }],
    )
    .unwrap();
    let before = book.clone();
    assert!(matches!(
        shipment.advance_budgeted(&current, &mut book, 15, 2),
        Err(StockRailError::Stock(_))
    ));
    assert_eq!(book, before);
    assert_eq!(shipment.shipment().clock(), 10);
    assert_eq!(shipment.shipment().last_arrived_province(), Some(1));
    // Caller can still independently advance a non-final hop: no credit is
    // attempted merely because the destination count cannot currently fit.
    let first = shipment
        .advance_budgeted(&current, &mut book, 15, 1)
        .unwrap();
    assert_eq!(first.timed.clock, 12);
    assert!(first.import.is_none());
    assert_eq!(book, before);
    drop(shipment);
    assert_eq!(book, before);
    assert_eq!(book.pending_stock_escrow_count(), 1);
    assert_eq!(capacity.residual_capacity(1, 2).unwrap(), Some(4));
    assert_eq!(capacity.residual_capacity(2, 3).unwrap(), Some(2));
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_cross_owner_declared_rail_two_hops_and_synthetic_exact_inventory() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let map = WorldMap::load(&root).unwrap();
    let topology = Topology::load(&root, &map).unwrap();
    let nav = NavigationGraph::load(&root, &map, &topology).unwrap();
    let snapshot = Snapshot::load(&root, Date(1936, 1, 1)).unwrap();
    let index = LogisticsIndex::from_original(&map, &nav, &snapshot).unwrap();
    let world = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    let route = [6402, 3380, 362];
    assert_eq!(index.province_facts(6402).unwrap().state, Some(5));
    assert_eq!(index.province_facts(362).unwrap().state, Some(85));
    assert_eq!(
        world.states[&5].triggers.state.owner.as_deref(),
        Some("GER")
    );
    assert_eq!(
        world.states[&85].triggers.state.owner.as_deref(),
        Some("POL")
    );
    let mut capacity = index
        .project_supply_capacity(&[(6402, 3380, 10), (3380, 362, 10)])
        .unwrap();
    let mut book = ProductionBook::new(100);
    let source = key("GER", "infantry_equipment_0");
    let dest = key("POL", "infantry_equipment_0");
    book.observe_initial_stock(source.clone(), 10).unwrap();
    book.observe_initial_stock(dest.clone(), 3).unwrap();
    let mut s = capacity
        .dispatch_equipment_transfer(&world, &mut book, &source, &dest, 4, &route, &[3, 2], 100)
        .unwrap();
    assert_eq!(book.stock_count(&source), Some(6));
    assert_eq!(book.stock_count(&dest), Some(3));
    let first = s.advance_budgeted(&world, &mut book, 105, 1).unwrap();
    assert_eq!(first.timed.clock, 103);
    assert!(first.import.is_none());
    assert_eq!(book.stock_count(&dest), Some(3));
    book.apply_slice(105, &[]).unwrap();
    let final_batch = s.advance_budgeted(&world, &mut book, 105, 1).unwrap();
    assert_eq!(final_batch.import.unwrap().destination_after, 7);
    assert_eq!(book.stock_count(&dest), Some(7));
    assert_eq!(capacity.residual_capacity(6402, 3380).unwrap(), Some(6));
    assert_eq!(capacity.residual_capacity(3380, 362).unwrap(), Some(6));
}

#[test]
fn large_unrelated_observations_survive_atomic_stock_transfer_unchanged() {
    let (index, mut current) = fixture_with_size(10_003);
    let budgets: Vec<_> = (1..10_003).map(|id| (id, id + 1, 10)).collect();
    let mut capacity = index.project_supply_capacity(&budgets).unwrap();
    let mut book = make_book(20, 5);
    for id in 0..10_000 {
        book.observe_initial_stock(key("CCC", &format!("unrelated_{id}")), id)
            .unwrap();
    }
    let before_book = book.clone();
    let before_capacity = capacity.observed_residuals().clone();
    for (source, destination, quantity, hours) in [
        (key("AAA", "v0"), key("BBB", "v0"), 11, [2, 3]),
        (key("AAA", "missing"), key("BBB", "missing"), 6, [2, 3]),
        (key("AAA", "v0"), key("BBB", "v0"), 6, [2, u64::MAX]),
    ] {
        assert!(
            capacity
                .dispatch_equipment_transfer(
                    &current,
                    &mut book,
                    &source,
                    &destination,
                    quantity,
                    &[1, 2, 3],
                    &hours,
                    10
                )
                .is_err()
        );
        assert_eq!(book, before_book);
        assert_eq!(capacity.observed_residuals(), &before_capacity);
    }
    let mut shipment = capacity
        .dispatch_equipment_transfer(
            &current,
            &mut book,
            &key("AAA", "v0"),
            &key("BBB", "v0"),
            6,
            &[1, 2, 3],
            &[2, 3],
            10,
        )
        .unwrap();
    let mut expected_capacity = before_capacity;
    expected_capacity.insert((1, 2), 4);
    expected_capacity.insert((2, 3), 4);
    assert_eq!(capacity.observed_residuals(), &expected_capacity);
    let pending = book.clone();
    assert!(
        shipment
            .advance_budgeted(&current, &mut book, 15, 2)
            .is_err()
    );
    assert_eq!(shipment.shipment().clock(), 10);
    assert_eq!(shipment.shipment().last_arrived_province(), Some(1));
    assert_eq!(book, pending);
    book.apply_slice(15, &[]).unwrap();
    let pending = book.clone();
    current.states.get_mut(&30).unwrap().triggers.state.owner = Some("CCC".into());
    assert!(
        shipment
            .advance_budgeted(&current, &mut book, 15, 2)
            .is_err()
    );
    assert_eq!(shipment.shipment().clock(), 10);
    assert_eq!(book, pending);
    current.states.get_mut(&30).unwrap().triggers.state.owner = Some("BBB".into());
    let done = shipment
        .advance_budgeted(&current, &mut book, 15, 2)
        .unwrap();
    assert_eq!(done.timed.receipts.len(), 2);
    assert_eq!(done.import.unwrap().destination_after, 11);
    assert_eq!(book.stock_count(&key("AAA", "v0")), Some(14));
    for id in 0..10_000 {
        assert_eq!(
            book.stock_count(&key("CCC", &format!("unrelated_{id}"))),
            Some(id)
        );
    }
    assert_eq!(capacity.observed_residuals(), &expected_capacity);
    assert_eq!(book.pending_stock_escrow_count(), 0);
    assert!(
        shipment
            .advance_budgeted(&current, &mut book, 16, 2)
            .unwrap()
            .import
            .is_none()
    );
}
