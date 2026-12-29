use hoi4_data_engine::{
    country::read_country_snapshot,
    event_runtime::{EventRuntime, EventScope, Issue, Phase, Step},
    events::{Catalog, FileKind},
    focus_rules::FocusProgress,
    history::Date,
    runtime::RuntimeWorld,
    scheduler::{GameHour, RandomDraws, TimingError},
    triggers::Truth,
};
use std::path::Path;

fn catalog() -> Catalog {
    let mut c = Catalog::default();
    assert!(c.add_text("events/delay_fixture.txt".into(), FileKind::Events, r#"
add_namespace=delay_fixture
country_event={id=delay_fixture.1 is_triggered_only=yes option={
    country_event={id=delay_fixture.2 hours=12 days=5 months=1 random_hours=18 random_days=2}
    country_event={id=delay_fixture.2 random=6}
    country_event={id=delay_fixture.2 random={chance=50 set_country_flag=bad}}
    country_event={id=delay_fixture.2 random=3 random_hours=3}
    country_event={id=delay_fixture.2 random_days=var:x}
    country_event={id=delay_fixture.2 hours=1}
    country_event={id=delay_fixture.2 random_hours=1}
    country_event={id=delay_fixture.2 random_hours=18 random_days=2 random={chance=50 set_country_flag=bad}}
}}
country_event={id=delay_fixture.2 is_triggered_only=yes hidden=yes
    immediate={set_country_flag=arrived}
}
"#));
    c.finish();
    c
}

fn scope(tag: &str) -> EventScope {
    EventScope::Country(tag.into())
}
fn draws(h: u64, d: u64) -> RandomDraws {
    RandomDraws {
        hours_component: h,
        days_component_in_hours: d,
    }
}
fn world(tag: &str) -> RuntimeWorld {
    let mut w = RuntimeWorld::default();
    w.insert_country(tag, &read_country_snapshot("", Date(1936, 1, 1)).unwrap());
    w
}

#[test]
fn supplied_delay_components_are_added_once_and_resolved_only_when_due() {
    let c = catalog();
    let mut events = EventRuntime::new(&c);
    let mut w = world("GER");
    let progress = FocusProgress::default();
    let now = GameHour(100);
    assert_eq!(
        events.inspect_call(0, &scope("GER")),
        Err(Issue::Timing(TimingError::RandomDrawsRequired))
    );
    assert_eq!(
        events
            .inspect_call_with_draws(0, &scope("GER"), draws(17, 47))
            .unwrap()
            .delay_hours,
        916
    );
    let i = events
        .enqueue_verified_with_draws(now, 0, scope("GER"), Truth::True, draws(17, 47))
        .unwrap();
    assert_eq!(i.due, GameHour(1016));
    assert_eq!(i.sequence, 0);
    assert!(
        events
            .run_due(GameHour(1015), &mut w, &progress)
            .unwrap()
            .is_none()
    );
    assert!(
        !w.countries["GER"]
            .triggers
            .country
            .flags
            .contains_key("arrived")
    );
    assert!(matches!(
        events.run_due(GameHour(1016), &mut w, &progress).unwrap(),
        Some(Step::Complete {
            phase: Phase::Immediate,
            ..
        })
    ));
    assert!(w.countries["GER"].triggers.country.flags["arrived"]);
    assert!(
        events
            .run_due(GameHour(1017), &mut w, &progress)
            .unwrap()
            .is_none()
    );
}

#[test]
fn invalid_or_unknown_draws_never_consume_order_or_enqueue() {
    let c = catalog();
    let mut events = EventRuntime::new(&c);
    let now = GameHour(0);
    let s = scope("GER");
    for (index, value, error) in [
        (
            0,
            draws(18, 0),
            Issue::Timing(TimingError::RandomDrawOutOfBounds),
        ),
        (
            0,
            draws(0, 48),
            Issue::Timing(TimingError::RandomDrawOutOfBounds),
        ),
        (
            1,
            draws(6, 0),
            Issue::Timing(TimingError::RandomDrawOutOfBounds),
        ),
        (2, draws(0, 0), Issue::UnverifiedCall),
        (3, draws(0, 0), Issue::Timing(TimingError::UnresolvedDelay)),
        (4, draws(0, 0), Issue::Timing(TimingError::UnresolvedDelay)),
        (
            5,
            draws(1, 0),
            Issue::Timing(TimingError::RandomDrawOutOfBounds),
        ),
        (7, draws(1, 1), Issue::UnverifiedCall),
    ] {
        assert_eq!(
            events.enqueue_verified_with_draws(now, index, s.clone(), Truth::True, value),
            Err(error)
        );
        assert_eq!(events.next_due_at(), None);
    }
    assert_eq!(
        events.enqueue_verified_with_draws(now, 0, s.clone(), Truth::Unknown, draws(0, 0)),
        Err(Issue::CallerNotVerified(Truth::Unknown))
    );
    assert_eq!(
        events.enqueue_verified_with_draws(
            GameHour(u64::MAX),
            5,
            s.clone(),
            Truth::True,
            draws(0, 0)
        ),
        Err(Issue::Timing(TimingError::HourOverflow))
    );
    assert!(matches!(
        events.enqueue_verified(now, 6, s.clone(), Truth::True),
        Err(Issue::Timing(TimingError::RandomDrawsRequired))
    ));
    let i = events
        .enqueue_verified_with_draws(now, 1, s.clone(), Truth::True, draws(5, 0))
        .unwrap();
    assert_eq!(i.sequence, 0);
    assert_eq!(i.due, GameHour(5));
    let i = events
        .enqueue_verified_with_draws(now, 6, s, Truth::True, draws(0, 0))
        .unwrap();
    assert_eq!(i.sequence, 1);
    assert_eq!(i.due, GameHour(0));
}

#[test]
#[ignore = "read-only original AAT Sweden event catalog; set HOI4_DIR"]
fn original_swedish_call_accepts_documented_random_days_bounds() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let path = Path::new("events/AAT_Sweden.txt");
    let src = std::fs::read_to_string(root.join(path)).unwrap();
    let mut c = Catalog::default();
    assert!(c.add_text(path.into(), FileKind::Events, &src));
    c.finish();
    let call = c
        .event_calls
        .iter()
        .position(|c| c.target.as_deref() == Some("AAT_Sweden.19"))
        .unwrap();
    let mut events = EventRuntime::new(&c);
    let s = scope("NOR");
    let i = events
        .enqueue_verified_with_draws(GameHour(10), call, s.clone(), Truth::True, draws(0, 119))
        .unwrap();
    assert_eq!(i.due, GameHour(273));
    assert_eq!(
        events.inspect_call_with_draws(call, &s, draws(0, 120)),
        Err(Issue::Timing(TimingError::RandomDrawOutOfBounds))
    );
    let mut w = world("NOR");
    let progress = FocusProgress::default();
    assert!(
        events
            .run_due(GameHour(272), &mut w, &progress)
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        events.run_due(GameHour(273), &mut w, &progress).unwrap(),
        Some(Step::AwaitingOption {
            option_count: 1,
            ..
        })
    ));
}

