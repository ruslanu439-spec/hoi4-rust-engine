use hoi4_data_engine::{
    effects::RuntimeFacts,
    event_runtime::{EventScope, ExplicitEventOccurrence, Issue},
    events::{Catalog, FileKind},
    focus_rules::FocusProgress,
    on_actions::{
        PulseCatalog, PulseScope, RecurringScenarioBuildError, RecurringScenarioReceipt,
        RecurringScenarioRunError, RecurringScenarioRunner, RecurringScenarioSelection,
        ScenarioIssue, Schedule, Selection,
    },
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    triggers::{Scope, Truth},
};
fn fixture() -> (RuntimeWorld, PulseCatalog, Catalog) {
    let mut p = PulseCatalog::default();
    p.add_text("pulse.txt","on_actions={on_daily_GER={effect={add_to_variable={x=1}}} on_daily_GER={effect={if={limit={has_global_flag=seen} add_to_variable={x=10}}}} on_daily_GER={effect={set_global_flag=broken unsupported=yes}}}").unwrap();
    let mut c = Catalog::default();
    assert!(c.add_text("events/recurring.txt".into(),FileKind::Events,r#"
   add_namespace=recurring
   country_event={id=recurring.1 is_triggered_only=yes option={country_event={id=recurring.2} country_event={id=recurring.3}}}
   country_event={id=recurring.2 is_triggered_only=yes hidden=yes trigger={check_variable={x=1}} immediate={set_global_flag=seen}}
   country_event={id=recurring.3 is_triggered_only=yes hidden=yes immediate={set_global_flag=broken unsupported=yes}}
 "#));
    c.finish();
    let mut w = RuntimeWorld::default();
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("GER".into());
    f.variables.insert("x".into(), 0.);
    w.countries.insert("GER".into(), f);
    (w, p, c)
}
fn pulse(declaration: usize, first: u64, interval: u64, last: u64) -> RecurringScenarioSelection {
    RecurringScenarioSelection::Pulse(Selection {
        declaration,
        scope: PulseScope::Country("GER".into()),
        schedule: Schedule::Repeat {
            first: GameHour(first),
            interval_hours: interval,
            last: GameHour(last),
        },
    })
}
fn event(call_index: usize, at: u64) -> RecurringScenarioSelection {
    RecurringScenarioSelection::Event {
        at: GameHour(at),
        request: ExplicitEventOccurrence {
            call_index,
            scope: EventScope::Country("GER".into()),
            scheduled_at: GameHour(at),
            caller_reached: Truth::True,
            draws: None,
            option: None,
        },
        progress: FocusProgress::default(),
    }
}
fn calendar() -> Option<CivilCalendar> {
    Some(CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap())
}
#[test]
fn lazy_series_and_single_events_share_caller_ordinal_ties() {
    let (w, p, c) = fixture();
    let mut r = RecurringScenarioRunner::new(
        w,
        &p,
        &c,
        vec![event(0, 24), pulse(0, 0, 24, 48), pulse(1, 24, 24, 48)],
        calendar(),
    )
    .unwrap();
    assert_eq!(r.total_occurrences(), 6);
    assert_eq!(r.completed_occurrences(), 0);
    let a = r.advance_budgeted(2).unwrap();
    assert!(!a.complete);
    assert!(
        matches!(&a.receipts[0],RecurringScenarioReceipt::Pulse{selection:1,receipt} if receipt.occurrence.due==GameHour(0))
    );
    assert!(
        matches!(&a.receipts[1],RecurringScenarioReceipt::Event{selection:0,receipt} if receipt.due==GameHour(24))
    );
    let b = r.advance_budgeted(2).unwrap();
    assert!(!b.complete);
    assert!(
        matches!(&b.receipts[0],RecurringScenarioReceipt::Pulse{selection:1,receipt} if receipt.occurrence.due==GameHour(24))
    );
    assert!(
        matches!(&b.receipts[1],RecurringScenarioReceipt::Pulse{selection:2,receipt} if receipt.occurrence.due==GameHour(24))
    );
    let d = r.advance_budgeted(10).unwrap();
    assert!(d.complete);
    assert_eq!(d.receipts.len(), 2);
    assert!(
        matches!(&d.receipts[0],RecurringScenarioReceipt::Pulse{selection:1,receipt} if receipt.occurrence.due==GameHour(48))
    );
    assert!(
        matches!(&d.receipts[1],RecurringScenarioReceipt::Pulse{selection:2,receipt} if receipt.occurrence.due==GameHour(48))
    );
    assert_eq!(r.world().countries["GER"].variables["x"], 23.);
    assert_eq!(r.completed_occurrences(), 6);
    assert_eq!(r.now(), GameHour(48));
    assert!(r.world().countries["GER"].triggers.observed_date.is_none());
    assert!(r.advance_budgeted(1).unwrap().receipts.is_empty());
}
#[test]
fn failed_event_and_failed_pulse_never_replay_committed_occurrences() {
    let (w, p, c) = fixture();
    let mut r = RecurringScenarioRunner::new(
        w,
        &p,
        &c,
        vec![pulse(0, 0, 24, 48), event(1, 24)],
        calendar(),
    )
    .unwrap();
    assert!(
        matches!(r.advance_budgeted(8),Err(RecurringScenarioRunError::Halted{failure,receipts}) if failure.selection==1&&failure.at==GameHour(24)&&receipts.len()==2&&matches!(failure.issue,ScenarioIssue::Event(_)))
    );
    assert_eq!(r.world().countries["GER"].variables["x"], 2.);
    assert!(!r.world().global_flags.contains_key("broken"));
    assert_eq!(r.completed_occurrences(), 2);
    assert!(
        matches!(r.advance_budgeted(2),Err(RecurringScenarioRunError::Halted{receipts,..}) if receipts.is_empty())
    );
    let (w, p, c) = fixture();
    let mut r = RecurringScenarioRunner::new(
        w,
        &p,
        &c,
        vec![pulse(0, 0, 24, 48), pulse(2, 24, 1, 24)],
        calendar(),
    )
    .unwrap();
    assert!(
        matches!(r.advance_budgeted(8),Err(RecurringScenarioRunError::Halted{failure,receipts}) if failure.selection==1&&receipts.len()==2&&matches!(failure.issue,ScenarioIssue::Pulse(_)))
    );
    assert_eq!(r.world().countries["GER"].variables["x"], 2.);
    assert!(!r.world().global_flags.contains_key("broken"));
}
#[test]
fn recurrence_count_and_event_preflight_are_checked() {
    let (w, p, c) = fixture();
    assert!(matches!(
        RecurringScenarioRunner::new(w, &p, &c, vec![pulse(0, 0, 1, u64::MAX)], None),
        Err(RecurringScenarioBuildError::TooManyOccurrences)
    ));
    let (w, p, c) = fixture();
    assert!(matches!(
        RecurringScenarioRunner::new(w, &p, &c, vec![pulse(0, 0, 0, 1)], None),
        Err(RecurringScenarioBuildError::Pulse { selection: 0, .. })
    ));
    let (w, p, c) = fixture();
    let mut e = event(0, 24);
    if let RecurringScenarioSelection::Event { request, .. } = &mut e {
        request.scheduled_at = GameHour(23);
    }
    assert!(matches!(
        RecurringScenarioRunner::new(w, &p, &c, vec![e], None),
        Err(RecurringScenarioBuildError::WrongDue { selection: 0, .. })
    ));
    let (w, p, c) = fixture();
    let mut e = event(0, 24);
    if let RecurringScenarioSelection::Event { request, .. } = &mut e {
        request.caller_reached = Truth::Unknown;
    }
    assert!(matches!(
        RecurringScenarioRunner::new(w, &p, &c, vec![e], None),
        Err(RecurringScenarioBuildError::Event {
            selection: 0,
            issue: Issue::CallerNotVerified(Truth::Unknown)
        })
    ));
    let (w, p, c) = fixture();
    let mut r = RecurringScenarioRunner::new(w, &p, &c, vec![], None).unwrap();
    assert!(matches!(
        r.advance_budgeted(0),
        Err(RecurringScenarioRunError::ZeroBudget)
    ));
    assert!(r.advance_budgeted(1).unwrap().complete);
}

#[test]
fn large_bounded_recurrence_keeps_one_pending_series_and_prepared_cache() {
    use hoi4_data_engine::scripted_effects::{ExpansionLimits, ScriptedEffectCatalog};
    use std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
    };
    let (w, _, c) = fixture();
    let mut p = PulseCatalog::default();
    p.add_text(
        "pulse.txt",
        "on_actions={on_daily_GER={effect={increment=yes}}}",
    )
    .unwrap();
    let mut e = ScriptedEffectCatalog::default();
    e.add_text(
        Path::new("common/scripted_effects/fixture.txt"),
        "increment={add_to_variable={x=1}}",
    )
    .unwrap();
    let mut r =
        RecurringScenarioRunner::new(w, &p, &c, vec![pulse(0, 0, 1, 999999)], None).unwrap();
    assert_eq!(r.total_occurrences(), 1_000_000);
    assert_eq!(r.pending_pulse_series(), 1);
    assert_eq!(r.pending_events(), 0);
    let map = BTreeMap::from([(
        "increment".into(),
        PathBuf::from("common/scripted_effects/fixture.txt"),
    )]);
    r.prepare_scripted_effects(&e, &map, ExpansionLimits::default())
        .unwrap();
    let usage = r.scripted_effect_usage().unwrap();
    assert_eq!(usage.calls, 1);
    drop(e);
    let result = r.advance_budgeted(3).unwrap();
    assert_eq!(result.receipts.len(), 3);
    assert!(!result.complete);
    assert_eq!(r.pending_pulse_series(), 1);
    assert_eq!(r.completed_occurrences(), 3);
    assert_eq!(r.world().countries["GER"].variables["x"], 3.);
    assert_eq!(r.scripted_effect_usage().unwrap(), usage);
}
#[test]
#[ignore = "requires installed original HOI4_DIR"]
fn original_ger_recurrence_and_independent_finnish_event_use_explicit_observations() {
    use hoi4_data_engine::{events::EventKind, on_actions::Period};
    use std::path::PathBuf;
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let mut p = PulseCatalog::default();
    let path = root.join("common/on_actions/00_on_actions.txt");
    p.add_text(&path, &std::fs::read_to_string(&path).unwrap())
        .unwrap();
    let found: Vec<_> = p
        .declarations()
        .iter()
        .enumerate()
        .filter(|(_, d)| {
            d.hook.period == Period::Daily
                && d.hook.tag.as_deref() == Some("GER")
                && d.effect_members.len() == 1
                && d.source.wrapper == 0
                && d.source.member == 47
                && d.verified_shape()
        })
        .collect();
    assert_eq!(found.len(), 1);
    let id = found[0].0;
    // Check the selected source shape without copying/reconstructing its body.
    let body = p.effect_entries(id, 0).unwrap();
    assert_eq!(body.len(), 1);
    assert!(
        matches!(&body[0],hoi4_data_engine::script::Entry::Assign{key,op,value:hoi4_data_engine::script::Value::Block(_)} if key=="if"&&op=="=")
    );
    let mut c = Catalog::default();
    let event_file = PathBuf::from("events/AAT_Finland.txt");
    assert!(c.add_text(
        event_file.clone(),
        FileKind::Events,
        &std::fs::read_to_string(root.join(&event_file)).unwrap()
    ));
    let caller = PathBuf::from("common/on_actions/09_aat_on_actions.txt");
    let text = std::fs::read_to_string(root.join(&caller)).unwrap();
    let call = c
        .select_on_action_call_text(
            caller,
            &text,
            &[0, 25, 2, 0, 1, 3],
            EventKind::Country,
            "AAT_finland_national_defense.01",
        )
        .unwrap();
    c.finish();
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("GER".into());
    f.triggers.country.surrender_progress = Some(0.31);
    f.triggers
        .country
        .flags
        .insert("achievement_steiner_reached_surrender".into(), false);
    f.triggers
        .country
        .flags
        .insert("FIN_aware_about_weapon_caches_flag".into(), false);
    f.variables
        .insert("FIN_state_with_weapon_caches".into(), 7.);
    let mut w = RuntimeWorld::default();
    w.countries.insert("GER".into(), f);
    // Independent caller-confirmed Finnish event; no assertion that GER
    // achievement pulse causes the event or these times are actual gameplay.
    let event = RecurringScenarioSelection::Event {
        at: GameHour(24),
        request: ExplicitEventOccurrence {
            call_index: call,
            scope: EventScope::Country("GER".into()),
            scheduled_at: GameHour(23),
            caller_reached: Truth::True,
            draws: None,
            option: Some(0),
        },
        progress: FocusProgress::default(),
    };
    let epoch =
        Some(CivilCalendar::new(DateLabel::new(1941, 6, 22), LeapPolicy::Gregorian).unwrap());
    let mut r =
        RecurringScenarioRunner::new(w, &p, &c, vec![event, pulse(id, 0, 24, 48)], epoch).unwrap();
    let mut outcomes = Vec::new();
    for _ in 0..4 {
        let mut b = r.advance_budgeted(1).unwrap();
        assert_eq!(b.receipts.len(), 1);
        match b.receipts.pop().unwrap() {
            RecurringScenarioReceipt::Pulse { selection, receipt } => {
                outcomes.push((selection, receipt.occurrence.due, receipt.applied))
            }
            RecurringScenarioReceipt::Event { selection, receipt } => {
                outcomes.push((selection, receipt.due, receipt.applied))
            }
            RecurringScenarioReceipt::RootBoundLiteral { .. }
            | RecurringScenarioReceipt::ExplicitHook { .. } => {
                panic!("unexpected root-bound row")
            }
        }
    }
    assert_eq!(
        outcomes,
        vec![
            (1, GameHour(0), 0),
            (0, GameHour(24), 2),
            (1, GameHour(24), 1),
            (1, GameHour(48), 0)
        ]
    );
    let f = &r.world().countries["GER"];
    assert!(f.triggers.country.flags["achievement_steiner_reached_surrender"]);
    assert!(f.triggers.country.flags["FIN_aware_about_weapon_caches_flag"]);
    assert!(!f.variables.contains_key("FIN_state_with_weapon_caches"));
    assert!(f.triggers.observed_date.is_none());
    assert_eq!(r.completed_occurrences(), 4);
    assert_eq!(r.pending_pulse_series(), 0);
    assert_eq!(r.pending_events(), 0);
}
