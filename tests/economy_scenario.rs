use hoi4_data_engine::production::{
    Catalog, ConstructionBook, ConstructionCost, ConstructionError, ConstructionKey,
    CreditProgress, LineCredit, ObservedEconomyBook, ObservedEconomyError, ObservedManpowerBook,
    ProductionBook, ProductionBookError, ProductionKey,
};

fn equipment() -> ProductionKey {
    ProductionKey {
        country: "AAA".into(),
        equipment: "item".into(),
    }
}
fn building() -> ConstructionKey {
    ConstructionKey {
        state: 7,
        building: "road".into(),
    }
}
fn synthetic() -> ObservedEconomyBook {
    let mut p = ProductionBook::new(0);
    p.observe_initial_stock(equipment(), 0).unwrap();
    p.add_line(
        "item",
        equipment(),
        CreditProgress::from_observed_effective_cost(3, 0).unwrap(),
    )
    .unwrap();
    let mut c = ConstructionBook::new(0, 12);
    c.observe_initial_count(building(), 0).unwrap();
    c.add_line(
        "road",
        building(),
        2,
        ConstructionCost::from_observed_effective(5).unwrap(),
    )
    .unwrap();
    ObservedEconomyBook::new(p, c, ObservedManpowerBook::default(), 15).unwrap()
}

#[test]
fn both_books_commit_at_one_hour_and_split_matches_combined() {
    let mut split = synthetic();
    let r = split
        .apply_credit_slice(
            1,
            &[LineCredit {
                line: "item",
                credit_milli: 7,
            }],
            &[LineCredit {
                line: "road",
                credit_milli: 5,
            }],
        )
        .unwrap();
    assert_eq!(r.equipment_budget_before_milli, 15);
    assert_eq!(r.equipment_budget_used_milli, 7);
    assert_eq!(r.remaining_equipment_budget_milli, 8);
    assert_eq!(r.production.stock[&equipment()].added, 2);
    assert_eq!(r.construction.lines["road"].after_count, 1);
    assert_eq!(r.construction.remaining_budget_milli, 7);
    assert_eq!(split.production().line("item").unwrap().residual_milli(), 1);

    let before = split.clone();
    // Production draft is valid, but construction would exceed target cost.
    assert!(matches!(
        split.apply_credit_slice(
            2,
            &[LineCredit {
                line: "item",
                credit_milli: 2
            }],
            &[LineCredit {
                line: "road",
                credit_milli: 6
            }]
        ),
        Err(ObservedEconomyError::Construction(
            ConstructionError::TargetOvershoot { .. }
        ))
    ));
    assert_eq!(split, before);
    split
        .apply_credit_slice(
            2,
            &[LineCredit {
                line: "item",
                credit_milli: 2,
            }],
            &[LineCredit {
                line: "road",
                credit_milli: 5,
            }],
        )
        .unwrap();
    assert_eq!(split.production().stock_count(&equipment()), Some(3));
    assert_eq!(split.construction().count(&building()), Some(2));
    assert_eq!(split.remaining_equipment_budget_milli(), 6);
    assert_eq!(split.construction().remaining_budget_milli(), 2);
    assert_eq!(split.last_hour(), 2);
    let mut combined = synthetic();
    combined
        .apply_credit_slice(
            2,
            &[LineCredit {
                line: "item",
                credit_milli: 9,
            }],
            &[LineCredit {
                line: "road",
                credit_milli: 10,
            }],
        )
        .unwrap();
    assert_eq!(split, combined);
}

