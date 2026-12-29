#![allow(unused_imports)]
#![allow(dead_code)]
use hoi4_data_engine::country;
use hoi4_data_engine::effects;
use hoi4_data_engine::event_runtime;
use hoi4_data_engine::events;
use hoi4_data_engine::facts;
use hoi4_data_engine::focus_rules;
use hoi4_data_engine::history;
use hoi4_data_engine::runtime;
use hoi4_data_engine::scheduler;
use hoi4_data_engine::script;
use hoi4_data_engine::triggers;

use event_runtime::*;
use events::{Catalog, FileKind};
use focus_rules::FocusProgress;
use history::Date;
use runtime::RuntimeWorld;
use scheduler::{GameHour, TimingError};
use std::path::Path;
use triggers::Truth;

fn catalog(text: &str) -> Catalog {
    let mut c = Catalog::default();
    assert!(c.add_text("events/fixture.txt".into(), FileKind::Events, text));
    c.finish();
    c
}

const FIXTURE: &str = r#"
add_namespace=fixture
country_event={ id=fixture.1 is_triggered_only=yes
 option={
  country_event={id=fixture.2 days=2 hours=3}
  country_event={id=fixture.2 random_hours=1}
  country_event={id=fixture.2 days=var:x}
  country_event={id=fixture.missing}
  state_event={id=fixture.2 trigger_for=GER}
  country_event={id=fixture.3}
  country_event={id=fixture.4}
  state_event={id=fixture.5 days=1 trigger_for=GER}
  state_event={id=fixture.5 trigger_for=controller}
  country_event={id=fixture.6}
  country_event={id=fixture.7}
  country_event={id=fixture.8}
 }
}
country_event={ id=fixture.2 is_triggered_only=yes trigger={tag=GER has_country_flag=eligible}
 immediate={set_country_flag=now add_to_variable={step=1}}
 option={name=selected ai_chance={factor=0} trigger={has_country_flag=now}
   set_country_flag=chosen}
 option={name=unselected set_country_flag=incorrect}
}
country_event={ id=fixture.3 is_triggered_only=yes immediate={
 set_country_flag=executed unknown_effect=yes set_country_flag=unexecuted
} option={set_country_flag=also_unexecuted}}
country_event={ id=fixture.4 is_triggered_only=yes
 option={trigger={has_country_flag=unobserved} set_country_flag=early}
 option={set_country_flag=fallback}
}
state_event={ id=fixture.5 is_triggered_only=yes trigger={is_owned_by=GER}
 immediate={set_state_flag=state_immediate}
 option={set_state_flag=state_choice}
}
country_event={ id=fixture.6 is_triggered_only=yes fire_only_once=yes
 option={set_country_flag=once}}
country_event={ id=fixture.7 is_triggered_only=yes }
country_event={ id=fixture.8 is_triggered_only=yes option={
 set_country_flag=must_not_execute
 trigger={always=no}
}}
"#;

fn world() -> RuntimeWorld {
    let mut world = RuntimeWorld::default();
    let date = Date(1936, 1, 1);
    world.insert_country(
        "GER",
        &country::read_country_snapshot("set_country_flag=eligible set_variable={step=0}", date)
            .unwrap(),
    );
    world.insert_country("FRA", &country::read_country_snapshot("", date).unwrap());
    let ast = "state={id=78 history={owner=GER}}";
    world.insert_state(&history::read_state_snapshot(ast, date).unwrap());
    world
}

fn country() -> EventScope {
    EventScope::Country("GER".into())
}
fn state() -> EventScope {
    EventScope::State {
        id: 78,
        recipient: "GER".into(),
    }
}

