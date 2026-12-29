use hoi4_data_engine::{
    WorldMap,
    country::{CountryDataset, read_country_snapshot},
    history::Date,
    navigation::{MovementError, NavigationGraph, PathLayer},
    production::{
        Catalog, Kind, NeedAllocationError, ObservedManpowerBook, ProductionBook, ProductionKey,
    },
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
    units.history.insert("shared".into(),parse_history_file("shared.txt".into(),r#"
      division_template={name=A regiments={one={x=0 y=0}}}
      division_template={name=B regiments={one={x=0 y=0} one={x=0 y=1}}}
      units={division={name=First location=1 division_template=A} division={name=Second location=1 division_template=A} division={name=Third location=1 division_template=B}}
    "#).unwrap());
    units.definition_files.insert(
        "stock".into(),
        parse_definitions_file(
            "common/units/stock.txt".into(),
            "sub_units={one={manpower=10 need={base=7}}}",
        )
        .unwrap(),
    );
    units.definitions_attempted = 1;
    (countries, units)
}
fn oob<'a>(countries: &'a CountryDataset, units: &'a UnitsDataset, tag: &str) -> OobProjection<'a> {
    let OobResolution::Projected(p) =
        units.project_country_oob(countries, tag, OobCommand::Oob, "shared")
    else {
        panic!("fixture OOB missing")
    };
    p
}
fn catalog() -> Catalog {
    Catalog::from_text(
        Kind::Equipment,
        "equipment.txt",
        "equipments={base={is_archetype=yes} v0={archetype=base} v1={archetype=base}}",
    )
}
fn graph() -> NavigationGraph {
    let t = Topology {
        physical_borders: BTreeMap::from([((1, 2), 3), ((2, 3), 5)]),
        special_links: vec![],
        railways: vec![],
        supply_nodes: vec![],
        warnings: vec![],
    };
    NavigationGraph::from_topology([1, 2, 3], &t, BTreeMap::new()).unwrap()
}
fn row<'a>(id: &'a str, quantity: u64) -> EquipmentNeedSelection<'a> {
    EquipmentNeedSelection {
        need_key: "base",
        equipment_id: id,
        quantity,
    }
}
fn key(country: &str, equipment: &str) -> ProductionKey {
    ProductionKey {
        country: country.into(),
        equipment: equipment.into(),
    }
}
fn books(hour: u64, manpower: u64, v0: u64, v1: u64) -> (ProductionBook, ObservedManpowerBook) {
    let mut book = ProductionBook::new(hour);
    book.observe_initial_stock(key("AAA", "v0"), v0).unwrap();
    book.observe_initial_stock(key("AAA", "v1"), v1).unwrap();
    book.observe_initial_stock(key("AAA", "base"), 100).unwrap();
    book.observe_initial_stock(key("BBB", "v1"), 50).unwrap();
    let mut men = ObservedManpowerBook::default();
    men.observe_initial("AAA", manpower).unwrap();
    men.observe_initial("BBB", 80).unwrap();
    (book, men)
}
fn selection<'a, 'm>(
    p: &DivisionPlacement<'a>,
    mapped: &'m MappedEquipmentRequirements<'a>,
    route: &[u32],
    hours: &[u64],
    start_hour: u64,
) -> ReservedUnitMovementSelection<'a, 'm> {
    ReservedUnitMovementSelection {
        motion: UnitMovementSelection {
            placement: *p,
            layer: PathLayer::Physical,
            route: route.to_vec(),
            travel_hours: hours.to_vec(),
            start_hour,
        },
        mapped,
    }
}

