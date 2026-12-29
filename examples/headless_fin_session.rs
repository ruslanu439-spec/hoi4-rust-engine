//! Unified caller-directed FIN session over original selected declarations.
//! cargo run --offline --locked --release --example headless_fin_session -- <installation>
//! Explicit calendar, event, independent economy credits and static route are
//! separate commits in monotone caller order, not an atomic game tick.
use hoi4_data_engine::{
    WorldMap,
    country::CountryDataset,
    event_runtime::{EventProjectionError, EventRuntime, EventScope, ExplicitEventOccurrence},
    events::{Catalog as EventCatalog, EventKind, FileKind},
    focus_rules::FocusProgress,
    history::Date,
    navigation::{NavigationGraph, PathLayer},
    on_actions::{PulseCatalog, PulseRunner},
    production::*,
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, ClockLabel, DateLabel, GameHour, LeapPolicy},
    script::{Entry, Value},
    topology::Topology,
    triggers::Truth,
    units::*,
};
use std::{
    fs,
    path::{Path, PathBuf},
};
const ITEM: &str = "infantry_equipment_1";
const OLD_ITEM: &str = "infantry_equipment_0";
const SUPPORT: &str = "support_equipment_1";
const ID: &str = "AAT_Sweden_flashpoints.15";

fn key(equipment: &str) -> ProductionKey {
    ProductionKey {
        country: "FIN".into(),
        equipment: equipment.into(),
    }
}