#[test]
fn literal_delay_then_immediate_then_explicit_choice() {
    let c = catalog(FIXTURE);
    let mut r = EventRuntime::new(&c);
    let mut w = world();
    let p = FocusProgress::default();
    let i = r
        .enqueue_verified(GameHour(100), 0, country(), Truth::True)
        .unwrap();
    assert_eq!(i.due, GameHour(151));
    assert!(r.run_due(GameHour(150), &mut w, &p).unwrap().is_none());
    assert_eq!(w.countries["GER"].variables["step"], 0.0);
    assert!(matches!(
        r.run_due(GameHour(151), &mut w, &p).unwrap(),
        Some(Step::AwaitingOption { .. })
    ));
    assert_eq!(w.countries["GER"].variables["step"], 1.0);
    assert_eq!(r.check_option(0, &w), Ok(Truth::True));
    assert!(matches!(
        r.run_due(GameHour(151), &mut w, &p),
        Err(Issue::ChoicePending)
    ));
    assert!(matches!(
        r.choose_option(0, &mut w).unwrap(),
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
            .flags
            .contains_key("incorrect")
    );
    assert!(w.countries["FRA"].triggers.country.flags.is_empty());
    assert_eq!(r.pending(), None);
}

#[test]
fn caller_scope_delay_routing_and_definition_must_be_verified() {
    let c = catalog(FIXTURE);
    let mut r = EventRuntime::new(&c);
    let now = GameHour(1);
    for (index, scope, reached, issue) in [
        (
            0,
            country(),
            Truth::Unknown,
            Issue::CallerNotVerified(Truth::Unknown),
        ),
        (
            0,
            country(),
            Truth::False,
            Issue::CallerNotVerified(Truth::False),
        ),
        (0, state(), Truth::True, Issue::ScopeMismatch),
        (
            1,
            country(),
            Truth::True,
            Issue::Timing(TimingError::RandomDrawsRequired),
        ),
        (
            2,
            country(),
            Truth::True,
            Issue::Timing(TimingError::UnresolvedDelay),
        ),
        (3, country(), Truth::True, Issue::MissingEvent),
        (4, state(), Truth::True, Issue::ScopeMismatch),
        (8, state(), Truth::True, Issue::UnverifiedRouting),
        (9, country(), Truth::True, Issue::UnverifiedDefinition),
        (11, country(), Truth::True, Issue::InvalidOption),
    ] {
        assert_eq!(r.enqueue_verified(now, index, scope, reached), Err(issue));
    }
    assert_eq!(r.next_due_at(), None);
    assert_eq!(
        r.check_trigger(
            "fixture.missing",
            &country(),
            &world(),
            &FocusProgress::default()
        ),
        Err(Issue::MissingEvent)
    );
}

#[test]
fn unresolved_runtime_gates_wait_and_effect_halt_preserves_fifo_and_suffix() {
    let c = catalog(FIXTURE);
    let mut r = EventRuntime::new(&c);
    let mut w = world();
    let p = FocusProgress::default();
    r.enqueue_verified(GameHour(0), 5, country(), Truth::True)
        .unwrap();
    r.enqueue_verified(GameHour(0), 6, country(), Truth::True)
        .unwrap();
    let Some(Step::Halted {
        invocation,
        phase: Phase::Immediate,
        report,
    }) = r.run_due(GameHour(0), &mut w, &p).unwrap()
    else {
        panic!("expected effect halt")
    };
    assert_eq!(invocation.sequence, 0);
    assert_eq!(report.applied, 1);
    assert_eq!(report.halt.unwrap().pending.len(), 2);
    assert!(matches!(
        r.run_due(GameHour(1), &mut w, &p),
        Err(Issue::EffectsPending)
    ));
    assert!(matches!(
        r.choose_option(0, &mut w),
        Err(Issue::EffectsPending)
    ));
    assert!(w.countries["GER"].triggers.country.flags["executed"]);
    assert!(
        !w.countries["GER"]
            .triggers
            .country
            .flags
            .contains_key("unexecuted")
    );
    assert!(
        !w.countries["GER"]
            .triggers
            .country
            .flags
            .contains_key("also_unexecuted")
    );
    assert_eq!(r.abandon_pending().unwrap().sequence, 0);
    let Some(Step::AwaitingOption { invocation, .. }) = r.run_due(GameHour(1), &mut w, &p).unwrap()
    else {
        panic!("expected second event")
    };
    assert_eq!(invocation.sequence, 1);
    assert_eq!(r.check_option(0, &w), Ok(Truth::Unknown));
    assert!(matches!(
        r.choose_option(0, &mut w),
        Err(Issue::OptionGate(Truth::Unknown))
    ));
    assert!(matches!(
        r.choose_option(1, &mut w).unwrap(),
        Step::Complete {
            phase: Phase::Option(1),
            ..
        }
    ));
    assert!(w.countries["GER"].triggers.country.flags["fallback"]);
    assert!(
        !w.countries["GER"]
            .triggers
            .country
            .flags
            .contains_key("early")
    );
}

#[test]
fn unknown_event_gate_never_mutates_and_can_be_retested() {
    let c = catalog(FIXTURE);
    let mut r = EventRuntime::new(&c);
    let mut w = world();
    let p = FocusProgress::default();
    w.countries
        .get_mut("GER")
        .unwrap()
        .triggers
        .country
        .flags
        .remove("eligible");
    r.enqueue_verified(GameHour(0), 0, country(), Truth::True)
        .unwrap();
    assert_eq!(
        r.check_trigger("fixture.2", &country(), &w, &p),
        Ok(Truth::Unknown)
    );
    assert!(matches!(
        r.run_due(GameHour(51), &mut w, &p).unwrap(),
        Some(Step::Blocked {
            issue: Issue::EventGate(Truth::Unknown),
            ..
        })
    ));
    assert_eq!(w.countries["GER"].variables["step"], 0.0);
    w.countries
        .get_mut("GER")
        .unwrap()
        .triggers
        .country
        .flags
        .insert("eligible".into(), false);
    assert!(matches!(
        r.run_due(GameHour(51), &mut w, &p).unwrap(),
        Some(Step::Blocked {
            issue: Issue::EventGate(Truth::False),
            ..
        })
    ));
    assert_eq!(w.countries["GER"].variables["step"], 0.0);
    w.countries
        .get_mut("GER")
        .unwrap()
        .triggers
        .country
        .flags
        .insert("eligible".into(), true);
    assert!(matches!(
        r.run_due(GameHour(51), &mut w, &p).unwrap(),
        Some(Step::AwaitingOption { .. })
    ));
    assert_eq!(w.countries["GER"].variables["step"], 1.0);
}

#[test]
fn state_scope_requires_explicit_recipient_and_only_changes_state() {
    let c = catalog(FIXTURE);
    let mut r = EventRuntime::new(&c);
    let mut w = world();
    let p = FocusProgress::default();
    assert_eq!(
        r.enqueue_verified(
            GameHour(3),
            7,
            EventScope::State {
                id: 78,
                recipient: "FRA".into()
            },
            Truth::True
        ),
        Err(Issue::UnverifiedRouting)
    );
    assert_eq!(
        r.enqueue_verified(GameHour(3), 7, state(), Truth::True)
            .unwrap()
            .due,
        GameHour(27)
    );
    assert!(matches!(
        r.run_due(GameHour(27), &mut w, &p).unwrap(),
        Some(Step::AwaitingOption { .. })
    ));
    assert!(matches!(
        r.choose_option(0, &mut w).unwrap(),
        Step::Complete { .. }
    ));
    assert!(w.states[&78].state_flags["state_immediate"]);
    assert!(w.states[&78].state_flags["state_choice"]);
    assert_eq!(w.countries["GER"].triggers.country.flags.len(), 1);
}

#[test]
#[ignore = "read-only check against an installed original event file; set HOI4_ROOT"]
fn original_denmark_literal_call_reaches_unimplemented_choice_gate() {
    let root = std::env::var("HOI4_ROOT").expect("set HOI4_ROOT");
    let path = Path::new("events/AAT_Denmark.txt");
    let src = std::fs::read_to_string(Path::new(&root).join(path)).unwrap();
    let mut cat = Catalog::default();
    assert!(cat.add_text(path.into(), FileKind::Events, &src));
    cat.finish();
    let mut r = EventRuntime::new(&cat);
    let scope = EventScope::Country("DEN".into());
    let call = cat
        .event_calls
        .iter()
        .enumerate()
        .find(|(_, c)| c.target.as_deref() == Some("denmark_political_events.2"))
        .unwrap()
        .0;
    let i = r
        .enqueue_verified(GameHour(100), call, scope, Truth::True)
        .unwrap();
    assert_eq!(i.due, GameHour(124));
    let mut w = RuntimeWorld::default();
    let original_hist =
        std::fs::read_to_string(Path::new(&root).join("history/countries/DEN - Denmark.txt"))
            .unwrap();
    w.insert_country(
        "DEN",
        &country::read_country_snapshot(&original_hist, Date(1936, 1, 1)).unwrap(),
    );
    assert!(
        r.run_due(GameHour(123), &mut w, &FocusProgress::default())
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        r.run_due(GameHour(124), &mut w, &FocusProgress::default())
            .unwrap(),
        Some(Step::AwaitingOption { .. })
    ));
    assert_eq!(r.check_option(0, &w), Ok(Truth::Unknown));
    assert!(matches!(
        r.choose_option(0, &mut w),
        Err(Issue::OptionGate(Truth::Unknown))
    ));
}

