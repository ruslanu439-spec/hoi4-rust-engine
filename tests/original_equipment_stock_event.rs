use hoi4_data_engine::{
    country::CountrySnapshot,
    effects::{EquipmentStockObservationError, HaltReason},
    event_runtime::{
        EventProjectionError, EventRuntime, EventScope, ExplicitEventOccurrence, Phase,
    },
    events::{Catalog as EventCatalog, EventKind, FileKind, SourceRef},
    focus_rules::FocusProgress,
    history::Date,
    on_actions::{PulseCatalog, PulseRunner},
    production::{Catalog as EquipmentCatalog, Kind},
    runtime::{RuntimeWorld, WorldEquipmentStockObservationError},
    scheduler::GameHour,
    script::{Entry, Value},
    triggers::{Scope, Truth},
    units::declared_equipment_archetype,
};
use std::{
    fs,
    path::{Path, PathBuf},
};
const TYPE: &str = "infantry_equipment_1";
const ID: &str = "AAT_Sweden_flashpoints.15";

#[test]
fn world_stock_bucket_observation_requires_both_canonical_identities_and_exact_type_confirmation() {
    use EquipmentStockObservationError as Local;
    use WorldEquipmentStockObservationError::*;
    let catalog = EquipmentCatalog::from_text(
        Kind::Equipment,
        "common/units/equipment/fixture.txt",
        "equipments={base={is_archetype=yes} v0={archetype=base}}",
    );
    let mut w = RuntimeWorld::default();
    for tag in ["AAA", "BBB"] {
        w.insert_country(tag, &CountrySnapshot::default());
    }
    for (recipient, producer, expected) in [
        ("AAA", "ZZZ", "ZZZ"),
        ("ZZZ", "BBB", "ZZZ"),
        ("AAA", "ROOT", "ROOT"),
    ] {
        assert_eq!(
            w.observe_confirmed_equipment_stock_bucket(
                &catalog, recipient, "v0", producer, 7, true
            ),
            Err(MissingOrInvalidCountry {
                tag: expected.into()
            })
        );
    }
    w.countries.get_mut("BBB").unwrap().triggers.scope = Scope::State;
    assert_eq!(
        w.observe_confirmed_equipment_stock_bucket(&catalog, "AAA", "v0", "BBB", 7, true),
        Err(MissingOrInvalidCountry { tag: "BBB".into() })
    );
    w.countries.get_mut("BBB").unwrap().triggers.scope = Scope::Country;
    w.countries.get_mut("AAA").unwrap().triggers.country.tag = Some("BBB".into());
    assert_eq!(
        w.observe_confirmed_equipment_stock_bucket(&catalog, "AAA", "v0", "BBB", 7, true),
        Err(MissingOrInvalidCountry { tag: "AAA".into() })
    );
    w.countries.get_mut("AAA").unwrap().triggers.country.tag = Some("AAA".into());
    assert_eq!(
        w.observe_confirmed_equipment_stock_bucket(&catalog, "AAA", "v0", "BBB", 7, false),
        Err(Observation(Local::UnconfirmedBucket))
    );
    assert_eq!(
        w.observe_confirmed_equipment_stock_bucket(&catalog, "AAA", "base", "BBB", 7, true),
        Err(Observation(Local::UnverifiedEquipment))
    );
    assert_eq!(w.countries["AAA"].equipment_stock_bucket("v0", "BBB"), None);
    w.observe_confirmed_equipment_stock_bucket(&catalog, "AAA", "v0", "BBB", 7, true)
        .unwrap();
    assert_eq!(
        w.countries["AAA"].equipment_stock_bucket("v0", "BBB"),
        Some(7)
    );
    assert_eq!(
        w.observe_confirmed_equipment_stock_bucket(&catalog, "AAA", "v0", "BBB", 99, true),
        Err(Observation(Local::DuplicateBucket))
    );
    assert_eq!(
        w.countries["AAA"].equipment_stock_bucket("v0", "BBB"),
        Some(7)
    );
    assert_eq!(w.countries["BBB"].equipment_stock_bucket("v0", "BBB"), None);
}

