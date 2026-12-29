use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts, execute, execute_with_global_flags},
    event_runtime::{EventRuntime, EventScope, Issue, Phase, Step},
    events::{Catalog, FileKind},
    focus_rules::FocusProgress,
    on_actions::{PulseCatalog, PulseRunError, PulseRunner, PulseScope, Schedule, Selection},
    registry::parse_registry,
    runtime::{RuntimeAction, RuntimeWorld},
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    script::{Entry, Value, parse},
    timeline::Timeline,
    triggers::{Scope, Truth},
};

fn world() -> RuntimeWorld {
    let mut w = RuntimeWorld::default();
    for tag in ["GER", "FRA"] {
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        f.triggers.country.tag = Some(tag.into());
        w.countries.insert(tag.into(), f);
    }
    let mut state = RuntimeFacts::default();
    state.triggers.scope = Scope::State;
    state.triggers.state.id = Some(7);
    w.states.insert(7, state);
    w
}

fn check(w: &RuntimeWorld, name: &str) -> Truth {
    w.eval_state(7, &parse(&format!("has_global_flag={name}")).unwrap())
}

#[test]
fn literal_writers_are_shared_and_seen_by_nested_guards_but_readonly_apis_reject() {
    let mut w = world();
    let effects=parse("set_global_flag=shared if={limit={has_global_flag=shared} set_country_flag=seen clr_global_flag=shared if={limit={NOT={has_global_flag=shared}} set_country_flag=cleared}}").unwrap();
    let mut standalone = w.countries["GER"].clone();
    assert_eq!(
        execute(&effects, &mut standalone).halt.unwrap().reason,
        HaltReason::UnsupportedEffect
    );
    assert_eq!(
        execute_with_global_flags(&effects, &mut standalone, &w.global_flags)
            .halt
            .unwrap()
            .reason,
        HaltReason::UnsupportedEffect
    );
    assert_eq!(check(&w, "shared"), Truth::Unknown);
    let report = w.execute_country("GER", &effects).unwrap();
    assert!(report.complete(), "{report:?}");
    assert_eq!((report.applied, report.selected_branches), (4, 2));
    assert_eq!(check(&w, "shared"), Truth::False);
    assert_eq!(
        w.countries["GER"].triggers.country.flags.get("seen"),
        Some(&true)
    );
    assert_eq!(
        w.countries["GER"].triggers.country.flags.get("cleared"),
        Some(&true)
    );
    assert!(
        w.execute_state(
            7,
            &parse("clr_global_flag=never_seen set_global_flag=shared").unwrap()
        )
        .unwrap()
        .complete()
    );
    assert_eq!(check(&w, "shared"), Truth::True);
    assert_eq!(check(&w, "never_seen"), Truth::False);
    assert_eq!(
        w.eval_country("FRA", &parse("has_global_flag=shared").unwrap()),
        Truth::True
    );
    assert_eq!(
        w.countries["FRA"].evaluate(&parse("has_global_flag=shared").unwrap()),
        Truth::Unknown
    );
    for invalid in [
        "set_global_flag=ROOT.bad",
        "clr_global_flag={flag=shared}",
        "set_global_flag={flag=timer days=3}",
    ] {
        assert_eq!(
            w.execute_country("GER", &parse(invalid).unwrap())
                .unwrap()
                .halt
                .unwrap()
                .reason,
            HaltReason::InvalidShape
        );
    }
    assert_eq!(w.global_flags.len(), 2);
}

