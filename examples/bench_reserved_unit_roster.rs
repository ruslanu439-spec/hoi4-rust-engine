//! Isolated synthetic reservation workload. Run:
//! cargo run --offline --locked --release --example bench_reserved_unit_roster
//! Compares former whole-ledger clone + sequential reserve path against the
//! current roster API. This does not measure gameplay, deployment or ticks.
use hoi4_data_engine::{
    country::{CountryDataset, read_country_snapshot},
    history::Date,
    navigation::{NavigationGraph, PathLayer},
    production::{
        Catalog, CreditProgress, Kind, LineCredit, ObservedManpowerBook, ProductionBook,
        ProductionKey,
    },
    topology::Topology,
    units::*,
};
use std::{collections::BTreeMap, time::Instant};
const UNRELATED: u64 = 50_000;
const ROUNDS: usize = 5;
fn key(country: &str, equipment: impl Into<String>) -> ProductionKey {
    ProductionKey {
        country: country.into(),
        equipment: equipment.into(),
    }
}
fn old_clone_sequential<'a>(
    units: &'a UnitsDataset,
    graph: &NavigationGraph,
    selections: Vec<ReservedUnitMovementSelection<'a, '_>>,
    production: &mut ProductionBook,
    manpower: &mut ObservedManpowerBook,
) -> Vec<UnitRosterReservation<'a>> {
    // Exact previous successful-path logic: same mapping identity check,
    // declared-needs revalidation and route plan before cloning ledgers.
    let reservation_hour = production.last_hour();
    let mut motions = Vec::with_capacity(selections.len());
    let mut mappings = Vec::with_capacity(selections.len());
    for selected in selections {
        let placement = &selected.motion.placement;
        assert_eq!(selected.mapped.source(), placement.source());
        assert!(std::ptr::eq(
            selected.mapped.template_path(),
            placement.template().path.as_slice()
        ));
        assert!(selected.motion.start_hour >= reservation_hour);
        let requirements = units.project_template_requirements(placement).unwrap();
        assert_eq!(
            selected.mapped.declared_manpower(),
            requirements.declared_manpower
        );
        let expected = requirements.declared_need.as_ref().unwrap();
        let mut chosen = BTreeMap::<&str, u64>::new();
        for row in selected.mapped.rows() {
            assert!(row.quantity != 0 && expected.contains_key(&row.need_key));
            let current = chosen.entry(row.need_key.as_str()).or_default();
            *current = current.checked_add(row.quantity).unwrap();
        }
        assert!(
            expected
                .iter()
                .all(|(key, amount)| chosen.get(key.as_str()).copied().unwrap_or(0) == *amount)
        );
        motions.push(selected.motion);
        mappings.push(selected.mapped);
    }
    let roster = UnitMovementRoster::new(graph, motions).unwrap();
    // In the previous production implementation the private roster.clock was
    // assigned reservation_hour here; that single assignment has no bearing
    // on stock debit timing. Compare current public clock independently.
    let mut production_draft = production.clone();
    let mut manpower_draft = manpower.clone();
    let mut reservations = Vec::with_capacity(mappings.len());
    for (selection, mapped) in mappings.into_iter().enumerate() {
        let placement = roster.selection(selection).unwrap().placement();
        let reservation = production_draft
            .reserve_mapped_template_needs(
                &mut manpower_draft,
                placement.source().selected_country_tag,
                mapped,
                1,
            )
            .unwrap();
        reservations.push(UnitRosterReservation {
            selection,
            source: placement.source(),
            declaration_path: placement.declaration().path.as_slice(),
            template_path: placement.template().path.as_slice(),
            reserved_hour: reservation_hour,
            reservation,
        });
    }
    *production = production_draft;
    *manpower = manpower_draft;
    reservations
}