#[test]
fn reservations_for_distinct_colocated_declarations_commit_together_then_movement_only() {
    let (countries, units) = fixture();
    let p = oob(&countries, &units, "AAA");
    let index = p.project_division_placements([1, 2, 3]);
    let first = &index.placements()[0];
    let second = &index.placements()[1];
    let req = units.project_template_requirements(first).unwrap();
    let cat = catalog();
    let mapped = req
        .map_exact_equipment_needs(&cat, &[row("v0", 3), row("v1", 4)])
        .unwrap();
    let (mut book, mut men) = books(5, 25, 8, 10);
    let g = graph();
    let mut r = ReservedUnitMovementRoster::reserve_and_plan(
        &units,
        &g,
        vec![
            selection(second, &mapped, &[1, 2], &[2], 5),
            selection(first, &mapped, &[1, 2], &[2], 5),
        ],
        &mut book,
        &mut men,
    )
    .unwrap();
    assert_eq!(r.reservation_hour(), 5);
    assert_eq!(r.roster().clock(), 5);
    assert_eq!(r.reservations().len(), 2);
    assert_eq!(
        r.reservations()[0].declaration_path,
        second.declaration().path
    );
    assert_eq!(
        r.reservations()[1].declaration_path,
        first.declaration().path
    );
    assert_eq!(r.reservations()[0].reservation.manpower_after, Some(15));
    assert_eq!(r.reservations()[1].reservation.manpower_after, Some(5));
    assert_eq!(r.reservations()[0].source.selected_country_tag, "AAA");
    assert_eq!(r.reservations()[0].template_path, first.template().path);
    assert_eq!(r.reservations()[0].reserved_hour, 5);
    assert_eq!(book.last_hour(), 5);
    assert_eq!(men.count("AAA"), Some(5));
    assert_eq!(men.count("BBB"), Some(80));
    assert_eq!(book.stock_count(&key("AAA", "v0")), Some(2));
    assert_eq!(book.stock_count(&key("AAA", "v1")), Some(2));
    assert_eq!(book.stock_count(&key("AAA", "base")), Some(100));
    assert_eq!(book.stock_count(&key("BBB", "v1")), Some(50));
    assert!(matches!(
        r.advance_budgeted(4, 1),
        Err(MovementError::BackwardTime {
            current: 5,
            requested: 4
        })
    ));
    let state = (book.clone(), men.clone());
    let a = r.advance_budgeted(7, 1).unwrap();
    let b = r.advance_budgeted(7, 1).unwrap();
    assert!(!a.reached_horizon && b.roster_complete);
    assert_eq!(a.receipts[0].declaration_path, second.declaration().path);
    assert_eq!(b.receipts[0].declaration_path, first.declaration().path);
    assert_eq!(
        (
            a.receipts[0].arrival.arrive_hour,
            b.receipts[0].arrival.arrive_hour
        ),
        (7, 7)
    );
    assert_eq!((book, men), state);
}

#[test]
fn second_insufficient_selection_rolls_back_first_reservation_and_both_ledgers() {
    let (countries, units) = fixture();
    let p = oob(&countries, &units, "AAA");
    let index = p.project_division_placements([1, 2, 3]);
    let first = &index.placements()[0];
    let second = &index.placements()[1];
    let req = units.project_template_requirements(first).unwrap();
    let cat = catalog();
    let mapped = req
        .map_exact_equipment_needs(&cat, &[row("v0", 3), row("v1", 4)])
        .unwrap();
    let (mut book, mut men) = books(5, 20, 6, 7);
    let before = (book.clone(), men.clone());
    let error = ReservedUnitMovementRoster::reserve_and_plan(
        &units,
        &graph(),
        vec![
            selection(first, &mapped, &[1, 2], &[1], 5),
            selection(second, &mapped, &[1, 2], &[1], 5),
        ],
        &mut book,
        &mut men,
    )
    .unwrap_err();
    let ReservedUnitMovementError::Allocation {
        selection: 1,
        error: NeedAllocationError::NotFulfillable { assessment },
    } = error
    else {
        panic!("unexpected error: {error:?}")
    };
    assert_eq!(
        assessment.equipment.as_ref().unwrap()["v1"].available,
        Some(3)
    );
    assert_eq!(
        assessment.equipment.as_ref().unwrap()["v1"].shortfall,
        Some(1)
    );
    assert_eq!((book, men), before);
}