pub fn run(root: &Path) {
    println!(
        "Original selected FIN history/OOB/definition/event declarations. All starting stock, manpower, factory/building counts, credits and travel hours are independent synthetic caller inputs. No game tick or automatic link between ledgers."
    );
    let countries = CountryDataset::load(root, Date(1936, 1, 1)).expect("original country history");
    let units = UnitsDataset::load(root).expect("original unit sources");
    let map = WorldMap::load(root).expect("original map");
    let topology = Topology::load(root, &map).expect("original topology");
    let graph = NavigationGraph::load(root, &map, &topology).expect("original static graph");
    let catalog = Catalog::load(root).expect("original production declarations");
    let OobResolution::Projected(oob) =
        units.project_country_oob(&countries, "FIN", OobCommand::SetOob, "FIN_1936")
    else {
        panic!("expected direct FIN_1936 OOB")
    };
    let placements = oob.project_division_placements_on_map(&map);
    let p = placements
        .placement_by_path(&[3, 0])
        .expect("literal FIN first selected declaration");
    assert_eq!(p.province(), 3137);
    let req = units
        .project_template_requirements(p)
        .expect("original template requirement");
    assert_eq!(req.declared_manpower, Some(6300));
    let needs = req.declared_need.as_ref().expect("complete original needs");
    assert_eq!(needs.len(), 2);
    assert_eq!(needs["infantry_equipment"], 610);
    assert_eq!(needs["support_equipment"], 30);
    println!(
        "Original FIN_1936 path={:?}, province={}, template={}, declared manpower={}, needs={:?}",
        p.declaration().path,
        p.province(),
        p.template().name.as_deref().unwrap_or("?"),
        req.declared_manpower.unwrap(),
        needs
    );
    let mapped = req
        .map_exact_equipment_needs(
            &catalog,
            &[
                EquipmentNeedSelection {
                    need_key: "infantry_equipment",
                    equipment_id: OLD_ITEM,
                    quantity: 110,
                },
                EquipmentNeedSelection {
                    need_key: "infantry_equipment",
                    equipment_id: ITEM,
                    quantity: 500,
                },
                EquipmentNeedSelection {
                    need_key: "support_equipment",
                    equipment_id: SUPPORT,
                    quantity: 30,
                },
            ],
        )
        .expect("caller-selected exact equipment variants");

    let file = Path::new("events/AAT_Sweden.txt");
    let mut events = EventCatalog::default();
    assert!(events.add_text(
        file.into(),
        FileKind::Events,
        &fs::read_to_string(root.join(file)).expect("original event source")
    ));
    events.finish();
    assert_eq!(events.events[ID].len(), 1);
    let calls:Vec<_>=events.event_calls.iter().enumerate().filter_map(|(i,call)|{
        if call.kind!=EventKind::Country||call.target.as_deref()!=Some(ID)||events.files[call.source.file].path!=file{return None}
        let mut parent=call.source.clone();parent.entry_path.pop()?;
        matches!(events.entry(&parent),Some(Entry::Assign{key,op,value:Value::Block(_)})if key=="FIN"&&op=="=").then_some(i)
    }).collect();
    let [call_index] = calls.as_slice() else {
        panic!("expected unique FIN caller")
    };
    let scope = EventScope::Country("FIN".into());
    let info = EventRuntime::new(&events)
        .inspect_call(*call_index, &scope)
        .expect("literal caller event");
    assert_eq!(
        (info.event_id.as_str(), info.delay_hours, info.option_count),
        (ID, 96, 1)
    );
    let request = ExplicitEventOccurrence {
        call_index: *call_index,
        scope,
        scheduled_at: GameHour(0),
        caller_reached: Truth::True,
        draws: None,
        option: Some(0),
    };

    let mut world = RuntimeWorld::load(root, Date(1936, 1, 1)).expect("canonical runtime");
    let fin = &mut world
        .countries
        .get_mut("FIN")
        .expect("FIN country")
        .triggers
        .country;
    assert_eq!(fin.manpower, None);
    fin.manpower = Some(6300);
    fin.military_factories = Some(5);
    let mut men = ObservedManpowerBook::default();
    assert_eq!(
        men.observe_initial_from_runtime(&world, &["FIN"]).unwrap()["FIN"],
        6300
    );
    // Producer-specific observations are independent, not ProductionBook
    // aggregate stock. This session never sums or synchronizes these buckets.
    for (recipient, item, producer, qty) in [
        ("FIN", ITEM, "SWE", 1000),
        ("FIN", ITEM, "FIN", 200),
        ("FIN", OLD_ITEM, "SWE", 300),
        ("SWE", ITEM, "SWE", 700),
    ] {
        world
            .observe_confirmed_equipment_stock_bucket(
                &catalog, recipient, item, producer, qty, true,
            )
            .expect("confirmed synthetic producer bucket");
    }

    let mut production = ProductionBook::new(0);
    for (item, n) in [(OLD_ITEM, 110), (ITEM, 0), (SUPPORT, 30)] {
        production.observe_initial_stock(key(item), n).unwrap();
    }
    let progress = CreditProgress::from_catalog_equipment_cost(&catalog, ITEM, 0)
        .expect("original direct cost");
    assert_eq!(progress.unit_cost_milli(), 500);
    println!(
        "Direct raw equipment cost={} milli-IC; {:?}",
        progress.unit_cost_milli(),
        progress.cost_basis()
    );
    production.add_line("arms", key(ITEM), progress).unwrap();
    let state = map.province_to_state[&p.province()];
    let infra = ConstructionKey {
        state,
        building: "infrastructure".into(),
    };
    let cost = ConstructionCost::from_catalog_building_base(&catalog, "infrastructure")
        .expect("original building cost");
    assert_eq!(cost.unit_cost_milli(), 6_000_000);
    println!(
        "Direct raw infrastructure cost={} milli-IC; {:?}",
        cost.unit_cost_milli(),
        cost.basis()
    );
    let mut construction = ConstructionBook::new(0, 6_000_000);
    construction
        .observe_initial_count(infra.clone(), 1)
        .unwrap();
    construction
        .add_line("infra", infra.clone(), 2, cost)
        .unwrap();
    let mut economy = ObservedEconomyBook::new(production, construction, men, 250_000).unwrap();

    let pulses = PulseCatalog::default();
    let focus = FocusProgress::default();
    let calendar = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap();
    let mut runner = PulseRunner::new_with_calendar(world, &pulses, vec![], calendar).unwrap();
    assert_eq!(runner.now(), GameHour(0));
    assert!(matches!(
        runner.project_explicit_event(&events, request.clone(), &focus),
        Err(EventProjectionError::WrongDue {
            due: GameHour(96),
            now: GameHour(0)
        })
    ));
    assert_eq!(
        runner.world().countries["FIN"].equipment_stock_bucket(ITEM, "SWE"),
        Some(1000)
    );
    println!(
        "hour0: early selected event rejects, explicit economic stocks 110/0/30, manpower6300, count1; runtime bucket 1000."
    );
    runner.advance_budgeted(GameHour(96), 1).unwrap();
    let event = runner
        .project_explicit_event(&events, request, &focus)
        .expect("caller-confirmed original event at due hour");
    assert_eq!(
        (
            event.event_id.as_str(),
            event.due,
            event.option,
            event.applied
        ),
        (ID, GameHour(96), Some(0), 1)
    );
    assert_eq!(
        ClockLabel::from_hour(runner.now(), &calendar).unwrap(),
        ClockLabel::new(DateLabel::new(1936, 1, 5), 0)
    );
    assert_eq!(
        runner.world().countries["FIN"].equipment_stock_bucket(ITEM, "SWE"),
        Some(1500)
    );
    assert_eq!(economy.production().stock_count(&key(ITEM)), Some(0));
    println!(
        "hour96 / 1936-01-05 00:00: explicit original event {} credits FIN/SWE producer bucket 1000 -> 1500; independent economic variant1 remains 0.",
        event.event_id
    );

    let neighbor = graph
        .neighbors(p.province())
        .expect("original graph node")
        .iter()
        .find(|n| {
            n.physical_border_pixels.is_some()
                && !n.declared_impassable
                && map.provinces[&n.province].kind == "land"
        })
        .expect("static original adjacent land province")
        .province;
    let selection = || ReservedUnitMovementSelection {
        motion: UnitMovementSelection {
            placement: *p,
            layer: PathLayer::PhysicalExcludingDeclaredImpassable,
            route: vec![p.province(), neighbor],
            travel_hours: vec![3],
            start_hour: 96,
        },
        mapped: &mapped,
    };
    let before = economy.clone();
    assert!(matches!(
        economy.reserve_and_plan_movement(&units, &graph, vec![selection()]),
        Err(ReservedUnitMovementError::Allocation { selection: 0, .. })
    ));
    assert_eq!(economy, before);
    println!(
        "After event, the independent stock shortage still blocks reservation; full economy unchanged. No producer aggregation."
    );

    // Same explicit monotone scenario hour, separate transaction. No rate is
    // derived from elapsed time or these independently observed factory counts.
    let pool = ObservedFactoryPool::from_country_facts(
        "FIN",
        &runner.world().countries["FIN"].triggers,
        ProductionFactoryKind::Military,
        2,
    )
    .unwrap();
    let slice = economy
        .apply_observed_factory_credit_slice(
            96,
            &[pool],
            &[LineFactoryAllocation {
                line: "arms",
                kind: ProductionFactoryKind::Military,
                assigned: 2,
            }],
            &[LineCredit {
                line: "arms",
                credit_milli: 250_000,
            }],
            &[LineCredit {
                line: "infra",
                credit_milli: 6_000_000,
            }],
        )
        .unwrap();
    assert_eq!(slice.end_hour, 96);
    assert_eq!(economy.last_hour(), 96);
    assert_eq!(economy.production().stock_count(&key(ITEM)), Some(500));
    assert_eq!(economy.construction().count(&infra), Some(2));
    assert_eq!(economy.remaining_equipment_budget_milli(), 0);
    assert_eq!(economy.construction().remaining_budget_milli(), 0);
    println!(
        "hour96: separately supplied factory count5/usable2/assigned2 and 250000 milli-IC credit -> 500 items; construction 6000000 -> infrastructure 1 to 2 in state{}.",
        state
    );
    let mut movement = economy
        .reserve_and_plan_movement(&units, &graph, vec![selection()])
        .expect("exact mapped reservation");
    assert_eq!(movement.reservation_hour(), 96);
    for item in [OLD_ITEM, ITEM, SUPPORT] {
        assert_eq!(economy.production().stock_count(&key(item)), Some(0));
    }
    assert_eq!(economy.manpower().count("FIN"), Some(0));
    assert_eq!(
        runner.world().countries["FIN"].triggers.country.manpower,
        Some(6300)
    );
    println!(
        "hour96: exact independent reservation debits 110 + 500 infantry variants, 30 support items, 6300 manpower; all balances zero. Canonical manpower remains 6300."
    );

    // Explicit next checkpoint in all three independent clocks: zero-credit
    // economics does not add output; movement uses the caller's duration.
    runner.advance_budgeted(GameHour(99), 1).unwrap();
    economy
        .apply_credit_slice(
            99,
            &[LineCredit {
                line: "arms",
                credit_milli: 0,
            }],
            &[LineCredit {
                line: "infra",
                credit_milli: 0,
            }],
        )
        .unwrap();
    let batch = movement.advance_budgeted(99, 1).unwrap();
    assert!(batch.roster_complete);
    assert_eq!(batch.receipts.len(), 1);
    assert_eq!(
        (
            batch.receipts[0].arrival.from,
            batch.receipts[0].arrival.to,
            batch.receipts[0].arrival.arrive_hour
        ),
        (3137, neighbor, 99)
    );
    assert_eq!(
        (runner.now(), economy.last_hour(), movement.roster().clock()),
        (GameHour(99), 99, 99)
    );
    assert_eq!(
        ClockLabel::from_hour(runner.now(), &calendar).unwrap(),
        ClockLabel::new(DateLabel::new(1936, 1, 5), 3)
    );
    assert_eq!(p.province(), 3137);
    assert_eq!(
        economy
            .production()
            .line("arms")
            .unwrap()
            .completed_quantity(),
        500
    );
    assert_eq!(economy.construction().count(&infra), Some(2));
    for item in [OLD_ITEM, ITEM, SUPPORT] {
        assert_eq!(economy.production().stock_count(&key(item)), Some(0));
    }
    assert_eq!(economy.manpower().count("FIN"), Some(0));
    assert_eq!(
        runner.world().countries["FIN"].triggers.country.manpower,
        Some(6300)
    );
    assert_eq!(
        runner.world().countries["FIN"].equipment_stock_bucket(ITEM, "SWE"),
        Some(1500)
    );
    assert_eq!(
        runner.world().countries["FIN"].equipment_stock_bucket(ITEM, "FIN"),
        Some(200)
    );
    assert_eq!(
        runner.world().countries["FIN"].equipment_stock_bucket(OLD_ITEM, "SWE"),
        Some(300)
    );
    assert_eq!(
        runner.world().countries["SWE"].equipment_stock_bucket(ITEM, "SWE"),
        Some(700)
    );
    println!(
        "hour99 / 1936-01-05 03:00: original static neighbor route 3137 -> {} completes via caller 3h duration; all three clocks=99, zero new credits, independent observed buckets unchanged.",
        neighbor
    );
    println!(
        "PASS: monotone caller chronology, separate verified commits and shortage rollback. No actual game tick, merged stockpile, auto synchronization, production rates, spawned unit or combat."
    );
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(root) = args.next() else {
        eprintln!("Usage: cargo run --release --example headless_fin_session -- <installation>");
        std::process::exit(2)
    };
    if args.next().is_some() {
        std::process::exit(2)
    }
    run(&PathBuf::from(root));
}