#[test]
fn option_prefix_halt_preserves_auditable_pending_and_never_replays() {
    let c = catalog(
        r#"add_namespace=opt
     country_event={id=opt.1 is_triggered_only=yes option={country_event={id=opt.2}}}
     country_event={id=opt.2 is_triggered_only=yes
      immediate={add_to_variable={step=1}}
      option={add_to_variable={step=2} unknown_effect=yes add_to_variable={step=4}}
     }"#,
    );
    let mut r = EventRuntime::new(&c);
    let mut w = world();
    r.enqueue_verified(GameHour(0), 0, country(), Truth::True)
        .unwrap();
    r.run_due(GameHour(0), &mut w, &FocusProgress::default())
        .unwrap()
        .unwrap();
    let Step::Halted {
        phase: Phase::Option(0),
        report,
        ..
    } = r.choose_option(0, &mut w).unwrap()
    else {
        panic!("expected option halt");
    };
    assert_eq!(report.applied, 1);
    let halt = r.pending_effects().unwrap();
    assert_eq!(halt.phase, Phase::Option(0));
    assert_eq!(halt.reason, effects::HaltReason::UnsupportedEffect);
    assert_eq!(halt.pending.len(), 2);
    assert_eq!(halt.path, [1]);
    assert!(matches!(
        r.choose_option(0, &mut w),
        Err(Issue::EffectsPending)
    ));
    assert_eq!(w.countries["GER"].variables["step"], 3.0);
    r.abandon_pending().unwrap();
    assert_eq!(w.countries["GER"].variables["step"], 3.0);
}

