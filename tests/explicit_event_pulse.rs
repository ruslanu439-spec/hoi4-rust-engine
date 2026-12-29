use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts},
    event_runtime::{EventProjectionError, EventScope, ExplicitEventOccurrence, Issue, Phase},
    events::{Catalog, FileKind},
    focus_rules::FocusProgress,
    on_actions::{PulseCatalog, PulseRunner, PulseScope, Schedule, Selection},
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    triggers::Scope,
};
fn event_catalog() -> Catalog {
    let mut c = Catalog::default();
    assert!(c.add_text("events/explicit.txt".into(),FileKind::Events,r#"
      add_namespace=explicit
      country_event={id=explicit.1 is_triggered_only=yes option={
        country_event={id=explicit.2 hours=24}
        country_event={id=explicit.3}
        state_event={id=explicit.4 trigger_for=GER}
      }}
      country_event={id=explicit.2 is_triggered_only=yes
         trigger={has_global_flag=first date>1936.1.1}
         immediate={set_global_flag=intermediate set_country_flag=seen add_to_variable={x=1}}
         option={trigger={has_global_flag=intermediate has_country_flag=seen check_variable={x=1} has_completed_focus=choice}
             set_global_flag=finished add_to_variable={x=2}}
         option={trigger={has_global_flag=intermediate} set_country_flag=forbidden clr_global_flag=first unknown_effect=yes}
      }
      country_event={id=explicit.3 is_triggered_only=yes hidden=yes
         immediate={set_country_flag=start clr_global_flag=first unsupported=yes}}
      state_event={id=explicit.4 is_triggered_only=yes hidden=yes immediate={set_state_flag=state_seen}}
    "#));
    c.finish();
    c
}
fn pulse_catalog() -> PulseCatalog {
    let mut p = PulseCatalog::default();
    p.add_text("fixture.txt","on_actions={on_daily_GER={effect={set_global_flag=first}} on_daily_GER={effect={if={limit={has_global_flag=finished check_variable={x=3}} set_country_flag=after}}}}").unwrap();
    p
}
fn runner(p: &PulseCatalog) -> PulseRunner<'_> {
    let mut w = RuntimeWorld::default();
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("GER".into());
    f.variables.insert("x".into(), 0.);
    w.countries.insert("GER".into(), f);
    let mut st = RuntimeFacts::default();
    st.triggers.scope = Scope::State;
    st.triggers.state.id = Some(7);
    w.states.insert(7, st);
    let cal = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap();
    let selections = [(0, 24), (1, 48)]
        .into_iter()
        .map(|(declaration, hour)| Selection {
            declaration,
            scope: PulseScope::Country("GER".into()),
            schedule: Schedule::Once(GameHour(hour)),
        })
        .collect();
    PulseRunner::new_with_calendar(w, p, selections, cal).unwrap()
}
fn request(index: usize, scheduled: u64, option: Option<usize>) -> ExplicitEventOccurrence {
    ExplicitEventOccurrence {
        call_index: index,
        scope: EventScope::Country("GER".into()),
        scheduled_at: GameHour(scheduled),
        caller_reached: hoi4_data_engine::triggers::Truth::True,
        draws: None,
        option,
    }
}
#[test]
fn explicit_event_between_pulses_observes_staged_state_and_calendar() {
    let p = pulse_catalog();
    let c = event_catalog();
    let mut r = runner(&p);
    r.advance_budgeted(GameHour(24), 1).unwrap();
    let mut progress = FocusProgress::default();
    progress.record("choice", true);
    let receipt = r
        .project_explicit_event(&c, request(0, 0, Some(0)), &progress)
        .unwrap();
    assert_eq!(receipt.event_id, "explicit.2");
    assert_eq!(receipt.due, GameHour(24));
    assert_eq!(receipt.applied, 5);
    assert_eq!(r.world().countries["GER"].variables["x"], 3.);
    assert_eq!(r.world().global_flags["finished"], true);
    assert!(r.world().countries["GER"].triggers.observed_date.is_none());
    assert!(
        r.world().countries["GER"]
            .triggers
            .country
            .completed_focuses
            .is_empty()
    );
    r.advance_budgeted(GameHour(48), 1).unwrap();
    assert_eq!(
        r.world().countries["GER"].triggers.country.flags["after"],
        true
    );
}
#[test]
fn unknown_gates_and_halted_prefixes_leave_no_mutation() {
    let p = pulse_catalog();
    let c = event_catalog();
    let mut r = runner(&p);
    r.advance_budgeted(GameHour(24), 1).unwrap();
    let progress = FocusProgress::default();
    let err = r
        .project_explicit_event(&c, request(0, 0, Some(0)), &progress)
        .unwrap_err();
    assert_eq!(
        err,
        EventProjectionError::Issue(Issue::OptionGate(
            hoi4_data_engine::triggers::Truth::Unknown
        ))
    );
    let err = r
        .project_explicit_event(&c, request(0, 0, Some(1)), &progress)
        .unwrap_err();
    assert!(
        matches!(err,EventProjectionError::Halt{phase:Phase::Option(1),reason:HaltReason::UnsupportedEffect,path,..} if path==vec![2])
    );
    let err = r
        .project_explicit_event(&c, request(1, 24, None), &progress)
        .unwrap_err();
    assert!(
        matches!(err,EventProjectionError::Halt{phase:Phase::Immediate,reason:HaltReason::UnsupportedEffect,path,..} if path==vec![2])
    );
    assert_eq!(r.world().countries["GER"].variables["x"], 0.);
    assert!(r.world().countries["GER"].triggers.country.flags.is_empty());
    assert_eq!(r.world().global_flags.len(), 1);
    assert!(r.world().global_flags["first"]);
    assert_eq!(r.now(), GameHour(24));
    assert_eq!(r.pending_series(), 1);
    assert!(r.world().countries["GER"].triggers.observed_date.is_none());
}
#[test]
fn caller_clock_choice_and_state_identity_are_strict() {
    let p = pulse_catalog();
    let c = event_catalog();
    let mut r = runner(&p);
    let progress = FocusProgress::default();
    assert!(matches!(
        r.project_explicit_event(&c, request(0, 0, Some(0)), &progress),
        Err(EventProjectionError::WrongDue { .. })
    ));
    r.advance_budgeted(GameHour(24), 1).unwrap();
    assert_eq!(
        r.project_explicit_event(&c, request(0, 0, None), &progress)
            .unwrap_err(),
        EventProjectionError::Issue(Issue::InvalidOption)
    );
    assert_eq!(
        r.project_explicit_event(&c, request(0, 0, Some(9)), &progress)
            .unwrap_err(),
        EventProjectionError::Issue(Issue::InvalidOption)
    );
    let mut req = request(1, 24, None);
    req.caller_reached = hoi4_data_engine::triggers::Truth::Unknown;
    assert_eq!(
        r.project_explicit_event(&c, req, &progress).unwrap_err(),
        EventProjectionError::Issue(Issue::CallerNotVerified(
            hoi4_data_engine::triggers::Truth::Unknown
        ))
    );
    let mut req = request(2, 24, None);
    req.scope = EventScope::State {
        id: 7,
        recipient: "FRA".into(),
    };
    assert!(
        r.project_explicit_event(&c, req.clone(), &progress)
            .is_err()
    );
    req.scope = EventScope::State {
        id: 7,
        recipient: "GER".into(),
    };
    let receipt = r.project_explicit_event(&c, req, &progress).unwrap();
    assert_eq!(receipt.applied, 1);
    assert_eq!(r.world().states[&7].state_flags["state_seen"], true);
    assert!(r.world().states[&7].triggers.observed_date.is_none());
}

#[test]
#[ignore = "read-only original Denmark event; set HOI4_DIR"]
fn original_denmark_explicit_event_option_gate_still_unknown_and_atomic() {
    use hoi4_data_engine::{country, history::Date, triggers::Truth};
    use std::path::{Path, PathBuf};
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").unwrap());
    let path = Path::new("events/AAT_Denmark.txt");
    let mut c = Catalog::default();
    assert!(c.add_text(
        path.into(),
        FileKind::Events,
        &std::fs::read_to_string(root.join(path)).unwrap()
    ));
    c.finish();
    let call = c
        .event_calls
        .iter()
        .position(|c| c.target.as_deref() == Some("denmark_political_events.2"))
        .unwrap();
    let mut w = RuntimeWorld::default();
    w.insert_country(
        "DEN",
        &country::read_country_snapshot(
            &std::fs::read_to_string(root.join("history/countries/DEN - Denmark.txt")).unwrap(),
            Date(1936, 1, 1),
        )
        .unwrap(),
    );
    let before = w.countries["DEN"].triggers.country.flags.clone();
    let p = PulseCatalog::default();
    let mut r = PulseRunner::new(w, &p, vec![]).unwrap();
    r.advance_budgeted(GameHour(124), 1).unwrap();
    let mut req = request(call, 100, Some(0));
    req.scope = EventScope::Country("DEN".into());
    assert_eq!(
        r.project_explicit_event(&c, req, &FocusProgress::default())
            .unwrap_err(),
        EventProjectionError::Issue(Issue::OptionGate(Truth::Unknown))
    );
    assert_eq!(r.world().countries["DEN"].triggers.country.flags, before);
    assert!(r.world().global_flags.is_empty());
    assert_eq!(r.now(), GameHour(124));
}

#[test]
fn caller_observed_noncalendar_date_is_preserved_and_replay_is_explicit_only() {
    use hoi4_data_engine::triggers::Truth;
    let c = event_catalog();
    let mut w = RuntimeWorld::default();
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("GER".into());
    f.variables.insert("x".into(), 0.);
    f.triggers.observed_date = Some(DateLabel::new(1936, 1, 2));
    w.countries.insert("GER".into(), f);
    let mut st = RuntimeFacts::default();
    st.triggers.scope = Scope::State;
    st.triggers.state.id = Some(7);
    st.triggers.observed_date = Some(DateLabel::new(1936, 1, 2));
    w.states.insert(7, st);
    let mut p = PulseCatalog::default();
    p.add_text(
        "pulse.txt",
        "on_actions={on_daily_GER={effect={unsupported=yes}}}",
    )
    .unwrap();
    let mut r = PulseRunner::new(
        w,
        &p,
        vec![Selection {
            declaration: 0,
            scope: PulseScope::Country("GER".into()),
            schedule: Schedule::Once(GameHour(1)),
        }],
    )
    .unwrap();
    let mut req = request(2, 0, None);
    req.scope = EventScope::State {
        id: 7,
        recipient: "GER".into(),
    };
    assert_eq!(
        r.project_explicit_event(&c, req.clone(), &FocusProgress::default())
            .unwrap()
            .applied,
        1
    );
    assert_eq!(
        r.project_explicit_event(&c, req.clone(), &FocusProgress::default())
            .unwrap()
            .applied,
        1
    );
    assert_eq!(
        r.world().states[&7].triggers.observed_date,
        Some(DateLabel::new(1936, 1, 2))
    );
    assert_eq!(
        r.world().countries["GER"].triggers.observed_date,
        Some(DateLabel::new(1936, 1, 2))
    );
    assert_eq!(r.pending_series(), 1);
    assert_eq!(r.now(), GameHour(0));
    assert!(r.advance_budgeted(GameHour(1), 1).is_err());
    req.scheduled_at = GameHour(1);
    req.caller_reached = Truth::True;
    assert_eq!(
        r.project_explicit_event(&c, req, &FocusProgress::default())
            .unwrap_err(),
        EventProjectionError::PulseHalted
    );
}