#[test]
fn atomic_batch_and_prefix_world_execution_have_distinct_commit_boundaries() {
    let mut w = world();
    w.global_flags.insert("old".into(), true);
    let set = parse("set_global_flag=shared clr_global_flag=old").unwrap();
    let next=parse("if={limit={has_global_flag=shared NOT={has_global_flag=old}} set_state_flag=seen clr_global_flag=shared}").unwrap();
    let last = parse("if={limit={NOT={has_global_flag=shared}} set_country_flag=seen}").unwrap();
    let failed = parse("set_global_flag=rolled_back unsupported_fixture=yes").unwrap();
    assert!(
        w.execute_batch(&[
            RuntimeAction::Country("GER", &set),
            RuntimeAction::State(7, &next),
            RuntimeAction::Country("FRA", &last),
            RuntimeAction::Country("FRA", &failed)
        ])
        .is_err()
    );
    assert_eq!(check(&w, "shared"), Truth::Unknown);
    assert_eq!(check(&w, "old"), Truth::True);
    assert_eq!(check(&w, "rolled_back"), Truth::Unknown);
    assert!(w.states[&7].state_flags.is_empty());
    assert!(w.countries["FRA"].triggers.country.flags.is_empty());

    let reports = w
        .execute_batch(&[
            RuntimeAction::Country("GER", &set),
            RuntimeAction::State(7, &next),
            RuntimeAction::Country("FRA", &last),
        ])
        .unwrap();
    assert_eq!(
        reports.iter().map(|r| r.applied).collect::<Vec<_>>(),
        vec![2, 2, 1]
    );
    assert_eq!(check(&w, "shared"), Truth::False);
    assert_eq!(check(&w, "old"), Truth::False);
    assert_eq!(w.states[&7].state_flags.get("seen"), Some(&true));
    assert_eq!(
        w.countries["FRA"].triggers.country.flags.get("seen"),
        Some(&true)
    );
    let prefix =
        parse("set_global_flag=prefix unsupported_fixture=yes set_global_flag=not_reached")
            .unwrap();
    let report = w.execute_country("GER", &prefix).unwrap();
    assert_eq!(report.applied, 1);
    assert_eq!(report.halt.unwrap().reason, HaltReason::UnsupportedEffect);
    assert_eq!(check(&w, "prefix"), Truth::True);
    assert_eq!(check(&w, "not_reached"), Truth::Unknown);
}

#[test]
fn timeline_commits_staged_flags_only_with_successful_actions() {
    let mut t=Timeline::from_world(world(),"1 GER set_global_flag=shared\n1 7 if={limit={has_global_flag=shared} set_state_flag=seen clr_global_flag=shared}\n2 FRA if={limit={NOT={has_global_flag=shared}} set_country_flag=seen}\n3 GER set_global_flag=rolled_back unsupported_fixture=yes").unwrap();
    assert_eq!(t.advance_to(GameHour(2)).unwrap().len(), 3);
    assert_eq!(check(t.world(), "shared"), Truth::False);
    assert_eq!(t.world().states[&7].state_flags.get("seen"), Some(&true));
    assert_eq!(
        t.world().countries["FRA"]
            .triggers
            .country
            .flags
            .get("seen"),
        Some(&true)
    );
    assert!(t.advance_to(GameHour(3)).is_err());
    assert_eq!(check(t.world(), "rolled_back"), Truth::Unknown);
    assert_eq!(check(t.world(), "shared"), Truth::False);
}

#[test]
fn pulse_multiple_blocks_share_overlay_and_failed_occurrences_discard_it() {
    let w = world();
    let mut c = PulseCatalog::default();
    c.add_text("fixture.txt","on_actions={
        on_daily_GER={effect={set_global_flag=shared} effect={if={limit={has_global_flag=shared date>1936.1.1} set_country_flag=seen}}}
        on_daily={effect={if={limit={has_global_flag=shared} clr_global_flag=shared set_state_flag=seen}}}
        on_daily_GER={effect={set_global_flag=rolled_back} effect={unsupported_fixture=yes}}
    }").unwrap();
    let g = PulseScope::Country("GER".into());
    assert!(
        c.preview_with_global_flags(0, &g, &w.countries["GER"], &w.global_flags)
            .is_err()
    );
    let select = |declaration, scope, due| Selection {
        declaration,
        scope,
        schedule: Schedule::Once(GameHour(due)),
    };
    let calendar = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap();
    let mut r = PulseRunner::new_with_calendar(
        w,
        &c,
        vec![
            select(0, g.clone(), 24),
            select(1, PulseScope::State(7), 24),
            select(2, g, 48),
        ],
        calendar,
    )
    .unwrap();
    let first = r.advance_budgeted(GameHour(24), 8).unwrap();
    assert_eq!(
        first
            .receipts
            .iter()
            .map(|receipt| receipt.applied)
            .collect::<Vec<_>>(),
        vec![2, 2]
    );
    assert_eq!(check(r.world(), "shared"), Truth::False);
    assert_eq!(
        r.world().countries["GER"]
            .triggers
            .country
            .flags
            .get("seen"),
        Some(&true)
    );
    assert_eq!(r.world().states[&7].state_flags.get("seen"), Some(&true));
    assert!(matches!(
        r.advance_budgeted(GameHour(48), 8),
        Err(PulseRunError::Halted { .. })
    ));
    assert_eq!(check(r.world(), "rolled_back"), Truth::Unknown);
    assert!(
        r.world()
            .countries
            .values()
            .chain(r.world().states.values())
            .all(|f| f.triggers.observed_date.is_none())
    );
}