fn atom(entry: &Entry, key: &str, value: &str) -> bool {
    matches!(entry,Entry::Assign{key:k,op,value:Value::Atom(v)} if k==key && op=="=" && v==value)
}
fn exact_event_catalog(root: &Path) -> (EventCatalog, usize) {
    let mut catalog = EventCatalog::default();
    let file = Path::new("events/AAT_Sweden.txt");
    assert!(catalog.add_text(
        file.into(),
        FileKind::Events,
        &fs::read_to_string(root.join(file)).unwrap()
    ));
    catalog.finish();
    let definitions = &catalog.events[ID];
    assert_eq!(definitions.len(), 1);
    let body = catalog.body(&definitions[0].source).unwrap();
    assert!(body.iter().any(|e| atom(e, "is_triggered_only", "yes")));
    assert!(
        !body
            .iter()
            .any(|e| matches!(e,Entry::Assign{key,..} if key=="trigger" || key=="immediate"))
    );
    let options: Vec<_> = body
        .iter()
        .filter_map(|e| match e {
            Entry::Assign {
                key,
                op,
                value: Value::Block(body),
            } if key == "option" && op == "=" => Some(body),
            _ => None,
        })
        .collect();
    assert_eq!(options.len(), 1);
    assert_eq!(options[0].len(), 3);
    assert!(atom(&options[0][0], "name", "AAT_Sweden_flashpoints.15.a"));
    assert!(
        matches!(&options[0][1],Entry::Assign{key,op,value:Value::Block(_)} if key=="ai_chance"&&op=="=")
    );
    let Entry::Assign {
        key,
        op,
        value: Value::Block(effect),
    } = &options[0][2]
    else {
        panic!("expected stock effect")
    };
    assert_eq!(
        (key.as_str(), op.as_str()),
        ("add_equipment_to_stockpile", "=")
    );
    assert_eq!(effect.len(), 3);
    assert!(atom(&effect[0], "type", TYPE));
    assert!(atom(&effect[1], "amount", "500"));
    assert!(atom(&effect[2], "producer", "SWE"));
    let matches:Vec<_>=catalog.event_calls.iter().enumerate().filter_map(|(index,call)|{
        if call.kind!=EventKind::Country || call.target.as_deref()!=Some(ID) || catalog.files[call.source.file].path!=file {return None;}
        let mut parent:SourceRef=call.source.clone();
        parent.entry_path.pop()?;
        matches!(catalog.entry(&parent),Some(Entry::Assign{key,op,value:Value::Block(_)} ) if key=="FIN" && op=="=").then_some(index)
    }).collect();
    assert_eq!(matches.len(), 1);
    let index = matches[0];
    let Some(Entry::Assign {
        key,
        op,
        value: Value::Block(call),
    }) = catalog.entry(&catalog.event_calls[index].source)
    else {
        panic!("exact call missing")
    };
    assert_eq!((key.as_str(), op.as_str()), ("country_event", "="));
    assert_eq!(call.len(), 2);
    assert!(atom(&call[0], "id", ID));
    assert!(atom(&call[1], "days", "4"));
    (catalog, index)
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_finnish_event_credits_only_explicit_swedish_type_bucket_once_with_exact_delay() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").unwrap());
    let (events, call_index) = exact_event_catalog(&root);
    let equipment = EquipmentCatalog::load(&root).unwrap();
    let proof = declared_equipment_archetype(&equipment, TYPE).unwrap();
    assert_eq!(proof.variant.id, TYPE);
    assert_eq!(proof.archetype.id, "infantry_equipment");
    assert!(proof.variant.source_path.ends_with("infantry.txt"));
    let scope = EventScope::Country("FIN".into());
    let info = EventRuntime::new(&events)
        .inspect_call(call_index, &scope)
        .unwrap();
    assert_eq!(
        (info.event_id.as_str(), info.delay_hours, info.option_count),
        (ID, 96, 1)
    );
    let request = ExplicitEventOccurrence {
        call_index,
        scope,
        scheduled_at: GameHour(0),
        caller_reached: Truth::True,
        draws: None,
        option: Some(0),
    };
    let pulses = PulseCatalog::default();
    let progress = FocusProgress::default();
    let world = |quantity: Option<u64>| {
        let mut w = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
        // Explicit synthetic literal buckets only. These observations are not
        // actual campaign stocks or evidence of a transfer from Sweden.
        if let Some(quantity) = quantity {
            w.observe_confirmed_equipment_stock_bucket(
                &equipment, "FIN", TYPE, "SWE", quantity, true,
            )
            .unwrap();
        }
        w.observe_confirmed_equipment_stock_bucket(&equipment, "FIN", TYPE, "FIN", 200, true)
            .unwrap();
        w.observe_confirmed_equipment_stock_bucket(
            &equipment,
            "FIN",
            "infantry_equipment_0",
            "SWE",
            300,
            true,
        )
        .unwrap();
        w.observe_confirmed_equipment_stock_bucket(&equipment, "SWE", TYPE, "SWE", 700, true)
            .unwrap();
        w
    };
    let mut r = PulseRunner::new(world(Some(1000)), &pulses, vec![]).unwrap();
    assert!(matches!(
        r.project_explicit_event(&events, request.clone(), &progress),
        Err(EventProjectionError::WrongDue {
            due: GameHour(96),
            now: GameHour(0)
        })
    ));
    assert_eq!(
        r.world().countries["FIN"].equipment_stock_bucket(TYPE, "SWE"),
        Some(1000)
    );
    r.advance_budgeted(GameHour(96), 1).unwrap();
    let receipt = r
        .project_explicit_event(&events, request.clone(), &progress)
        .unwrap();
    assert_eq!(receipt.call_source, events.event_calls[call_index].source);
    assert_eq!(receipt.event_source, events.events[ID][0].source);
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
        r.world().countries["FIN"].equipment_stock_bucket(TYPE, "SWE"),
        Some(1500)
    );
    assert_eq!(
        r.world().countries["FIN"].equipment_stock_bucket(TYPE, "FIN"),
        Some(200)
    );
    assert_eq!(
        r.world().countries["FIN"].equipment_stock_bucket("infantry_equipment_0", "SWE"),
        Some(300)
    );
    assert_eq!(
        r.world().countries["SWE"].equipment_stock_bucket(TYPE, "SWE"),
        Some(700)
    );
    assert_eq!(r.now(), GameHour(96));

    // A different producer bucket must never satisfy the selected literal
    // SWE producer. Overflow also leaves every observation unchanged.
    for (quantity, reason) in [
        (None, HaltReason::MissingEquipmentStockObservation),
        (Some(u64::MAX - 499), HaltReason::UnsupportedNumericValue),
    ] {
        let mut bad = PulseRunner::new(world(quantity), &pulses, vec![]).unwrap();
        bad.advance_budgeted(GameHour(96), 1).unwrap();
        assert_eq!(
            bad.project_explicit_event(&events, request.clone(), &progress),
            Err(EventProjectionError::Halt {
                phase: Phase::Option(0),
                reason,
                path: vec![0]
            })
        );
        assert_eq!(
            bad.world().countries["FIN"].equipment_stock_bucket(TYPE, "SWE"),
            quantity
        );
        assert_eq!(
            bad.world().countries["FIN"].equipment_stock_bucket(TYPE, "FIN"),
            Some(200)
        );
        assert_eq!(
            bad.world().countries["FIN"].equipment_stock_bucket("infantry_equipment_0", "SWE"),
            Some(300)
        );
        assert_eq!(
            bad.world().countries["SWE"].equipment_stock_bucket(TYPE, "SWE"),
            Some(700)
        );
        assert_eq!(bad.now(), GameHour(96));
    }
}
