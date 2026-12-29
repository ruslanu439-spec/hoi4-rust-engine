use hoi4_data_engine::{
    country::read_country_snapshot,
    effects::HaltReason,
    event_runtime::{EventRuntime, EventScope, Issue, Phase, Step},
    events::{Catalog, FileKind},
    focus_rules::FocusProgress,
    history::{Date, read_state_snapshot},
    runtime::RuntimeWorld,
    scheduler::GameHour,
    script::parse,
    triggers::Truth,
};

fn catalog() -> Catalog {
    let mut c = Catalog::default();
    assert!(c.add_text("events/global_fixture.txt".into(),FileKind::Events,r#"
        add_namespace=global_fixture
        country_event={id=global_fixture.1 is_triggered_only=yes option={
            country_event={id=global_fixture.2}
            state_event={id=global_fixture.3 trigger_for=GER}
            country_event={id=global_fixture.4}
            country_event={id=global_fixture.5}
        }}
        country_event={id=global_fixture.2 is_triggered_only=yes
            trigger={has_global_flag=open has_completed_focus=ready_focus check_variable={local=1}}
            immediate={if={limit={has_global_flag=open}
                set_country_flag=arrived add_to_variable={local=1}}}
            option={name=selected trigger={has_global_flag=choose has_completed_focus=choice_focus
                                           check_variable={local=2} has_country_flag=arrived}
                if={limit={AND={has_global_flag=open has_global_flag=choose}} set_country_flag=chosen}}
        }
        state_event={id=global_fixture.3 is_triggered_only=yes
            trigger={has_global_flag=open has_state_flag=ready check_variable={x=2}}
            immediate={if={limit={has_global_flag=open} set_state_flag=arrived add_to_variable={x=1}}}
            option={trigger={has_global_flag=choose has_state_flag=arrived check_variable={x=3}}
                if={limit={has_global_flag=choose} set_state_flag=chosen}}
        }
        country_event={id=global_fixture.4 is_triggered_only=yes hidden=yes
            immediate={if={limit={has_global_flag=open} set_country_flag=before}
                unsupported_fixture=yes set_global_flag=forbidden set_country_flag=after}}
        country_event={id=global_fixture.5 is_triggered_only=yes
            option={trigger={has_global_flag=open} set_country_flag=before_option
                unsupported_fixture=yes clr_global_flag=open set_country_flag=after_option}}
    "#));
    c.finish();
    c
}
fn world() -> RuntimeWorld {
    let mut w = RuntimeWorld::default();
    let date = Date(1936, 1, 1);
    w.insert_country(
        "GER",
        &read_country_snapshot("set_variable={local=1}", date).unwrap(),
    );
    w.insert_country("FRA", &read_country_snapshot("", date).unwrap());
    w.insert_state(&read_state_snapshot("state={id=7 history={owner=GER}}", date).unwrap());
    w.states
        .get_mut(&7)
        .unwrap()
        .variables
        .insert("x".into(), 2.0);
    w
}
fn country() -> EventScope {
    EventScope::Country("GER".into())
}
fn state() -> EventScope {
    EventScope::State {
        id: 7,
        recipient: "GER".into(),
    }
}
fn now() -> GameHour {
    GameHour(0)
}
fn event_gate(w: &RuntimeWorld, r: &EventRuntime<'_>, p: &FocusProgress) -> Truth {
    r.check_trigger("global_fixture.2", &country(), w, p)
        .unwrap()
}

#[test]
fn country_event_gates_share_globals_and_local_variables_without_persisting_focus_overlay() {
    let c = catalog();
    let mut r = EventRuntime::new(&c);
    let mut w = world();
    let mut p = FocusProgress::default();
    p.record("ready_focus", true);
    p.record("choice_focus", true);
    assert_eq!(event_gate(&w, &r, &p), Truth::Unknown);
    r.enqueue_verified(now(), 0, country(), Truth::True)
        .unwrap();
    assert!(matches!(
        r.run_due(now(), &mut w, &p).unwrap(),
        Some(Step::Blocked {
            issue: Issue::EventGate(Truth::Unknown),
            ..
        })
    ));
    w.global_flags.insert("open".into(), false);
    assert_eq!(event_gate(&w, &r, &p), Truth::False);
    assert!(matches!(
        r.run_due(now(), &mut w, &p).unwrap(),
        Some(Step::Blocked {
            issue: Issue::EventGate(Truth::False),
            ..
        })
    ));
    assert!(
        !w.countries["GER"]
            .triggers
            .country
            .flags
            .contains_key("arrived")
    );
    w.global_flags.insert("open".into(), true);
    assert_eq!(event_gate(&w, &r, &p), Truth::True);
    assert!(matches!(
        r.run_due(now(), &mut w, &p).unwrap(),
        Some(Step::AwaitingOption { .. })
    ));
    assert_eq!(w.countries["GER"].variables["local"], 2.0);
    assert_eq!(
        w.countries["GER"].triggers.country.flags.get("arrived"),
        Some(&true)
    );
    assert!(
        w.countries["GER"]
            .triggers
            .country
            .completed_focuses
            .is_empty()
    );

    assert_eq!(r.check_option_with_progress(0, &w, &p), Ok(Truth::Unknown));
    assert!(matches!(
        r.choose_option_with_progress(0, &mut w, &p),
        Err(Issue::OptionGate(Truth::Unknown))
    ));
    w.global_flags.insert("choose".into(), false);
    assert_eq!(r.check_option_with_progress(0, &w, &p), Ok(Truth::False));
    assert!(matches!(
        r.choose_option_with_progress(0, &mut w, &p),
        Err(Issue::OptionGate(Truth::False))
    ));
    w.global_flags.insert("choose".into(), true);
    w.countries
        .get_mut("GER")
        .unwrap()
        .triggers
        .country
        .completed_focuses
        .insert("choice_focus".into(), false);
    assert_eq!(r.check_option_with_progress(0, &w, &p), Ok(Truth::Unknown));
    assert_eq!(
        w.countries["GER"].triggers.country.completed_focuses["choice_focus"],
        false
    );
    w.countries
        .get_mut("GER")
        .unwrap()
        .triggers
        .country
        .completed_focuses
        .remove("choice_focus");
    assert_eq!(r.check_option_with_progress(0, &w, &p), Ok(Truth::True));
    let globals = w.global_flags.clone();
    assert!(matches!(
        r.choose_option_with_progress(0, &mut w, &p).unwrap(),
        Step::Complete {
            phase: Phase::Option(0),
            ..
        }
    ));
    assert_eq!(
        w.countries["GER"].triggers.country.flags.get("chosen"),
        Some(&true)
    );
    assert!(
        w.countries["GER"]
            .triggers
            .country
            .completed_focuses
            .is_empty()
    );
    assert_eq!(w.global_flags, globals);
    assert_eq!(
        w.countries["GER"].evaluate(&parse("has_global_flag=open").unwrap()),
        Truth::Unknown
    );
}

#[test]
fn state_event_gates_use_canonical_state_observations_and_shared_globals() {
    let c = catalog();
    let mut r = EventRuntime::new(&c);
    let mut w = world();
    let p = FocusProgress::default();
    w.global_flags.insert("open".into(), true);
    w.global_flags.insert("choose".into(), true);
    assert_eq!(
        r.check_trigger("global_fixture.3", &state(), &w, &p),
        Ok(Truth::Unknown)
    );
    assert!(
        w.execute_state(7, &parse("clr_state_flag=ready").unwrap())
            .unwrap()
            .complete()
    );
    assert_eq!(
        r.check_trigger("global_fixture.3", &state(), &w, &p),
        Ok(Truth::False)
    );
    assert!(
        w.execute_state(7, &parse("set_state_flag=ready").unwrap())
            .unwrap()
            .complete()
    );
    assert_eq!(
        r.check_trigger("global_fixture.3", &state(), &w, &p),
        Ok(Truth::True)
    );
    r.enqueue_verified(now(), 1, state(), Truth::True).unwrap();
    assert!(matches!(
        r.run_due(now(), &mut w, &p).unwrap(),
        Some(Step::AwaitingOption { .. })
    ));
    assert_eq!(w.states[&7].variables["x"], 3.0);
    assert_eq!(w.states[&7].state_flags.get("arrived"), Some(&true));
    assert_eq!(r.check_option(0, &w), Ok(Truth::True));
    let globals = w.global_flags.clone();
    assert!(matches!(
        r.choose_option(0, &mut w).unwrap(),
        Step::Complete {
            phase: Phase::Option(0),
            ..
        }
    ));
    assert_eq!(w.states[&7].state_flags.get("chosen"), Some(&true));
    assert_eq!(w.global_flags, globals);
    assert_eq!(
        w.states[&7].evaluate(&parse("has_global_flag=open").unwrap()),
        Truth::Unknown
    );
    assert!(
        !w.countries["GER"]
            .triggers
            .country
            .flags
            .contains_key("chosen")
    );
}

#[test]
fn unreached_global_writes_do_not_mutate_and_event_prefix_halt_is_sticky() {
    let c = catalog();
    let mut r = EventRuntime::new(&c);
    let mut w = world();
    let p = FocusProgress::default();
    w.global_flags.insert("open".into(), true);
    let globals = w.global_flags.clone();
    r.enqueue_verified(now(), 2, country(), Truth::True)
        .unwrap();
    r.enqueue_verified(now(), 3, country(), Truth::True)
        .unwrap();
    let Some(Step::Halted {
        phase: Phase::Immediate,
        report,
        ..
    }) = r.run_due(now(), &mut w, &p).unwrap()
    else {
        panic!("expected immediate halt")
    };
    assert_eq!(report.applied, 1);
    assert_eq!(report.halt.unwrap().reason, HaltReason::UnsupportedEffect);
    assert_eq!(
        w.countries["GER"].triggers.country.flags.get("before"),
        Some(&true)
    );
    assert!(
        !w.countries["GER"]
            .triggers
            .country
            .flags
            .contains_key("after")
    );
    assert_eq!(w.global_flags, globals);
    assert!(matches!(
        r.run_due(now(), &mut w, &p),
        Err(Issue::EffectsPending)
    ));
    r.abandon_pending().unwrap();
    assert!(matches!(
        r.run_due(now(), &mut w, &p).unwrap(),
        Some(Step::AwaitingOption { .. })
    ));
    let Step::Halted {
        phase: Phase::Option(0),
        report,
        ..
    } = r.choose_option(0, &mut w).unwrap()
    else {
        panic!("expected option halt")
    };
    assert_eq!(report.applied, 1);
    assert_eq!(report.halt.unwrap().reason, HaltReason::UnsupportedEffect);
    assert_eq!(
        w.countries["GER"]
            .triggers
            .country
            .flags
            .get("before_option"),
        Some(&true)
    );
    assert!(
        !w.countries["GER"]
            .triggers
            .country
            .flags
            .contains_key("after_option")
    );
    assert_eq!(w.global_flags, globals);
    assert!(matches!(
        r.choose_option(0, &mut w),
        Err(Issue::EffectsPending)
    ));
}