#[test]
fn event_immediate_and_option_commit_global_prefix_and_never_replay_halt() {
    let mut c = Catalog::default();
    assert!(c.add_text("events/setter.txt".into(),FileKind::Events,"add_namespace=setter
        country_event={id=setter.1 is_triggered_only=yes option={country_event={id=setter.2} country_event={id=setter.3}}}
        country_event={id=setter.2 is_triggered_only=yes immediate={set_global_flag=shared}
            option={trigger={has_global_flag=shared} clr_global_flag=shared unsupported_fixture=yes set_global_flag=unreached}}
        country_event={id=setter.3 is_triggered_only=yes hidden=yes trigger={NOT={has_global_flag=shared}}
            immediate={set_global_flag=next unsupported_fixture=yes clr_global_flag=next}}
    "));
    c.finish();
    let mut r = EventRuntime::new(&c);
    let mut w = world();
    let scope = EventScope::Country("GER".into());
    let p = FocusProgress::default();
    r.enqueue_verified(GameHour(0), 0, scope.clone(), Truth::True)
        .unwrap();
    r.enqueue_verified(GameHour(0), 1, scope, Truth::True)
        .unwrap();
    assert!(matches!(
        r.run_due(GameHour(0), &mut w, &p).unwrap(),
        Some(Step::AwaitingOption { .. })
    ));
    assert_eq!(check(&w, "shared"), Truth::True);
    assert_eq!(r.check_option(0, &w), Ok(Truth::True));
    let Step::Halted {
        phase: Phase::Option(0),
        report,
        ..
    } = r.choose_option(0, &mut w).unwrap()
    else {
        panic!("option halt expected")
    };
    assert_eq!(report.applied, 1);
    assert_eq!(check(&w, "shared"), Truth::False);
    assert_eq!(check(&w, "unreached"), Truth::Unknown);
    assert!(matches!(
        r.run_due(GameHour(0), &mut w, &p),
        Err(Issue::EffectsPending)
    ));
    r.abandon_pending().unwrap();
    let Some(Step::Halted {
        phase: Phase::Immediate,
        report,
        ..
    }) = r.run_due(GameHour(0), &mut w, &p).unwrap()
    else {
        panic!("immediate halt expected")
    };
    assert_eq!(report.applied, 1);
    assert_eq!(check(&w, "next"), Truth::True);
    assert!(matches!(
        r.run_due(GameHour(0), &mut w, &p),
        Err(Issue::EffectsPending)
    ));
}

fn find<'a>(entries: &'a [Entry], wanted: &str, name: &str) -> Option<&'a Entry> {
    entries.iter().find_map(|e| match e {
        Entry::Assign {
            key,
            op,
            value: Value::Atom(atom),
        } if key == wanted && op == "=" && atom == name => Some(e),
        Entry::Assign {
            value: Value::Block(items),
            ..
        }
        | Entry::Bare(Value::Block(items)) => find(items, wanted, name),
        _ => None,
    })
}

#[test]
#[ignore = "requires original installation; set HOI4_DIR"]
fn installed_baltic_literal_set_and_clear_are_shared_observations() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let docs =
        std::fs::read_to_string(root.join("documentation/effects_documentation.md")).unwrap();
    let registry = parse_registry(&docs, "Effects");
    for name in ["set_global_flag", "clr_global_flag"] {
        assert!(registry.commands.contains_key(name));
    }
    let entries = parse(
        &std::fs::read_to_string(root.join("common/on_actions/07_nsb_on_actions.txt")).unwrap(),
    )
    .unwrap();
    let name = "BALTIC_more_than_one_territory";
    let set = find(&entries, "set_global_flag", name).unwrap();
    let clear = find(&entries, "clr_global_flag", name).unwrap();
    let mut w = world();
    assert_eq!(check(&w, name), Truth::Unknown);
    assert!(
        w.execute_country("GER", std::slice::from_ref(set))
            .unwrap()
            .complete()
    );
    assert_eq!(check(&w, name), Truth::True);
    assert!(
        w.execute_state(7, std::slice::from_ref(clear))
            .unwrap()
            .complete()
    );
    assert_eq!(check(&w, name), Truth::False);
    // Not a claim that the surrounding original hook fired.
}