#[test]
fn identity_and_route_validation_and_stale_quantities_never_debit() {
    use ReservedUnitMovementError as E;
    let (countries, units) = fixture();
    let p = oob(&countries, &units, "AAA");
    let idx = p.project_division_placements([1, 2, 3]);
    let p0 = &idx.placements()[0];
    let p1 = &idx.placements()[1];
    let p2 = &idx.placements()[2];
    let req = units.project_template_requirements(p0).unwrap();
    let cat = catalog();
    let mapped = req
        .map_exact_equipment_needs(&cat, &[row("v0", 3), row("v1", 4)])
        .unwrap();
    let alternate = units
        .project_template_requirements(p2)
        .unwrap()
        .map_exact_equipment_needs(&cat, &[row("v0", 6), row("v1", 8)])
        .unwrap();
    let other = oob(&countries, &units, "BBB");
    let other_idx = other.project_division_placements([1, 2, 3]);
    let other_map = units
        .project_template_requirements(&other_idx.placements()[0])
        .unwrap()
        .map_exact_equipment_needs(&cat, &[row("v0", 3), row("v1", 4)])
        .unwrap();
    let (foreign_countries, foreign_units) = fixture();
    let foreign = oob(&foreign_countries, &foreign_units, "AAA");
    let foreign_idx = foreign.project_division_placements([1, 2, 3]);
    let foreign_map = foreign_units
        .project_template_requirements(&foreign_idx.placements()[0])
        .unwrap()
        .map_exact_equipment_needs(&cat, &[row("v0", 3), row("v1", 4)])
        .unwrap();

    let mut altered = units.project_template_requirements(p0).unwrap();
    altered.declared_manpower = Some(1);
    altered.declared_need = Some(BTreeMap::from([("base".into(), 1)]));
    let altered_mapping = altered
        .map_exact_equipment_needs(&cat, &[row("v0", 1)])
        .unwrap();
    let mut altered_need_only = units.project_template_requirements(p0).unwrap();
    altered_need_only.declared_need = Some(BTreeMap::from([("base".into(), 1)]));
    let altered_need = altered_need_only
        .map_exact_equipment_needs(&cat, &[row("v0", 1)])
        .unwrap();
    let (mut book, mut men) = books(5, 200, 200, 200);
    let before = (book.clone(), men.clone());
    let g = graph();
    for map in [&alternate, &other_map, &foreign_map] {
        assert!(matches!(
            ReservedUnitMovementRoster::reserve_and_plan(
                &units,
                &g,
                vec![selection(p0, map, &[1, 2], &[1], 5)],
                &mut book,
                &mut men
            ),
            Err(E::MappingSourceMismatch { selection: 0 })
        ));
        assert_eq!((book.clone(), men.clone()), before);
    }
    for map in [&altered_mapping, &altered_need] {
        assert!(matches!(
            ReservedUnitMovementRoster::reserve_and_plan(
                &units,
                &g,
                vec![selection(p0, map, &[1, 2], &[1], 5)],
                &mut book,
                &mut men
            ),
            Err(E::MappedRequirementsMismatch { selection: 0 })
        ));
        assert_eq!((book.clone(), men.clone()), before);
    }
    assert!(matches!(
        ReservedUnitMovementRoster::reserve_and_plan(
            &foreign_units,
            &g,
            vec![selection(p0, &mapped, &[1, 2], &[1], 5)],
            &mut book,
            &mut men
        ),
        Err(E::TemplateProjection {
            selection: 0,
            error: TemplateProjectionError::ForeignPlacement
        })
    ));
    assert!(matches!(
        ReservedUnitMovementRoster::reserve_and_plan(
            &units,
            &g,
            vec![selection(p0, &mapped, &[1, 2], &[1], 4)],
            &mut book,
            &mut men
        ),
        Err(E::StartBeforeReservation {
            selection: 0,
            start_hour: 4,
            reservation_hour: 5
        })
    ));
    assert!(matches!(
        ReservedUnitMovementRoster::reserve_and_plan(
            &units,
            &g,
            vec![
                selection(p0, &mapped, &[1, 2], &[1], 5),
                selection(p0, &mapped, &[1, 2], &[1], 5)
            ],
            &mut book,
            &mut men
        ),
        Err(E::Plan(UnitMovementPlanError::DuplicateSource {
            first: 0,
            duplicate: 1
        }))
    ));
    assert!(matches!(
        ReservedUnitMovementRoster::reserve_and_plan(
            &units,
            &g,
            vec![
                selection(p0, &mapped, &[1, 2], &[1], 5),
                selection(p1, &mapped, &[2, 3], &[1], 5)
            ],
            &mut book,
            &mut men
        ),
        Err(E::Plan(UnitMovementPlanError::Route { selection: 1, .. }))
    ));
    assert_eq!((book, men), before);
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_arg_selected_declaration_reserved_from_synthetic_stock_and_static_route() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let countries = CountryDataset::load(&root, Date(1936, 1, 1)).unwrap();
    let units = UnitsDataset::load(&root).unwrap();
    let OobResolution::Projected(oob) =
        units.project_country_oob(&countries, "ARG", OobCommand::Oob, "ARG_1936")
    else {
        panic!("ARG OOB missing")
    };
    let map = WorldMap::load(&root).unwrap();
    let topology = Topology::load(&root, &map).unwrap();
    let graph = NavigationGraph::load(&root, &map, &topology).unwrap();
    let index = oob.project_division_placements(map.provinces.keys().copied());
    let p = index.placement_by_path(&[3, 0]).unwrap();
    let req = units.project_template_requirements(p).unwrap();
    let cat = Catalog::load(&root).unwrap();
    let mapped = req
        .map_exact_equipment_needs(
            &cat,
            &[
                EquipmentNeedSelection {
                    need_key: "infantry_equipment",
                    equipment_id: "infantry_equipment_0",
                    quantity: 400,
                },
                EquipmentNeedSelection {
                    need_key: "infantry_equipment",
                    equipment_id: "infantry_equipment_1",
                    quantity: 500,
                },
            ],
        )
        .unwrap();
    let mut book = ProductionBook::new(0);
    let mut men = ObservedManpowerBook::default();
    men.observe_initial("ARG", 9000).unwrap();
    for (equipment, quantity) in [
        ("infantry_equipment_0", 400),
        ("infantry_equipment_1", 500),
        ("infantry_equipment", 900),
    ] {
        book.observe_initial_stock(key("ARG", equipment), quantity)
            .unwrap();
    }
    let neighbor = graph
        .neighbors(p.province())
        .unwrap()
        .iter()
        .find(|n| {
            n.physical_border_pixels.is_some()
                && !n.declared_impassable
                && map.provinces[&n.province].kind == "land"
        })
        .unwrap()
        .province;
    let mut roster = ReservedUnitMovementRoster::reserve_and_plan(
        &units,
        &graph,
        vec![ReservedUnitMovementSelection {
            motion: UnitMovementSelection {
                placement: *p,
                layer: PathLayer::PhysicalExcludingDeclaredImpassable,
                route: vec![p.province(), neighbor],
                travel_hours: vec![3],
                start_hour: 0,
            },
            mapped: &mapped,
        }],
        &mut book,
        &mut men,
    )
    .unwrap();
    assert_eq!(roster.reservations()[0].declaration_path, [3, 0]);
    assert_eq!(men.count("ARG"), Some(0));
    assert_eq!(
        book.stock_count(&key("ARG", "infantry_equipment_0")),
        Some(0)
    );
    assert_eq!(
        book.stock_count(&key("ARG", "infantry_equipment_1")),
        Some(0)
    );
    assert_eq!(
        book.stock_count(&key("ARG", "infantry_equipment")),
        Some(900)
    );
    let before = (book.clone(), men.clone());
    let batch = roster.advance_budgeted(3, 1).unwrap();
    assert!(batch.roster_complete);
    assert_eq!(
        (batch.receipts[0].arrival.from, batch.receipts[0].arrival.to),
        (12364, neighbor)
    );
    assert_eq!(batch.receipts[0].source.selected_country_tag, "ARG");
    assert_eq!(p.province(), 12364);
    assert_eq!((book, men), before);
}

