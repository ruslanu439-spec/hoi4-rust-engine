use hoi4_data_engine::{
    effects::RuntimeFacts,
    event_runtime::{EventProjectionError, EventRuntime, EventScope, ExplicitEventOccurrence},
    events::{Catalog, EventKind, FileKind, documented_delay},
    focus_rules::FocusProgress,
    on_actions::{PulseCatalog, PulseRunner},
    runtime::RuntimeWorld,
    scheduler::GameHour,
    script::{Entry, Value},
    triggers::{Scope, Truth},
};
use std::path::{Path, PathBuf};
const ID: &str = "AAT_finland_national_defense.01";
const FLAG: &str = "FIN_aware_about_weapon_caches_flag";
const VARIABLE: &str = "FIN_state_with_weapon_caches";
const MODIFIER: &str = "FIN_weapon_caches_modifier";
fn find_calls(entries: &[Entry], prefix: &mut Vec<usize>, found: &mut Vec<Vec<usize>>) {
    for (i, entry) in entries.iter().enumerate() {
        prefix.push(i);
        match entry {
            Entry::Assign {
                key,
                op,
                value: Value::Block(body),
            } => {
                if key=="country_event" && op=="=" && body.iter().any(|e| matches!(e,Entry::Assign{key,op,value:Value::Atom(id)} if key=="id"&&op=="="&&id==ID)){
                    found.push(prefix.clone());
                }
                find_calls(body, prefix, found);
            }
            Entry::Bare(Value::Block(body)) => find_calls(body, prefix, found),
            _ => {}
        }
        prefix.pop();
    }
}

