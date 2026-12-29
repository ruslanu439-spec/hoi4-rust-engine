use hoi4_data_engine::{
    country::CountrySnapshot,
    effects::HaltReason,
    event_runtime::{
        EventProjectionError, EventRuntime, EventScope, ExplicitEventOccurrence, Issue, Phase,
    },
    events::{Catalog, EventKind, FileKind, SourceRef},
    focus_rules::FocusProgress,
    on_actions::{PulseCatalog, PulseRunner},
    runtime::{RuntimeAction, RuntimeBatchError, RuntimeWorld},
    scheduler::GameHour,
    script::{Entry, Value, parse},
    triggers::{Scope, Truth},
};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn root() -> PathBuf {
    PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"))
}
fn option_effects<'a>(catalog: &'a Catalog, id: &str, expected_name: &str) -> &'a [Entry] {
    let definitions = &catalog.events[id];
    assert_eq!(definitions.len(), 1);
    assert_eq!(definitions[0].kind, EventKind::Country);
    let body = catalog.body(&definitions[0].source).unwrap();
    assert!(body.iter().any(|e|matches!(e,Entry::Assign{ key,op,value:Value::Atom(v)} if key=="is_triggered_only" && op=="=" && v=="yes")));
    assert!(
        !body
            .iter()
            .any(|e| matches!(e,Entry::Assign{key,..} if key=="immediate" || key=="trigger"))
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
    let [
        Entry::Assign {
            key,
            op,
            value: Value::Atom(name),
        },
        effects @ ..,
    ] = options[0].as_slice()
    else {
        panic!("unexpected option metadata")
    };
    assert_eq!(
        (key.as_str(), op.as_str(), name.as_str()),
        ("name", "=", expected_name)
    );
    effects
}
fn assert_atom(entry: &Entry, command: &str, value: &str) {
    assert!(
        matches!(entry,Entry::Assign{key,op,value:Value::Atom(atom)} if key==command && op=="=" && atom==value)
    );
}
fn observed_world(tag: &str, manpower: Option<u64>) -> RuntimeWorld {
    let mut world = RuntimeWorld::default();
    for country in [tag, "GER"] {
        world.insert_country(country, &CountrySnapshot::default());
    }
    let active = world.countries.get_mut(tag).unwrap();
    active.triggers.country.manpower = manpower;
    active.country_political_power = Some(150.0);
    active.variables.insert("unrelated".into(), 7.0);
    world
        .countries
        .get_mut("GER")
        .unwrap()
        .triggers
        .country
        .manpower = Some(123);
    world
}
fn exact_indexed_china_call(catalog: &Catalog) -> usize {
    let calls:Vec<_>=catalog.event_calls.iter().enumerate().filter_map(|(index,call)| {
        if call.kind!=EventKind::Country || call.target.as_deref()!=Some("china.11") || catalog.files[call.source.file].path!=Path::new("events/China.txt") {return None;}
        let mut parent:SourceRef=call.source.clone();
        parent.entry_path.pop()?;
        matches!(catalog.entry(&parent),Some(Entry::Assign{key,op,value:Value::Block(_)} ) if key=="PRC" && op=="=").then_some(index)
    }).collect();
    assert_eq!(
        calls.len(),
        1,
        "exactly one literal PRC caller, not the effect-tooltip example"
    );
    let index = calls[0];
    let call = &catalog.event_calls[index];
    let Some(Entry::Assign {
        key,
        op,
        value: Value::Block(body),
    }) = catalog.entry(&call.source)
    else {
        panic!("missing call witness")
    };
    assert_eq!((key.as_str(), op.as_str()), ("country_event", "="));
    assert_eq!(body.len(), 1);
    assert_atom(&body[0], "id", "china.11");
    index
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_china_indexed_prc_event_atomically_debits_political_power_and_manpower() {
    let root = root();
    let file = Path::new("events/China.txt");
    let mut catalog = Catalog::default();
    assert!(catalog.add_text(
        file.into(),
        FileKind::Events,
        &fs::read_to_string(root.join(file)).unwrap()
    ));
    catalog.finish();
    let effects = option_effects(&catalog, "china.11", "china.11.a");
    assert_eq!(effects.len(), 2);
    assert_atom(&effects[0], "add_political_power", "-75");
    assert_atom(&effects[1], "add_manpower", "-5000");
    let call_index = exact_indexed_china_call(&catalog);
    let scope = EventScope::Country("PRC".into());
    let info = EventRuntime::new(&catalog)
        .inspect_call(call_index, &scope)
        .unwrap();
    assert_eq!(
        (info.event_id.as_str(), info.delay_hours, info.option_count),
        ("china.11", 0, 1)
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
    // Known local manpower/PP values are synthetic caller observations, not
    // actual campaign values or a claim that the surrounding China event ran.
    let mut runner =
        PulseRunner::new(observed_world("PRC", Some(10_000)), &pulses, vec![]).unwrap();
    let receipt = runner
        .project_explicit_event(&catalog, request.clone(), &progress)
        .unwrap();
    assert_eq!(receipt.call_source, catalog.event_calls[call_index].source);
    assert_eq!(receipt.event_source, catalog.events["china.11"][0].source);
    assert_eq!(
        (receipt.event_id.as_str(), receipt.applied, receipt.option),
        ("china.11", 2, Some(0))
    );
    let prc = &runner.world().countries["PRC"];
    assert_eq!(prc.country_political_power, Some(75.0));
    assert_eq!(prc.triggers.country.manpower, Some(5000));
    assert_eq!(prc.variables["unrelated"], 7.0);
    assert_eq!(
        runner.world().countries["GER"].triggers.country.manpower,
        Some(123)
    );
    assert_eq!(runner.now(), GameHour(0));
    // Both insufficient and unknown manpower must roll back the earlier PP
    // debit, rather than keeping the already-executed prefix.
    for (manpower, reason) in [
        (Some(4999), HaltReason::UnsupportedNumericValue),
        (None, HaltReason::MissingManpower),
    ] {
        let mut runner =
            PulseRunner::new(observed_world("PRC", manpower), &pulses, vec![]).unwrap();
        assert_eq!(
            runner.project_explicit_event(&catalog, request.clone(), &progress),
            Err(EventProjectionError::Halt {
                phase: Phase::Option(0),
                reason,
                path: vec![1]
            })
        );
        let prc = &runner.world().countries["PRC"];
        assert_eq!(prc.country_political_power, Some(150.0));
        assert_eq!(prc.triggers.country.manpower, manpower);
        assert_eq!(prc.variables["unrelated"], 7.0);
        assert_eq!(runner.now(), GameHour(0));
    }
    let mut runner =
        PulseRunner::new(observed_world("PRC", Some(10_000)), &pulses, vec![]).unwrap();
    let mut wrong = request.clone();
    wrong.caller_reached = Truth::Unknown;
    assert_eq!(
        runner.project_explicit_event(&catalog, wrong, &progress),
        Err(EventProjectionError::Issue(Issue::CallerNotVerified(
            Truth::Unknown
        )))
    );
    let mut wrong = request;
    wrong.scope = EventScope::State {
        id: 7,
        recipient: "PRC".into(),
    };
    assert_eq!(
        runner.project_explicit_event(&catalog, wrong, &progress),
        Err(EventProjectionError::Issue(Issue::ScopeMismatch))
    );
    assert_eq!(
        runner.world().countries["PRC"].country_political_power,
        Some(150.0)
    );
    assert_eq!(
        runner.world().countries["PRC"].triggers.country.manpower,
        Some(10_000)
    );
}

fn witness_decision_calls(entries: &[Entry], found: &mut usize) {
    for entry in entries {
        match entry {
            Entry::Assign {
                key,
                op,
                value: Value::Block(body),
            } => {
                if key=="country_event" && op=="=" && body.iter().any(|e|matches!(e,Entry::Assign{key,op,value:Value::Atom(id)} if key=="id" && op=="=" && id=="SEA_warlords.20")) {
                    assert_eq!(body.len(),1);
                    assert_atom(&body[0],"id","SEA_warlords.20");
                    *found+=1;
                }
                witness_decision_calls(body, found);
            }
            Entry::Assign {
                value: Value::Tagged(_, body),
                ..
            }
            | Entry::Bare(Value::Block(body) | Value::Tagged(_, body)) => {
                witness_decision_calls(body, found)
            }
            _ => {}
        }
    }
}
#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_sea_warlords_option_adds_manpower_only_in_explicitly_selected_scope() {
    let root = root();
    let file = Path::new("events/SEA_Warlords.txt");
    let mut catalog = Catalog::default();
    assert!(catalog.add_text(
        file.into(),
        FileKind::Events,
        &fs::read_to_string(root.join(file)).unwrap()
    ));
    catalog.finish();
    let effects = option_effects(&catalog, "SEA_warlords.20", "SEA_warlords.20.a");
    assert_eq!(effects.len(), 1);
    assert_atom(&effects[0], "add_manpower", "5000");
    // The installed invocation resides in a decision with dynamic FROM,
    // outside the existing event/focus call catalog. Witness it without
    // pretending the decision was indexed or its routing/guard executed.
    let decisions = parse(
        &fs::read_to_string(root.join("common/decisions/CHI_warlord_decisions.txt")).unwrap(),
    )
    .unwrap();
    let mut found = 0;
    witness_decision_calls(&decisions, &mut found);
    assert_eq!(found, 1);
    assert!(
        !catalog
            .event_calls
            .iter()
            .any(|c| c.target.as_deref() == Some("SEA_warlords.20"))
    );
    let mut world = observed_world("YUN", Some(10_000));
    let report = world
        .execute_batch(&[RuntimeAction::Country("YUN", effects)])
        .unwrap();
    assert_eq!(report[0].applied, 1);
    assert_eq!(
        world.countries["YUN"].triggers.country.manpower,
        Some(15_000)
    );
    assert_eq!(world.countries["YUN"].country_political_power, Some(150.0));
    assert_eq!(world.countries["GER"].triggers.country.manpower, Some(123));
    world
        .countries
        .get_mut("YUN")
        .unwrap()
        .triggers
        .country
        .manpower = Some(u64::MAX - 4999);
    let error = world
        .execute_batch(&[RuntimeAction::Country("YUN", effects)])
        .unwrap_err();
    assert!(
        matches!(error,RuntimeBatchError::Halted{action_index:0,report} if report.halt.as_ref().is_some_and(|halt|halt.reason==HaltReason::UnsupportedNumericValue))
    );
    assert_eq!(
        world.countries["YUN"].triggers.country.manpower,
        Some(u64::MAX - 4999)
    );
    // A corrupt scope may not acquire manpower from the country primitive.
    world.countries.get_mut("YUN").unwrap().triggers.scope = Scope::State;
    assert!(
        world
            .execute_batch(&[RuntimeAction::Country("YUN", effects)])
            .is_err()
    );
    assert_eq!(
        world.countries["YUN"].triggers.country.manpower,
        Some(u64::MAX - 4999)
    );
}