fn main() {
    let mut countries = CountryDataset::default();
    for tag in ["AAA", "BBB"] {
        countries.snapshots.insert(
            tag.into(),
            read_country_snapshot(
                if tag == "AAA" {
                    "oob=shared"
                } else {
                    "oob=other"
                },
                Date(1936, 1, 1),
            )
            .unwrap(),
        );
    }
    let mut units = UnitsDataset::default();
    units.history.insert("shared".into(),parse_history_file("shared.txt".into(),"division_template={name=A regiments={one={x=0 y=0}}} units={division={name=First location=1 division_template=A} division={name=Second location=1 division_template=A}}").unwrap());
    units.history.insert("other".into(),parse_history_file("other.txt".into(),"division_template={name=A regiments={one={x=0 y=0}}} units={division={name=Other location=1 division_template=A}}").unwrap());
    units.definition_files.insert(
        "stock".into(),
        parse_definitions_file(
            "common/units/stock.txt".into(),
            "sub_units={one={manpower=10 need={base=7}}}",
        )
        .unwrap(),
    );
    units.definitions_attempted = 1;
    let placements = |tag| {
        let OobResolution::Projected(oob) = units.project_country_oob(
            &countries,
            tag,
            OobCommand::Oob,
            if tag == "AAA" { "shared" } else { "other" },
        ) else {
            panic!("missing fixture")
        };
        oob.project_division_placements([1, 2, 3])
    };
    let aaa = placements("AAA");
    let bbb = placements("BBB");
    let p0 = &aaa.placements()[0];
    let p1 = &bbb.placements()[0];
    let p2 = &aaa.placements()[1];
    let cat = Catalog::from_text(
        Kind::Equipment,
        "equipment.txt",
        "equipments={base={is_archetype=yes} v0={archetype=base} v1={archetype=base}}",
    );
    let a = units
        .project_template_requirements(p0)
        .unwrap()
        .map_exact_equipment_needs(
            &cat,
            &[
                EquipmentNeedSelection {
                    need_key: "base",
                    equipment_id: "v0",
                    quantity: 3,
                },
                EquipmentNeedSelection {
                    need_key: "base",
                    equipment_id: "v1",
                    quantity: 4,
                },
            ],
        )
        .unwrap();
    let b = units
        .project_template_requirements(p1)
        .unwrap()
        .map_exact_equipment_needs(
            &cat,
            &[EquipmentNeedSelection {
                need_key: "base",
                equipment_id: "v1",
                quantity: 7,
            }],
        )
        .unwrap();
    let graph = NavigationGraph::from_topology(
        [1, 2, 3],
        &Topology {
            physical_borders: BTreeMap::from([((1, 2), 3), ((2, 3), 5)]),
            special_links: vec![],
            railways: vec![],
            supply_nodes: vec![],
            warnings: vec![],
        },
        BTreeMap::new(),
    )
    .unwrap();
    let selections = || {
        [(p0, &a), (p1, &b), (p2, &a)]
            .into_iter()
            .map(|(placement, mapped)| ReservedUnitMovementSelection {
                motion: UnitMovementSelection {
                    placement: *placement,
                    layer: PathLayer::Physical,
                    route: vec![1, 2],
                    travel_hours: vec![2],
                    start_hour: 5,
                },
                mapped,
            })
            .collect()
    };
    let mut base_book = ProductionBook::new(4);
    for (country, equipment, count) in [
        ("AAA", "v0", 6),
        ("AAA", "v1", 8),
        ("BBB", "v1", 50),
        ("AAA", "base", 100),
    ] {
        base_book
            .observe_initial_stock(key(country, equipment), count)
            .unwrap();
    }
    for i in 0..UNRELATED {
        base_book
            .observe_initial_stock(key("BBB", format!("unrelated_{i:05}")), i)
            .unwrap();
    }
    base_book
        .add_line(
            "active_credit_line",
            key("BBB", "v1"),
            CreditProgress::from_observed_effective_cost(1000, 4).unwrap(),
        )
        .unwrap();
    base_book
        .apply_slice(
            5,
            &[LineCredit {
                line: "active_credit_line",
                credit_milli: 1500,
            }],
        )
        .unwrap();
    let mut base_manpower = ObservedManpowerBook::default();
    base_manpower.observe_initial("AAA", 25).unwrap();
    base_manpower.observe_initial("BBB", 80).unwrap();
    let (mut old_times, mut current_times) = (Vec::new(), Vec::new());
    for round in 0..ROUNDS {
        // Setup independently outside timed sections.
        let (mut old_book, mut old_men) = (base_book.clone(), base_manpower.clone());
        let (mut current_book, mut current_men) = (base_book.clone(), base_manpower.clone());
        let old_input = selections();
        let current_input = selections();
        let old = || {
            let start = Instant::now();
            let receipts =
                old_clone_sequential(&units, &graph, old_input, &mut old_book, &mut old_men);
            old_times.push(start.elapsed().as_secs_f64() * 1000.);
            receipts
        };
        let current = || {
            let start = Instant::now();
            let roster = ReservedUnitMovementRoster::reserve_and_plan(
                &units,
                &graph,
                current_input,
                &mut current_book,
                &mut current_men,
            )
            .unwrap();
            current_times.push(start.elapsed().as_secs_f64() * 1000.);
            roster
        };
        let (reference, roster) = if round % 2 == 0 {
            (old(), current())
        } else {
            let roster = current();
            (old(), roster)
        };
        assert_eq!(roster.reservations(), reference);
        assert_eq!((current_book, current_men), (old_book, old_men));
        assert_eq!(roster.roster().clock(), 5);
    }
    let median = |times: &[f64]| {
        let mut times = times.to_vec();
        times.sort_by(f64::total_cmp);
        times[times.len() / 2]
    };
    let old_median = median(&old_times);
    let current_median = median(&current_times);
    println!(
        "synthetic {UNRELATED} unrelated stock keys; 3 selected declarations / {ROUNDS} rounds"
    );
    println!("old clone+sequential (ms): {old_times:?}; current roster (ms): {current_times:?}");
    println!(
        "median {old_median:.3} -> {current_median:.3} ms ({:.2}x); exact all receipts and entire ledger equality",
        old_median / current_median
    );
}