#[test]
#[ignore = "requires original installation via HOI4_DIR"]
fn original_finnish_weapon_cache_notice_projects_hidden_effects_not_tooltips() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let event_file = Path::new("events/AAT_Finland.txt");
    let caller_file = Path::new("common/on_actions/09_aat_on_actions.txt");
    let mut catalog = Catalog::default();
    assert!(catalog.add_text(
        event_file.into(),
        FileKind::Events,
        &std::fs::read_to_string(root.join(event_file)).unwrap()
    ));
    // Caller explicitly selects a uniquely witnessed original on_actions entry.
    // No hook, dynamic scope or surrounding guard is executed or inferred.
    let caller_text = std::fs::read_to_string(root.join(caller_file)).unwrap();
    let parsed = hoi4_data_engine::script::parse(&caller_text).unwrap();
    let mut paths = Vec::new();
    find_calls(&parsed, &mut Vec::new(), &mut paths);
    assert_eq!(paths.len(), 1);
    let entry_path = paths.pop().unwrap();
    let call_index = catalog
        .select_on_action_call_text(
            caller_file.into(),
            &caller_text,
            &entry_path,
            EventKind::Country,
            ID,
        )
        .unwrap();
    let source = catalog.event_calls[call_index].source.clone();
    assert_eq!(source.entry_path, entry_path);
    assert_eq!(catalog.files[source.file].path, caller_file);
    let Some(Entry::Assign {
        key,
        op,
        value: Value::Block(body),
    }) = catalog.entry(&source)
    else {
        panic!("not an original call")
    };
    assert_eq!(key, "country_event");
    assert_eq!(op, "=");
    assert_eq!(
        *body,
        hoi4_data_engine::script::parse(&format!("id={ID} hours=1")).unwrap()
    );
    let delay = documented_delay(body);
    assert_eq!(delay.base_hours, Some(1));
    catalog.finish();
    // GER is a hypothetical caller-observed recipient, not a historical claim.
    let scope = EventScope::Country("GER".into());
    let info = EventRuntime::new(&catalog)
        .inspect_call(call_index, &scope)
        .unwrap();
    assert_eq!(info.event_id, ID);
    assert_eq!(info.delay_hours, 1);
    assert_eq!(info.option_count, 1);
    let definition = &catalog.events[ID][0];
    let event_body = catalog.body(&definition.source).unwrap();
    let option = event_body
        .iter()
        .find_map(|entry| match entry {
            Entry::Assign {
                key,
                op,
                value: Value::Block(body),
            } if key == "option" && op == "=" => Some(body),
            _ => None,
        })
        .unwrap();
    assert!(option.iter().any(|e|matches!(e,Entry::Assign{key,op,value:Value::Atom(name)} if key=="name"&&op=="="&&name=="AAT_finland_national_defense.01.a")));

    // Synthetic local observations deliberately isolate the event, not the
    // surrounding on_state_control_changed sequence (whose routing is unknown).
    let mut w = RuntimeWorld::default();
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("GER".into());
    f.triggers.country.flags.insert(FLAG.into(), false);
    f.variables.insert(VARIABLE.into(), 7.);
    f.variables.insert("unrelated".into(), 2.);
    f.triggers
        .country
        .dynamic_modifiers
        .insert(MODIFIER.into(), false);
    let country_modifiers = f.triggers.country.dynamic_modifiers.clone();
    w.countries.insert("GER".into(), f);
    let mut st = RuntimeFacts::default();
    st.triggers.scope = Scope::State;
    st.triggers.state.id = Some(7);
    st.triggers
        .state
        .dynamic_modifiers
        .insert(MODIFIER.into(), false);
    st.triggers
        .state
        .dynamic_modifiers
        .insert("sentinel".into(), true);
    let state_modifiers = st.triggers.state.dynamic_modifiers.clone();
    w.states.insert(7, st);
    let p = PulseCatalog::default();
    let mut runner = PulseRunner::new(w, &p, vec![]).unwrap();
    let request = ExplicitEventOccurrence {
        call_index,
        scope,
        scheduled_at: GameHour(0),
        caller_reached: Truth::True,
        draws: None,
        option: Some(0),
    };
    assert!(matches!(
        runner.project_explicit_event(&catalog, request.clone(), &FocusProgress::default()),
        Err(EventProjectionError::WrongDue {
            due: GameHour(1),
            now: GameHour(0)
        })
    ));
    runner.advance_budgeted(GameHour(1), 1).unwrap();
    let receipt = runner
        .project_explicit_event(&catalog, request, &FocusProgress::default())
        .unwrap();
    assert_eq!(receipt.call_source, source);
    assert_eq!(receipt.event_id, ID);
    assert_eq!(receipt.event_source, definition.source);
    assert_eq!(receipt.applied, 2);
    assert_eq!(receipt.selected_branches, 0);
    assert_eq!(receipt.option, Some(0));
    let country = &runner.world().countries["GER"];
    let state = &runner.world().states[&7];
    assert_eq!(country.triggers.country.flags[FLAG], true);
    assert!(!country.variables.contains_key(VARIABLE));
    assert_eq!(country.variables["unrelated"], 2.);
    assert_eq!(
        country.triggers.country.dynamic_modifiers,
        country_modifiers
    );
    assert_eq!(state.triggers.state.dynamic_modifiers, state_modifiers);
    assert!(runner.world().global_flags.is_empty());

    // Separately select the known complete stock MTG pulse before this
    // original Finnish event. The supplied observations make MTG a no-op;
    // no causal relationship, automatic hook or actual campaign is claimed.
    use hoi4_data_engine::{
        history::Date,
        on_actions::{PulseScope, ScenarioReceipt, ScenarioRunner, ScenarioStep},
        scheduler::{CivilCalendar, DateLabel, LeapPolicy},
        scripted_effects::{ExpansionLimits, ScriptedEffectCatalog},
        scripted_triggers::ScriptedTriggerCatalog,
    };
    let mut pulses = PulseCatalog::default();
    let mut files: Vec<_> = std::fs::read_dir(root.join("common/on_actions"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt")))
        .collect();
    files.sort();
    for file in files {
        pulses
            .add_text(&file, &std::fs::read_to_string(&file).unwrap())
            .unwrap();
    }
    let mut world = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    let f = world.countries.get_mut("GER").unwrap();
    for idea in [
        "MTG_naval_treaty_adherent",
        "MTG_naval_treaty_cheating",
        "MTG_naval_treaty_adherent_reduced",
        "MTG_naval_treaty_cheating_reduced",
    ] {
        f.triggers.country.ideas.insert(idea.into(), false);
    }
    f.triggers.country.flags.insert(FLAG.into(), false);
    f.variables.insert(VARIABLE.into(), 7.);
    let before = f.triggers.country.dynamic_modifiers.clone();
    let mut s = ScenarioRunner::new(
        world,
        &pulses,
        &catalog,
        vec![
            ScenarioStep::Pulse {
                at: GameHour(0),
                declaration: 9,
                scope: PulseScope::Country("GER".into()),
            },
            ScenarioStep::Event {
                at: GameHour(1),
                request: ExplicitEventOccurrence {
                    call_index,
                    scope: EventScope::Country("GER".into()),
                    scheduled_at: GameHour(0),
                    caller_reached: Truth::True,
                    draws: None,
                    option: Some(0),
                },
                progress: FocusProgress::default(),
            },
        ],
        Some(CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap()),
    )
    .unwrap();
    let effects = ScriptedEffectCatalog::load_original(&root).unwrap();
    let triggers = ScriptedTriggerCatalog::load_original(&root).unwrap();
    let emap = [
        "MTG_naval_treaty_sync_ui_compliance_effect",
        "MTG_naval_treaty_mark_over_allowance_effect",
        "MTG_naval_treaty_clear_over_allowance_effect",
    ]
    .into_iter()
    .map(|name| {
        (
            name.into(),
            PathBuf::from("common/scripted_effects/00_scripted_effects.txt"),
        )
    })
    .collect();
    let tmap = [
        "has_naval_treaty_trigger",
        "has_naval_treaty_over_allowance_trigger",
    ]
    .into_iter()
    .map(|name| {
        (
            name.into(),
            PathBuf::from("common/scripted_triggers/00_scripted_triggers.txt"),
        )
    })
    .collect();
    s.prepare_scripted_effects_and_triggers(
        &effects,
        &emap,
        &triggers,
        &tmap,
        ExpansionLimits::default(),
    )
    .unwrap();
    let first = s.advance_budgeted(1).unwrap();
    assert!(!first.complete);
    assert!(
        matches!(&first.receipts[0],ScenarioReceipt::Pulse{index:0,receipt} if receipt.applied==0)
    );
    assert_eq!(s.world().countries["GER"].variables[VARIABLE], 7.);
    let second = s.advance_budgeted(1).unwrap();
    assert!(second.complete);
    assert!(
        matches!(&second.receipts[0],ScenarioReceipt::Event{index:1,receipt} if receipt.applied==2 && receipt.event_id==ID)
    );
    let f = &s.world().countries["GER"];
    assert!(f.triggers.country.flags[FLAG]);
    assert!(!f.variables.contains_key(VARIABLE));
    assert_eq!(f.triggers.country.dynamic_modifiers, before);
}

#[test]
fn malformed_hidden_effect_in_selected_option_rolls_back_immediate_and_local_prefix() {
    use hoi4_data_engine::{effects::HaltReason, event_runtime::Phase};
    let mut c = Catalog::default();
    assert!(c.add_text("events/hidden_rollback.txt".into(),FileKind::Events,r#"
       add_namespace=hidden_rollback
       country_event={id=hidden_rollback.1 is_triggered_only=yes option={country_event={id=hidden_rollback.2}}}
       country_event={id=hidden_rollback.2 is_triggered_only=yes
          immediate={hidden_effect={set_global_flag=temporary set_country_flag=temporary}}
          option={effect_tooltip={set_global_flag=display_only} hidden_effect={set_country_flag=prefix} hidden_effect=malformed}
       }
    "#));
    c.finish();
    let mut w = RuntimeWorld::default();
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("GER".into());
    w.countries.insert("GER".into(), f);
    let p = PulseCatalog::default();
    let mut r = PulseRunner::new(w, &p, vec![]).unwrap();
    let request = ExplicitEventOccurrence {
        call_index: 0,
        scope: EventScope::Country("GER".into()),
        scheduled_at: GameHour(0),
        caller_reached: Truth::True,
        draws: None,
        option: Some(0),
    };
    let err = r
        .project_explicit_event(&c, request, &FocusProgress::default())
        .unwrap_err();
    assert!(
        matches!(err,EventProjectionError::Halt{phase:Phase::Option(0),reason:HaltReason::InvalidShape,path} if path==vec![2])
    );
    assert!(r.world().countries["GER"].triggers.country.flags.is_empty());
    assert!(r.world().global_flags.is_empty());
}
