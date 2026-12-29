use hoi4_data_engine::{
    effects::RuntimeFacts,
    event_runtime::{EventScope, ExplicitEventOccurrence, Issue},
    events::{Catalog, FileKind},
    focus_rules::FocusProgress,
    on_actions::{
        PulseCatalog, PulseScope, ScenarioBuildError, ScenarioIssue, ScenarioReceipt,
        ScenarioRunError, ScenarioRunner, ScenarioStep,
    },
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    triggers::{Scope, Truth},
};
fn fixture() -> (PulseCatalog, Catalog, RuntimeWorld) {
    let mut p = PulseCatalog::default();
    p.add_text("pulse.txt","on_actions={on_daily_GER={effect={if={limit={has_global_flag=start} set_global_flag=pulse}}} on_daily_GER={effect={if={limit={has_global_flag=event} set_country_flag=finished}}} on_daily_GER={effect={set_global_flag=bad unsupported=yes}}}").unwrap();
    let mut e = Catalog::default();
    assert!(e.add_text("events/scenario.txt".into(),FileKind::Events,r#"
    add_namespace=scenario
    country_event={id=scenario.1 is_triggered_only=yes option={country_event={id=scenario.2} country_event={id=scenario.3} country_event={id=scenario.4}}}
    country_event={id=scenario.2 is_triggered_only=yes hidden=yes immediate={set_global_flag=start}}
    country_event={id=scenario.3 is_triggered_only=yes trigger={has_global_flag=pulse date>1936.1.1}
       immediate={set_global_flag=event} option={trigger={has_global_flag=event} set_country_flag=event}}
    country_event={id=scenario.4 is_triggered_only=yes immediate={set_global_flag=bad} option={trigger={has_global_flag=missing} set_country_flag=bad}}
 "#));
    e.finish();
    let mut w = RuntimeWorld::default();
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("GER".into());
    w.countries.insert("GER".into(), f);
    (p, e, w)
}
fn pulse(declaration: usize, at: u64) -> ScenarioStep {
    ScenarioStep::Pulse {
        at: GameHour(at),
        declaration,
        scope: PulseScope::Country("GER".into()),
    }
}
fn event(call_index: usize, at: u64, option: Option<usize>) -> ScenarioStep {
    ScenarioStep::Event {
        at: GameHour(at),
        request: ExplicitEventOccurrence {
            call_index,
            scope: EventScope::Country("GER".into()),
            scheduled_at: GameHour(at),
            caller_reached: Truth::True,
            draws: None,
            option,
        },
        progress: FocusProgress::default(),
    }
}
fn calendar() -> Option<CivilCalendar> {
    Some(CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap())
}
#[test]
fn exact_same_hour_order_and_budget_resume() {
    let (p, e, w) = fixture();
    let mut s = ScenarioRunner::new(
        w,
        &p,
        &e,
        vec![
            event(0, 24, None),
            pulse(0, 24),
            event(1, 24, Some(0)),
            pulse(1, 24),
        ],
        calendar(),
    )
    .unwrap();
    let a = s.advance_budgeted(2).unwrap();
    assert_eq!(a.receipts.len(), 2);
    assert!(!a.complete);
    assert!(matches!(&a.receipts[0],ScenarioReceipt::Event{index:0,receipt} if receipt.applied==1));
    assert!(matches!(&a.receipts[1],ScenarioReceipt::Pulse{index:1,receipt} if receipt.applied==1));
    let b = s.advance_budgeted(2).unwrap();
    assert!(b.complete);
    assert!(matches!(&b.receipts[0],ScenarioReceipt::Event{index:2,receipt} if receipt.applied==2));
    assert!(matches!(&b.receipts[1],ScenarioReceipt::Pulse{index:3,receipt} if receipt.applied==1));
    assert!(s.world().countries["GER"].triggers.country.flags["finished"]);
    assert!(s.world().countries["GER"].triggers.observed_date.is_none());
    assert_eq!(s.now(), GameHour(24));
    assert!(s.advance_budgeted(1).unwrap().receipts.is_empty());
}
#[test]
fn failed_event_and_pulse_stickily_stop_without_replaying_prefix() {
    let (p, e, w) = fixture();
    let mut s = ScenarioRunner::new(
        w,
        &p,
        &e,
        vec![event(0, 24, None), event(2, 48, Some(0)), pulse(0, 48)],
        calendar(),
    )
    .unwrap();
    let err = s.advance_budgeted(3).unwrap_err();
    assert!(
        matches!(&err,ScenarioRunError::Halted{failure,receipts} if receipts.len()==1 && failure.index==1 && failure.at==GameHour(48) && matches!(failure.issue,ScenarioIssue::Event(hoi4_data_engine::event_runtime::EventProjectionError::Issue(Issue::OptionGate(Truth::Unknown)))))
    );
    assert!(s.world().global_flags["start"]);
    assert!(!s.world().global_flags.contains_key("bad"));
    assert_eq!(s.now(), GameHour(24));
    assert!(
        matches!(s.advance_budgeted(3),Err(ScenarioRunError::Halted{receipts,..}) if receipts.is_empty())
    );
    let (p, e, w) = fixture();
    let mut s = ScenarioRunner::new(
        w,
        &p,
        &e,
        vec![event(0, 24, None), pulse(2, 48), pulse(0, 48)],
        calendar(),
    )
    .unwrap();
    assert!(
        matches!(s.advance_budgeted(3),Err(ScenarioRunError::Halted{failure,receipts}) if failure.index==1 && receipts.len()==1 && matches!(failure.issue,ScenarioIssue::Pulse(_)))
    );
    assert!(s.world().global_flags["start"]);
    assert!(!s.world().global_flags.contains_key("bad"));
    assert_eq!(s.now(), GameHour(48));
}
#[test]
fn preflight_rejects_wrong_hour_order_choice_and_empty_budget() {
    let (p, e, w) = fixture();
    assert!(matches!(
        ScenarioRunner::new(w, &p, &e, vec![pulse(0, 4), event(0, 3, None)], calendar()),
        Err(ScenarioBuildError::Backwards { index: 1, .. })
    ));
    let (p, e, w) = fixture();
    let mut ev = event(0, 4, None);
    if let ScenarioStep::Event { request, .. } = &mut ev {
        request.scheduled_at = GameHour(3)
    }
    assert!(matches!(
        ScenarioRunner::new(w, &p, &e, vec![ev], calendar()),
        Err(ScenarioBuildError::WrongDue { index: 0, .. })
    ));
    let (p, e, w) = fixture();
    assert!(matches!(
        ScenarioRunner::new(w, &p, &e, vec![event(1, 4, None)], calendar()),
        Err(ScenarioBuildError::Event {
            index: 0,
            issue: Issue::InvalidOption
        })
    ));
    let (p, e, w) = fixture();
    let mut s = ScenarioRunner::new(w, &p, &e, vec![], calendar()).unwrap();
    assert!(matches!(
        s.advance_budgeted(0),
        Err(ScenarioRunError::ZeroBudget)
    ));
    assert!(s.advance_budgeted(1).unwrap().complete);
}

#[test]
#[ignore = "requires original installation via HOI4_DIR"]
fn original_ins_refund_option_updates_only_observed_local_variable() {
    use std::path::{Path, PathBuf};
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let original = Path::new("events/TAOG_Indonesia.txt");
    let mut events = Catalog::default();
    assert!(events.add_text(
        original.into(),
        FileKind::Events,
        &std::fs::read_to_string(root.join(original)).unwrap()
    ));
    // The original event definition is exact. No literal original call site
    // was found; use an explicitly synthetic caller, not inferred dispatch.
    assert!(events.add_text("events/synthetic_ins_fixture_caller.txt".into(),FileKind::Events,"country_event={id=fixture_caller.1 is_triggered_only=yes option={country_event={id=INS_industrial_events.7}}}"));
    events.finish();
    let call_index = events
        .event_calls
        .iter()
        .position(|c| c.target.as_deref() == Some("INS_industrial_events.7"))
        .unwrap();
    assert_eq!(
        events.files[events.event_calls[call_index].source.file].path,
        Path::new("events/synthetic_ins_fixture_caller.txt")
    );
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("INS".into());
    let name = "INS_great_depression_country_resource_cost_oil";
    f.variables.insert(name.into(), 12.);
    f.variables.insert("unrelated".into(), 3.);
    let mut w = RuntimeWorld::default();
    w.countries.insert("INS".into(), f);
    let p = PulseCatalog::default();
    let req = ExplicitEventOccurrence {
        call_index,
        scope: EventScope::Country("INS".into()),
        scheduled_at: GameHour(0),
        caller_reached: Truth::True,
        draws: None,
        option: Some(0),
    };
    let mut r = ScenarioRunner::new(
        w,
        &p,
        &events,
        vec![ScenarioStep::Event {
            at: GameHour(0),
            request: req,
            progress: FocusProgress::default(),
        }],
        None,
    )
    .unwrap();
    let batch = r.advance_budgeted(1).unwrap();
    assert!(batch.complete);
    assert!(
        matches!(&batch.receipts[0],ScenarioReceipt::Event{index:0,receipt} if receipt.applied==1 && receipt.event_id=="INS_industrial_events.7" && events.files[receipt.event_source.file].path==original)
    );
    let f = &r.world().countries["INS"];
    assert_eq!(f.variables[name], 8.);
    assert_eq!(f.variables["unrelated"], 3.);
    assert!(r.world().global_flags.is_empty());
    assert!(f.triggers.country.flags.is_empty());
}