#[test]
fn mixed_country_batch_matches_previous_sequential_clone_receipts_and_first_error() {
    use hoi4_data_engine::production::{CreditProgress, LineCredit};
    let (mut countries, mut units) = fixture();
    // Physical source identity is path + declaration index, even across
    // countries. Give BBB a genuinely distinct explicit source file.
    countries.snapshots.insert(
        "BBB".into(),
        read_country_snapshot("oob=other", Date(1936, 1, 1)).unwrap(),
    );
    units.history.insert("other".into(),parse_history_file("other.txt".into(),"division_template={name=A regiments={one={x=0 y=0}}} units={division={name=Other location=1 division_template=A}}").unwrap());
    let aaa = oob(&countries, &units, "AAA").project_division_placements([1, 2, 3]);
    let OobResolution::Projected(other_oob) =
        units.project_country_oob(&countries, "BBB", OobCommand::Oob, "other")
    else {
        panic!("fixture OOB missing")
    };
    let bbb = other_oob.project_division_placements([1, 2, 3]);
    let (first, second, other) = (
        &aaa.placements()[0],
        &aaa.placements()[1],
        &bbb.placements()[0],
    );
    let cat = catalog();
    let map_a = units
        .project_template_requirements(first)
        .unwrap()
        .map_exact_equipment_needs(&cat, &[row("v0", 3), row("v1", 4)])
        .unwrap();
    let map_b = units
        .project_template_requirements(other)
        .unwrap()
        .map_exact_equipment_needs(&cat, &[row("v1", 7)])
        .unwrap();
    let graph = graph();
    for adequate in [true, false] {
        let (mut book, mut men) = books(4, 20, 6, if adequate { 8 } else { 7 });
        book.add_line(
            "unrelated_active",
            key("BBB", "v1"),
            CreditProgress::from_observed_effective_cost(1000, 4).unwrap(),
        )
        .unwrap();
        book.apply_slice(
            5,
            &[LineCredit {
                line: "unrelated_active",
                credit_milli: 1500,
            }],
        )
        .unwrap();
        for i in 0..256 {
            book.observe_initial_stock(key("BBB", &format!("untouched_{i:04}")), i)
                .unwrap();
        }
        let before = (book.clone(), men.clone());
        let (mut old_book, mut old_men) = before.clone();
        let mut reference = Vec::new();
        let mut error = None;
        for (i, (placement, mapped)) in [(first, &map_a), (other, &map_b), (second, &map_a)]
            .into_iter()
            .enumerate()
        {
            match old_book.reserve_mapped_template_needs(
                &mut old_men,
                placement.source().selected_country_tag,
                mapped,
                1,
            ) {
                Ok(reservation) => reference.push(UnitRosterReservation {
                    selection: i,
                    source: placement.source(),
                    declaration_path: placement.declaration().path.as_slice(),
                    template_path: placement.template().path.as_slice(),
                    reserved_hour: 5,
                    reservation,
                }),
                Err(e) => {
                    error = Some(ReservedUnitMovementError::Allocation {
                        selection: i,
                        error: e,
                    });
                    break;
                }
            }
        }
        let result = ReservedUnitMovementRoster::reserve_and_plan(
            &units,
            &graph,
            vec![
                selection(first, &map_a, &[1, 2], &[1], 5),
                selection(other, &map_b, &[1, 2], &[2], 5),
                selection(second, &map_a, &[1, 2], &[3], 5),
            ],
            &mut book,
            &mut men,
        );
        if adequate {
            let roster = result.unwrap();
            assert!(error.is_none());
            assert_eq!(roster.reservations(), reference);
            assert_eq!((book, men), (old_book, old_men));
            assert_eq!(roster.roster().clock(), 5);
            assert_eq!(
                roster
                    .reservations()
                    .iter()
                    .map(|row| row.reservation.manpower_after)
                    .collect::<Vec<_>>(),
                vec![Some(10), Some(70), Some(0)]
            );
        } else {
            let expected = error.unwrap();
            assert!(matches!(
                expected,
                ReservedUnitMovementError::Allocation { selection: 2, .. }
            ));
            assert_eq!(result.unwrap_err(), expected);
            assert_eq!((book, men), before);
        }
    }
}