fn focus_catalog() -> Catalog {
    let mut c = Catalog::default();
    assert!(c.add_text("events/focus_fixture.txt".into(),FileKind::Events,r#"
add_namespace=focus_fixture
country_event={id=focus_fixture.1 is_triggered_only=yes option={country_event={id=focus_fixture.2}}}
country_event={id=focus_fixture.2 is_triggered_only=yes
 trigger={has_completed_focus=gate}
 immediate={set_country_flag=ready}
 option={trigger={AND={has_country_flag=ready OR={has_completed_focus=choice NOT={has_completed_focus=rival}}}} set_country_flag=chosen}
 option={trigger={NOR={has_completed_focus=choice}} set_country_flag=wrong_scope}
}
"#));
    c.finish();
    c
}

#[test]
fn event_and_option_focus_observations_are_consistent_and_read_only() {
    let c = focus_catalog();
    let mut r = EventRuntime::new(&c);
    let mut w = world("GER");
    let mut progress = FocusProgress::default();
    let s = scope("GER");
    w.countries
        .get_mut("GER")
        .unwrap()
        .triggers
        .country
        .completed_focuses
        .insert("gate".into(), true);
    assert_eq!(
        r.check_trigger("focus_fixture.2", &s, &w, &progress),
        Ok(Truth::True)
    );
    progress.record("gate", false);
    assert_eq!(
        r.check_trigger("focus_fixture.2", &s, &w, &progress),
        Ok(Truth::Unknown)
    );
    r.enqueue_verified(GameHour(0), 0, s, Truth::True).unwrap();
    assert!(matches!(
        r.run_due(GameHour(0), &mut w, &progress).unwrap(),
        Some(Step::Blocked {
            issue: Issue::EventGate(Truth::Unknown),
            ..
        })
    ));
    progress.record("gate", true);
    assert!(matches!(
        r.run_due(GameHour(0), &mut w, &progress).unwrap(),
        Some(Step::AwaitingOption {
            option_count: 2,
            ..
        })
    ));
    assert_eq!(
        r.check_option_with_progress(0, &w, &progress),
        Ok(Truth::Unknown)
    );
    progress.record("choice", false);
    progress.record("rival", true);
    assert_eq!(
        r.check_option_with_progress(0, &w, &progress),
        Ok(Truth::False)
    );
    assert!(matches!(
        r.choose_option_with_progress(0, &mut w, &progress),
        Err(Issue::OptionGate(Truth::False))
    ));
    w.countries
        .get_mut("GER")
        .unwrap()
        .triggers
        .country
        .completed_focuses
        .insert("choice".into(), true);
    assert_eq!(
        r.check_option_with_progress(0, &w, &progress),
        Ok(Truth::Unknown)
    );
    assert!(matches!(
        r.choose_option_with_progress(0, &mut w, &progress),
        Err(Issue::OptionGate(Truth::Unknown))
    ));
    progress.record("choice", true);
    assert_eq!(
        r.check_option_with_progress(1, &w, &progress),
        Ok(Truth::Unknown)
    );
    assert_eq!(
        r.check_option_with_progress(0, &w, &progress),
        Ok(Truth::True)
    );
    assert!(matches!(
        r.choose_option_with_progress(0, &mut w, &progress).unwrap(),
        Step::Complete {
            phase: Phase::Option(0),
            ..
        }
    ));
    assert!(w.countries["GER"].triggers.country.flags["chosen"]);
    assert!(
        !w.countries["GER"]
            .triggers
            .country
            .completed_focuses
            .contains_key("rival")
    );
    assert!(
        !w.countries["GER"]
            .triggers
            .country
            .flags
            .contains_key("wrong_scope")
    );
}

#[test]
#[ignore = "read-only original Germany event catalog; set HOI4_DIR"]
fn original_germany_event_alternative_checks_explicit_british_focus() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let path = Path::new("events/Germany.txt");
    let src = std::fs::read_to_string(root.join(path)).unwrap();
    let mut c = Catalog::default();
    assert!(c.add_text(path.into(), FileKind::Events, &src));
    c.finish();
    let call = c
        .event_calls
        .iter()
        .position(|c| c.target.as_deref() == Some("germany.62"))
        .unwrap();
    let mut r = EventRuntime::new(&c);
    let mut w = world("ENG");
    let mut p = FocusProgress::default();
    r.enqueue_verified(GameHour(0), call, scope("ENG"), Truth::True)
        .unwrap();
    assert!(matches!(
        r.run_due(GameHour(2), &mut w, &p).unwrap(),
        Some(Step::AwaitingOption {
            option_count: 2,
            ..
        })
    ));
    assert_eq!(r.check_option_with_progress(0, &w, &p), Ok(Truth::Unknown));
    assert_eq!(r.check_option_with_progress(1, &w, &p), Ok(Truth::Unknown));
    p.record("ENG_a_change_in_course", false);
    assert_eq!(r.check_option_with_progress(0, &w, &p), Ok(Truth::True));
    assert_eq!(r.check_option_with_progress(1, &w, &p), Ok(Truth::False));
    p.record("ENG_a_change_in_course", true);
    assert_eq!(r.check_option_with_progress(0, &w, &p), Ok(Truth::False));
    assert_eq!(r.check_option_with_progress(1, &w, &p), Ok(Truth::True));
    assert!(
        w.countries["ENG"]
            .triggers
            .country
            .completed_focuses
            .is_empty()
    );
}