#[test]
fn missing_stock_equipment_budget_and_clock_validation_leave_everything_untouched() {
    assert!(matches!(
        ObservedEconomyBook::new(
            ProductionBook::new(0),
            ConstructionBook::new(1, 0),
            ObservedManpowerBook::default(),
            0
        ),
        Err(ObservedEconomyError::ClockMismatch { .. })
    ));
    let mut p = ProductionBook::new(0);
    p.add_line(
        "missing",
        equipment(),
        CreditProgress::from_observed_effective_cost(1, 0).unwrap(),
    )
    .unwrap();
    let mut c = ConstructionBook::new(0, 12);
    c.observe_initial_count(building(), 0).unwrap();
    c.add_line(
        "road",
        building(),
        2,
        ConstructionCost::from_observed_effective(5).unwrap(),
    )
    .unwrap();
    let mut book = ObservedEconomyBook::new(p, c, ObservedManpowerBook::default(), 10).unwrap();
    let before = book.clone();
    assert!(matches!(
        book.apply_credit_slice(
            1,
            &[LineCredit {
                line: "missing",
                credit_milli: 1
            }],
            &[LineCredit {
                line: "road",
                credit_milli: 5
            }]
        ),
        Err(ObservedEconomyError::Production(
            ProductionBookError::MissingStock { .. }
        ))
    ));
    assert_eq!(book, before);
    assert!(matches!(
        book.apply_credit_slice(
            1,
            &[LineCredit {
                line: "missing",
                credit_milli: 11
            }],
            &[LineCredit {
                line: "road",
                credit_milli: 5
            }]
        ),
        Err(ObservedEconomyError::InsufficientEquipmentBudget { .. })
    ));
    assert_eq!(book, before);
    let mut p = ProductionBook::new(0);
    p.observe_initial_stock(equipment(), 0).unwrap();
    for name in ["a", "b"] {
        p.add_line(
            name,
            equipment(),
            CreditProgress::from_observed_effective_cost(u64::MAX, 0).unwrap(),
        )
        .unwrap();
    }
    let mut book = ObservedEconomyBook::new(
        p,
        ConstructionBook::new(0, 0),
        ObservedManpowerBook::default(),
        u64::MAX,
    )
    .unwrap();
    let before = book.clone();
    assert!(matches!(
        book.apply_credit_slice(
            1,
            &[
                LineCredit {
                    line: "a",
                    credit_milli: u64::MAX
                },
                LineCredit {
                    line: "b",
                    credit_milli: 1
                }
            ],
            &[]
        ),
        Err(ObservedEconomyError::EquipmentBudgetOverflow)
    ));
    assert_eq!(book, before);
}

#[test]
fn explicit_reservation_uses_produced_observed_counts_without_advancing_clock_or_budgets() {
    use hoi4_data_engine::{
        country::{CountryDataset, read_country_snapshot},
        history::Date,
        units::{
            OobCommand, OobResolution, UnitsDataset, parse_definitions_file, parse_history_file,
        },
    };
    let mut countries = CountryDataset::default();
    countries.snapshots.insert(
        "AAA".into(),
        read_country_snapshot("oob=chosen", Date(1936, 1, 1)).unwrap(),
    );
    let mut units = UnitsDataset::default();
    units.history.insert("chosen".into(),parse_history_file("chosen.txt".into(),"division_template={name=Template regiments={one={x=0 y=0}}} units={division={location=1 division_template=Template}}").unwrap());
    units.definition_files.insert(
        "one".into(),
        parse_definitions_file(
            "common/units/one.txt".into(),
            "sub_units={one={manpower=2 need={item=3}}}",
        )
        .unwrap(),
    );
    units.definitions_attempted = 1;
    let OobResolution::Projected(oob) =
        units.project_country_oob(&countries, "AAA", OobCommand::Oob, "chosen")
    else {
        panic!("unresolved")
    };
    let index = oob.project_division_placements([1]);
    let projection = units
        .project_template_requirements(&index.placements()[0])
        .unwrap();
    let mut p = ProductionBook::new(0);
    p.observe_initial_stock(equipment(), 0).unwrap();
    p.add_line(
        "item",
        equipment(),
        CreditProgress::from_observed_effective_cost(1, 0).unwrap(),
    )
    .unwrap();
    let mut c = ConstructionBook::new(0, 2);
    c.observe_initial_count(building(), 0).unwrap();
    c.add_line(
        "road",
        building(),
        1,
        ConstructionCost::from_observed_effective(1).unwrap(),
    )
    .unwrap();
    let mut manpower = ObservedManpowerBook::default();
    manpower.observe_initial("AAA", 2).unwrap();
    let mut book = ObservedEconomyBook::new(p, c, manpower, 5).unwrap();
    assert!(
        !book
            .assess_template_needs("AAA", &projection, 1)
            .unwrap()
            .can_reserve()
    );
    book.apply_credit_slice(
        1,
        &[LineCredit {
            line: "item",
            credit_milli: 3,
        }],
        &[LineCredit {
            line: "road",
            credit_milli: 1,
        }],
    )
    .unwrap();
    let before_line = book.production().line("item").unwrap().clone();
    let before_construction = book.construction().clone();
    let reserved = book.reserve_template_needs("AAA", &projection, 1).unwrap();
    assert_eq!(reserved.equipment_after["item"], Some(0));
    assert_eq!(book.manpower().count("AAA"), Some(0));
    assert_eq!(book.last_hour(), 1);
    assert_eq!(book.remaining_equipment_budget_milli(), 2);
    assert_eq!(book.construction(), &before_construction);
    assert_eq!(book.production().line("item").unwrap(), &before_line);
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_train_and_infrastructure_direct_costs_with_synthetic_credits() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let catalog = Catalog::load(&root).unwrap();
    let train = ProductionKey {
        country: "GER".into(),
        equipment: "train_equipment_1".into(),
    };
    let infra = ConstructionKey {
        state: 64,
        building: "infrastructure".into(),
    };
    let mut p = ProductionBook::new(0);
    p.observe_initial_stock(train.clone(), 3).unwrap();
    p.add_line(
        "train",
        train.clone(),
        CreditProgress::from_catalog_equipment_cost(&catalog, "train_equipment_1", 0).unwrap(),
    )
    .unwrap();
    let mut c = ConstructionBook::new(0, 12_000_000);
    c.observe_initial_count(infra.clone(), 1).unwrap();
    c.add_line(
        "infra",
        infra.clone(),
        3,
        ConstructionCost::from_catalog_building_base(&catalog, "infrastructure").unwrap(),
    )
    .unwrap();
    let mut book =
        ObservedEconomyBook::new(p, c, ObservedManpowerBook::default(), 200_000).unwrap();
    book.apply_credit_slice(
        24,
        &[LineCredit {
            line: "train",
            credit_milli: 141_000,
        }],
        &[LineCredit {
            line: "infra",
            credit_milli: 12_000_000,
        }],
    )
    .unwrap();
    assert_eq!(book.production().stock_count(&train), Some(5));
    assert_eq!(
        book.production().line("train").unwrap().residual_milli(),
        1000
    );
    assert_eq!(book.construction().count(&infra), Some(3));
    assert_eq!(book.remaining_equipment_budget_milli(), 59_000);
    assert_eq!(book.construction().remaining_budget_milli(), 0);
    assert_eq!(book.last_hour(), 24);
}