#[test]
fn duplicate_ids_and_unverified_additional_option_gates_never_dispatch() {
    let c = catalog(
        r#"add_namespace=test
     country_event={id=test.1 is_triggered_only=yes option={
      country_event={id=test.2} country_event={id=test.3}
     }}
     country_event={id=test.2 is_triggered_only=yes option={name=one}}
     country_event={id=test.2 is_triggered_only=yes option={name=two}}
     country_event={id=test.3 is_triggered_only=yes option={
      set_country_flag=unexpected allowed={always=no}
     }}
    "#,
    );
    let mut r = EventRuntime::new(&c);
    assert_eq!(r.inspect_call(0, &country()), Err(Issue::AmbiguousEvent));
    assert_eq!(
        r.check_trigger("test.2", &country(), &world(), &FocusProgress::default()),
        Err(Issue::AmbiguousEvent)
    );
    assert_eq!(
        r.enqueue_verified(GameHour(0), 1, country(), Truth::True),
        Err(Issue::InvalidOption)
    );
    assert_eq!(r.next_due_at(), None);
}

#[test]
fn immediate_only_hidden_event_completes_without_disguised_choice() {
    let c = catalog(
        r#"add_namespace=hidden_sample
     country_event={id=hidden_sample.1 is_triggered_only=yes option={
       country_event={id=hidden_sample.2}
     }}
     country_event={id=hidden_sample.2 is_triggered_only=yes hidden=yes
       immediate={set_country_flag=hidden_applied}
     }
    "#,
    );
    let mut r = EventRuntime::new(&c);
    let mut w = world();
    r.enqueue_verified(GameHour(10), 0, country(), Truth::True)
        .unwrap();
    let Some(Step::Complete {
        phase: Phase::Immediate,
        report,
        ..
    }) = r
        .run_due(GameHour(10), &mut w, &FocusProgress::default())
        .unwrap()
    else {
        panic!("expected no choice");
    };
    assert_eq!(report.applied, 1);
    assert!(w.countries["GER"].triggers.country.flags["hidden_applied"]);
}

