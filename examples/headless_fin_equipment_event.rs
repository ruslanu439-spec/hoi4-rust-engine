//! Explicit original FIN event projection into one producer-aware observed
//! scenario bucket. No stock aggregation, sender debit, or automatic effects.
//! cargo run --offline --locked --release --example headless_fin_equipment_event -- <installation>
use hoi4_data_engine::{
    event_runtime::{EventProjectionError, EventRuntime, EventScope, ExplicitEventOccurrence},
    events::{Catalog as EventCatalog, EventKind, FileKind},
    focus_rules::FocusProgress,
    history::Date,
    on_actions::{PulseCatalog, PulseRunner},
    production::Catalog as EquipmentCatalog,
    runtime::RuntimeWorld,
    scheduler::GameHour,
    script::{Entry, Value},
    triggers::Truth,
    units::declared_equipment_archetype,
};
use std::{
    fs,
    path::{Path, PathBuf},
};
const ITEM: &str = "infantry_equipment_1";
const ID: &str = "AAT_Sweden_flashpoints.15";

fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(root) = args.next() else {
        eprintln!(
            "Usage: cargo run --release --example headless_fin_equipment_event -- <installation>"
        );
        std::process::exit(2)
    };
    if args.next().is_some() {
        std::process::exit(2)
    }
    let root = PathBuf::from(root);
    let file = Path::new("events/AAT_Sweden.txt");
    let mut events = EventCatalog::default();
    assert!(events.add_text(
        file.into(),
        FileKind::Events,
        &fs::read_to_string(root.join(file)).expect("original event source")
    ));
    events.finish();
    assert_eq!(events.events[ID].len(), 1);
    // Exact original targeted FIN call; no search by guessed country or event.
    let calls:Vec<_>=events.event_calls.iter().enumerate().filter_map(|(i,call)|{
        if call.kind!=EventKind::Country||call.target.as_deref()!=Some(ID)||events.files[call.source.file].path!=file{return None}
        let mut parent=call.source.clone();parent.entry_path.pop()?;
        matches!(events.entry(&parent),Some(Entry::Assign{key,op,value:Value::Block(_)})if key=="FIN"&&op=="=").then_some(i)
    }).collect();
    let [call_index] = calls.as_slice() else {
        panic!("expected unique FIN caller")
    };
    let equipment = EquipmentCatalog::load(&root).expect("original equipment");
    let proof = declared_equipment_archetype(&equipment, ITEM).expect("verified exact variant");
    assert_eq!(proof.archetype.id, "infantry_equipment");
    let scope = EventScope::Country("FIN".into());
    let info = EventRuntime::new(&events)
        .inspect_call(*call_index, &scope)
        .expect("literal call");
    assert_eq!(
        (info.event_id.as_str(), info.delay_hours, info.option_count),
        (ID, 96, 1)
    );
    println!(
        "Read-only original call: event={} source={} delay={}h, one explicit option, literal recipient FIN.",
        info.event_id,
        file.display(),
        info.delay_hours
    );
    println!(
        "Verified direct equipment variant={} archetype={} source={}",
        proof.variant.id, proof.archetype.id, proof.variant.source_path
    );
    let mut world = RuntimeWorld::load(&root, Date(1936, 1, 1)).expect("runtime facts");
    // Explicit independent synthetic producer-specific counts, not actual
    // starting stocks nor evidence of a transfer out of Sweden.
    for (recipient, item, producer, qty) in [
        ("FIN", ITEM, "SWE", 1000),
        ("FIN", ITEM, "FIN", 200),
        ("FIN", "infantry_equipment_0", "SWE", 300),
        ("SWE", ITEM, "SWE", 700),
    ] {
        world
            .observe_confirmed_equipment_stock_bucket(
                &equipment, recipient, item, producer, qty, true,
            )
            .expect("caller-confirmed exact bucket");
    }
    let pulses = PulseCatalog::default();
    let focus = FocusProgress::default();
    let mut runner = PulseRunner::new(world, &pulses, vec![]).unwrap();
    let request = ExplicitEventOccurrence {
        call_index: *call_index,
        scope,
        scheduled_at: GameHour(0),
        caller_reached: Truth::True,
        draws: None,
        option: Some(0),
    };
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
        "Synthetic before: FIN exact item/SWE producer=1000; same FIN producer=200; other variant/SWE=300; SWE own bucket=700. Early execution rejected, target unchanged."
    );
    runner.advance_budgeted(GameHour(96), 1).unwrap();
    let receipt = runner
        .project_explicit_event(&events, request, &focus)
        .expect("explicit selected event option");
    assert_eq!(
        (
            receipt.event_id.as_str(),
            receipt.due,
            receipt.option,
            receipt.applied
        ),
        (ID, GameHour(96), Some(0), 1)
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
        runner.world().countries["FIN"].equipment_stock_bucket("infantry_equipment_0", "SWE"),
        Some(300)
    );
    assert_eq!(
        runner.world().countries["SWE"].equipment_stock_bucket(ITEM, "SWE"),
        Some(700)
    );
    println!(
        "Original option0 at caller-confirmed hour96: FIN exact item/SWE bucket 1000 -> 1500; three independent buckets unchanged."
    );
    println!(
        "PASS: no producer debit, aggregation across producers, ProductionBook synchronization, autonomous event choice or real game stock observation."
    );
}