#[test]
fn observed_economy_reserves_verified_mapped_needs_and_plans_movement_without_economy_tick() {
    use hoi4_data_engine::{
        country::{CountryDataset, read_country_snapshot},
        history::Date,
        navigation::{NavigationGraph, PathLayer},
        production::Kind,
        topology::Topology,
        units::{
            EquipmentNeedSelection, OobCommand, OobResolution, ReservedUnitMovementError,
            ReservedUnitMovementSelection, UnitMovementSelection, UnitsDataset,
            parse_definitions_file, parse_history_file,
        },
    };
    use std::collections::BTreeMap;
    let mut countries = CountryDataset::default();
    countries.snapshots.insert(
        "AAA".into(),
        read_country_snapshot("oob=chosen", Date(1936, 1, 1)).unwrap(),
    );
    let mut units = UnitsDataset::default();
    units.history.insert("chosen".into(),parse_history_file("chosen.txt".into(),"division_template={name=T regiments={one={x=0 y=0}}} units={division={location=1 division_template=T}}").unwrap());
    units.definition_files.insert(
        "one".into(),
        parse_definitions_file(
            "common/units/one.txt".into(),
            "sub_units={one={manpower=2 need={base=3}}}",
        )
        .unwrap(),
    );
    units.definitions_attempted = 1;
    let OobResolution::Projected(oob) =
        units.project_country_oob(&countries, "AAA", OobCommand::Oob, "chosen")
    else {
        panic!("unresolved")
    };
    let index = oob.project_division_placements([1, 2]);
    let placement = &index.placements()[0];
    let req = units.project_template_requirements(placement).unwrap();
    let catalog = Catalog::from_text(
        Kind::Equipment,
        "equipment.txt",
        "equipments={base={is_archetype=yes} item={archetype=base}}",
    );
    let mapped = req
        .map_exact_equipment_needs(
            &catalog,
            &[EquipmentNeedSelection {
                need_key: "base",
                equipment_id: "item",
                quantity: 3,
            }],
        )
        .unwrap();
    let topology = Topology {
        physical_borders: BTreeMap::from([((1, 2), 3)]),
        special_links: vec![],
        railways: vec![],
        supply_nodes: vec![],
        warnings: vec![],
    };
    let graph = NavigationGraph::from_topology([1, 2], &topology, BTreeMap::new()).unwrap();
    let select = |start_hour| ReservedUnitMovementSelection {
        motion: UnitMovementSelection {
            placement: *placement,
            layer: PathLayer::Physical,
            route: vec![1, 2],
            travel_hours: vec![2],
            start_hour,
        },
        mapped: &mapped,
    };

    let mut p = ProductionBook::new(0);
    p.observe_initial_stock(equipment(), 0).unwrap();
    p.add_line(
        "item",
        equipment(),
        CreditProgress::from_observed_effective_cost(1, 0).unwrap(),
    )
    .unwrap();
    let mut c = ConstructionBook::new(0, 2);
    c.observe_initial_count(building(), 0).unwrap();
    c.add_line(
        "road",
        building(),
        1,
        ConstructionCost::from_observed_effective(1).unwrap(),
    )
    .unwrap();
    let mut manpower = ObservedManpowerBook::default();
    manpower.observe_initial("AAA", 2).unwrap();
    let mut book = ObservedEconomyBook::new(p, c, manpower, 5).unwrap();
    book.apply_credit_slice(
        1,
        &[LineCredit {
            line: "item",
            credit_milli: 3,
        }],
        &[LineCredit {
            line: "road",
            credit_milli: 1,
        }],
    )
    .unwrap();

    let before = book.clone();
    assert!(matches!(
        book.reserve_and_plan_movement(&units, &graph, vec![select(0)]),
        Err(ReservedUnitMovementError::StartBeforeReservation { .. })
    ));
    assert_eq!(book, before);
    let mut roster = book
        .reserve_and_plan_movement(&units, &graph, vec![select(1)])
        .unwrap();
    assert_eq!(roster.reservation_hour(), 1);
    assert_eq!(roster.roster().clock(), 1);
    assert_eq!(roster.reservations().len(), 1);
    assert_eq!(book.production().stock_count(&equipment()), Some(0));
    assert_eq!(book.manpower().count("AAA"), Some(0));
    assert_eq!(
        book.production().line("item"),
        before.production().line("item")
    );
    assert_eq!(book.construction(), before.construction());
    assert_eq!(book.last_hour(), 1);
    assert_eq!(book.remaining_equipment_budget_milli(), 2);

    let before_tick = book.clone();
    let arrivals = roster.advance_budgeted(3, 1).unwrap();
    assert_eq!(arrivals.receipts.len(), 1);
    assert_eq!(arrivals.receipts[0].arrival.arrive_hour, 3);
    assert!(arrivals.roster_complete);
    assert_eq!(book, before_tick);
}