#[test]
fn queue_checkpoint_restores_fifo_gaps_and_external_random_draws() {
    let c = catalog(FIXTURE);
    let same = catalog(FIXTURE);
    let mut r = EventRuntime::new(&c);
    let mut w = world();
    let p = FocusProgress::default();
    r.enqueue_verified(GameHour(0), 6, country(), Truth::True)
        .unwrap();
    r.run_due(GameHour(0), &mut w, &p).unwrap().unwrap();
    r.choose_option(1, &mut w).unwrap();
    r.enqueue_verified(GameHour(27), 7, state(), Truth::True)
        .unwrap();
    r.enqueue_verified(GameHour(0), 0, country(), Truth::True)
        .unwrap();
    r.enqueue_verified_with_draws(
        GameHour(51),
        1,
        country(),
        Truth::True,
        scheduler::RandomDraws::default(),
    )
    .unwrap();
    let checkpoint = r.checkpoint().unwrap();
    assert_eq!(checkpoint.next_sequence, 4);
    assert_eq!(
        checkpoint
            .events
            .iter()
            .map(|e| e.invocation.sequence)
            .collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    let mut resumed = EventRuntime::from_checkpoint(&same, &checkpoint).unwrap();
    assert_eq!(resumed.checkpoint().unwrap(), checkpoint);
    assert_eq!(
        resumed
            .enqueue_verified(GameHour(51), 6, country(), Truth::True)
            .unwrap()
            .sequence,
        4
    );
    assert!(resumed.run_due(GameHour(50), &mut w, &p).unwrap().is_none());
    for (sequence, option) in [(1, 0), (2, 0), (3, 0), (4, 1)] {
        let Some(Step::AwaitingOption { invocation, .. }) =
            resumed.run_due(GameHour(51), &mut w, &p).unwrap()
        else {
            panic!("expected queued choice")
        };
        assert_eq!(invocation.sequence, sequence);
        assert!(matches!(
            resumed.choose_option(option, &mut w).unwrap(),
            Step::Complete { .. }
        ));
    }
    assert_eq!(w.countries["GER"].variables["step"], 2.0);
    assert!(w.states[&78].state_flags["state_choice"]);
    assert_eq!(resumed.next_due_at(), None);
    let empty = resumed.checkpoint().unwrap();
    assert_eq!(empty.next_sequence, 5);
    assert!(empty.events.is_empty());
}

#[test]
fn malformed_event_queue_checkpoint_and_catalog_changes_are_rejected() {
    let c = catalog(FIXTURE);
    let mut r = EventRuntime::new(&c);
    r.enqueue_verified(GameHour(0), 7, state(), Truth::True)
        .unwrap();
    r.enqueue_verified(GameHour(0), 0, country(), Truth::True)
        .unwrap();
    let good = r.checkpoint().unwrap();
    let mut bad = good.clone();
    bad.events[0].invocation.due = GameHour(23);
    assert!(matches!(
        EventRuntime::from_checkpoint(&c, &bad),
        Err(RuntimeCheckpointError::TimingMismatch { .. })
    ));
    let mut bad = good.clone();
    bad.events[0].invocation.event_id = "fixture.2".into();
    assert!(matches!(
        EventRuntime::from_checkpoint(&c, &bad),
        Err(RuntimeCheckpointError::CatalogMismatch { .. })
    ));
    let mut bad = good.clone();
    bad.events[0].invocation.scope = EventScope::State {
        id: 78,
        recipient: "FRA".into(),
    };
    assert!(matches!(
        EventRuntime::from_checkpoint(&c, &bad),
        Err(RuntimeCheckpointError::InvalidInvocation {
            issue: Issue::UnverifiedRouting,
            ..
        })
    ));
    let mut bad = good.clone();
    bad.events[0].invocation.sequence = bad.events[1].invocation.sequence;
    assert!(matches!(
        EventRuntime::from_checkpoint(&c, &bad),
        Err(RuntimeCheckpointError::Queue(
            scheduler::CheckpointError::DuplicateSequence { .. }
        ))
    ));
    let mut bad = good.clone();
    bad.next_sequence = 0;
    assert!(matches!(
        EventRuntime::from_checkpoint(&c, &bad),
        Err(RuntimeCheckpointError::Queue(
            scheduler::CheckpointError::SequenceOutOfBounds { .. }
        ))
    ));
    let mut bad = good.clone();
    bad.events[0].invocation.call_index = usize::MAX;
    assert!(matches!(
        EventRuntime::from_checkpoint(&c, &bad),
        Err(RuntimeCheckpointError::InvalidInvocation {
            issue: Issue::MissingCall,
            ..
        })
    ));
    let altered =
        catalog(&FIXTURE.replace("set_state_flag=state_choice", "set_state_flag=changed"));
    assert!(matches!(
        EventRuntime::from_checkpoint(&altered, &good),
        Err(RuntimeCheckpointError::CatalogMismatch { .. })
    ));
    assert_eq!(r.checkpoint().unwrap(), good);
}

#[test]
fn event_queue_checkpoint_rejects_any_active_invocation() {
    let c = catalog(FIXTURE);
    let mut w = world();
    let p = FocusProgress::default();
    let mut r = EventRuntime::new(&c);
    r.enqueue_verified(GameHour(0), 0, country(), Truth::True)
        .unwrap();
    w.countries
        .get_mut("GER")
        .unwrap()
        .triggers
        .country
        .flags
        .remove("eligible");
    assert!(matches!(
        r.run_due(GameHour(51), &mut w, &p).unwrap(),
        Some(Step::Blocked { .. })
    ));
    assert!(matches!(
        r.checkpoint(),
        Err(RuntimeCheckpointError::ActiveInvocation)
    ));
    w.countries
        .get_mut("GER")
        .unwrap()
        .triggers
        .country
        .flags
        .insert("eligible".into(), true);
    assert!(matches!(
        r.run_due(GameHour(51), &mut w, &p).unwrap(),
        Some(Step::AwaitingOption { .. })
    ));
    assert!(matches!(
        r.checkpoint(),
        Err(RuntimeCheckpointError::ActiveInvocation)
    ));
    r.choose_option(0, &mut w).unwrap();
    assert!(r.checkpoint().is_ok());
    r.enqueue_verified(GameHour(0), 5, country(), Truth::True)
        .unwrap();
    assert!(matches!(
        r.run_due(GameHour(0), &mut w, &p).unwrap(),
        Some(Step::Halted { .. })
    ));
    assert!(matches!(
        r.checkpoint(),
        Err(RuntimeCheckpointError::ActiveInvocation)
    ));
    assert!(w.countries["GER"].triggers.country.flags["executed"]);
    r.abandon_pending().unwrap();
    assert!(r.checkpoint().is_ok());
}