#[test]
fn synchronized_economy_dispatches_and_settles_exact_rail_stock_only_at_explicit_due_hour() {
    use hoi4_data_engine::{
        Province, Raster, WorldMap,
        country::CountrySnapshot,
        history::{Date, Snapshot, read_state_snapshot},
        logistics::{LogisticsIndex, StockRailError},
        navigation::NavigationGraph,
        production::StockTransferError,
        runtime::RuntimeWorld,
        topology::{Railway, Topology},
    };
    use std::collections::{BTreeMap, BTreeSet, HashMap};
    let topology = Topology {
        physical_borders: BTreeMap::new(),
        special_links: vec![],
        railways: vec![Railway {
            level: 3,
            provinces: vec![1, 2, 3],
        }],
        supply_nodes: vec![],
        warnings: vec![],
    };
    let nav = NavigationGraph::from_topology([1, 2, 3], &topology, BTreeMap::new()).unwrap();
    let map = WorldMap {
        provinces: (1..=3)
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
    let snapshot = Snapshot {
        states: BTreeMap::new(),
        country_tags: BTreeSet::new(),
        unknown_owners: BTreeSet::new(),
        deferred_commands: 0,
    };
    let index = LogisticsIndex::from_original(&map, &nav, &snapshot).unwrap();
    let mut current = RuntimeWorld::default();
    for tag in ["AAA", "BBB"] {
        current.insert_country(tag, &CountrySnapshot::default());
    }
    for (state, owner) in [(10, "AAA"), (30, "BBB")] {
        current.insert_state(
            &read_state_snapshot(
                &format!("state={{id={state} history={{owner={owner}}}}}"),
                Date(1936, 1, 1),
            )
            .unwrap(),
        );
    }
    let mut capacity = index
        .project_supply_capacity(&[(1, 2, 5), (2, 3, 5)])
        .unwrap();
    let src = equipment();
    let dst = ProductionKey {
        country: "BBB".into(),
        equipment: "item".into(),
    };
    let mut p = ProductionBook::new(0);
    p.observe_initial_stock(src.clone(), 5).unwrap();
    p.observe_initial_stock(dst.clone(), 0).unwrap();
    p.add_line(
        "item",
        src.clone(),
        CreditProgress::from_observed_effective_cost(3, 0).unwrap(),
    )
    .unwrap();
    let mut c = ConstructionBook::new(0, 12);
    c.observe_initial_count(building(), 0).unwrap();
    c.add_line(
        "road",
        building(),
        2,
        ConstructionCost::from_observed_effective(5).unwrap(),
    )
    .unwrap();
    let mut manpower = ObservedManpowerBook::default();
    manpower.observe_initial("AAA", 2).unwrap();
    let mut book = ObservedEconomyBook::new(p, c, manpower, 15).unwrap();

    let before = book.clone();
    let residual = capacity.observed_residuals().clone();
    assert!(
        book.dispatch_rail_equipment_transfer(
            &mut capacity,
            &current,
            &src,
            &dst,
            3,
            &[1, 3],
            &[2]
        )
        .is_err()
    );
    assert_eq!(book, before);
    assert_eq!(capacity.observed_residuals(), &residual);

    let mut shipment = book
        .dispatch_rail_equipment_transfer(
            &mut capacity,
            &current,
            &src,
            &dst,
            3,
            &[1, 2, 3],
            &[1, 1],
        )
        .unwrap();
    assert_eq!(shipment.dispatch_receipt().dispatch_hour, 0);
    assert_eq!(shipment.dispatch_receipt().due_hour, 2);
    assert_eq!(book.production().stock_count(&src), Some(2));
    assert_eq!(book.production().stock_count(&dst), Some(0));
    assert_eq!(book.production().pending_stock_escrow_count(), 1);
    assert_eq!(book.last_hour(), 0);
    assert_eq!(book.construction(), before.construction());
    assert_eq!(book.manpower(), before.manpower());
    assert_eq!(book.remaining_equipment_budget_milli(), 15);

    let before_hop = book.clone();
    let intermediate = book
        .advance_rail_shipment(&mut shipment, &current, 1, 1)
        .unwrap();
    assert_eq!(intermediate.timed.receipts.len(), 1);
    assert!(intermediate.import.is_none());
    assert_eq!(book, before_hop);
    assert!(matches!(
        book.advance_rail_shipment(&mut shipment, &current, 2, 1),
        Err(StockRailError::Stock(
            StockTransferError::SettlementClockMismatch { current: 0, due: 2 }
        ))
    ));
    assert_eq!(shipment.shipment().clock(), 1);
    assert_eq!(book, before_hop);

    book.apply_credit_slice(
        2,
        &[LineCredit {
            line: "item",
            credit_milli: 0,
        }],
        &[LineCredit {
            line: "road",
            credit_milli: 0,
        }],
    )
    .unwrap();
    let before_import = book.clone();
    let final_batch = book
        .advance_rail_shipment(&mut shipment, &current, 2, 1)
        .unwrap();
    assert_eq!(final_batch.import.as_ref().unwrap().destination_after, 3);
    assert_eq!(book.production().stock_count(&dst), Some(3));
    assert_eq!(book.production().pending_stock_escrow_count(), 0);
    assert_eq!(book.last_hour(), 2);
    assert_eq!(
        book.production().line("item"),
        before_import.production().line("item")
    );
    assert_eq!(book.construction(), before_import.construction());
    assert_eq!(book.manpower(), before_import.manpower());
    assert_eq!(
        book.remaining_equipment_budget_milli(),
        before_import.remaining_equipment_budget_milli()
    );

    let after = book.clone();
    assert!(
        book.advance_rail_shipment(&mut shipment, &current, 3, 1)
            .unwrap()
            .import
            .is_none()
    );
    assert_eq!(book, after);
}
