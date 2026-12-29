use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts, execute, execute_with_global_flags},
    on_actions::{PulseCatalog, PulseRunError, PulseRunner, PulseScope, Schedule, Selection},
    registry::parse_registry,
    runtime::{RuntimeAction, RuntimeBatchError, RuntimeWorld},
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    script::{Entry, Value, parse},
    triggers::{Scope, Truth, evaluate},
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
fn test(text: &str) -> Vec<Entry> {
    parse(text).unwrap()
}

#[test]
fn one_world_observation_is_shared_and_never_inferred_from_local_flags() {
    let mut w = world();
    w.countries
        .get_mut("GER")
        .unwrap()
        .triggers
        .country
        .flags
        .insert("shared".into(), true);
    w.states
        .get_mut(&7)
        .unwrap()
        .state_flags
        .insert("shared".into(), true);
    let p = test("has_global_flag=shared");
    assert_eq!(w.eval_country("GER", &p), Truth::Unknown);
    assert_eq!(w.eval_state(7, &p), Truth::Unknown);
    w.global_flags.insert("shared".into(), true);
    w.global_flags.insert("observed_absent".into(), false);
    w.global_flags.insert("ROOT.shared".into(), true);
    for tag in ["GER", "FRA"] {
        assert_eq!(w.eval_country(tag, &p), Truth::True);
        assert_eq!(
            w.eval_country(tag, &test("NOT={has_global_flag=observed_absent}")),
            Truth::True
        );
        assert_eq!(
            w.eval_country(tag, &test("NOT={has_global_flag=unobserved}")),
            Truth::Unknown
        );
        assert_eq!(w.countries[tag].evaluate(&p), Truth::Unknown);
        assert_eq!(evaluate(&p, &w.countries[tag].triggers), Truth::Unknown);
    }
    assert_eq!(w.eval_state(7, &p), Truth::True);
    assert_eq!(w.states[&7].evaluate(&p), Truth::Unknown);
    for invalid in [
        "has_global_flag=ROOT.shared",
        "has_global_flag>shared",
        "has_global_flag={flag=shared value>1}",
        "has_global_flag={flag=shared date>1936.1.1}",
    ] {
        assert_eq!(
            w.eval_country("GER", &test(invalid)),
            Truth::Unknown,
            "{invalid}"
        );
    }
    w.global_flags.insert("shared".into(), false);
    assert_eq!(w.eval_country("GER", &p), Truth::False);
    assert_eq!(w.eval_state(7, &p), Truth::False);
    w.global_flags.remove("shared");
    assert_eq!(w.eval_state(7, &p), Truth::Unknown);
}

#[test]
fn nested_effects_borrow_observations_and_world_batch_does_not_mutate_globals() {
    let mut w = world();
    w.global_flags.insert("shared".into(), true);
    w.global_flags.insert("off".into(), false);
    let globals = w.global_flags.clone();
    let body = test(
        "if={limit={has_global_flag=shared} if={limit={NOT={has_global_flag=off}} set_country_flag=chosen}} else={set_country_flag=wrong}",
    );
    let mut standalone = w.countries["GER"].clone();
    assert_eq!(
        execute(&body, &mut standalone).halt.unwrap().reason,
        HaltReason::UnknownCondition
    );
    assert!(execute_with_global_flags(&body, &mut standalone, &globals).complete());
    assert_eq!(standalone.triggers.country.flags.get("chosen"), Some(&true));
    assert_eq!(
        standalone.evaluate(&test("has_global_flag=shared")),
        Truth::Unknown
    );
    assert!(w.execute_country("GER", &body).unwrap().complete());
    assert_eq!(
        w.countries["GER"].triggers.country.flags.get("chosen"),
        Some(&true)
    );
    assert!(
        !w.countries["GER"]
            .triggers
            .country
            .flags
            .contains_key("wrong")
    );

    let set = test("if={limit={has_global_flag=shared} set_state_flag=would_commit}");
    let unsupported = test("set_global_flag=forbidden unsupported_fixture=yes");
    let failure = w.execute_batch(&[
        RuntimeAction::State(7, &set),
        RuntimeAction::Country("FRA", &unsupported),
    ]);
    assert!(matches!(
        failure,
        Err(RuntimeBatchError::Halted {
            action_index: 1,
            ..
        })
    ));
    assert_eq!(
        w.eval_state(7, &test("has_state_flag=would_commit")),
        Truth::Unknown
    );
    let clear = test("clr_global_flag=shared");
    assert_eq!(
        execute_with_global_flags(&clear, &mut standalone, &w.global_flags)
            .halt
            .unwrap()
            .reason,
        HaltReason::UnsupportedEffect
    );
    assert_eq!(w.global_flags, globals);
    assert_eq!(
        w.eval_country("FRA", &test("has_global_flag=forbidden")),
        Truth::Unknown
    );
}

#[test]
fn pulse_preview_and_calendar_commits_read_shared_flags_without_leaking_context() {
    let mut w = world();
    w.global_flags.insert("enabled".into(), true);
    let globals = w.global_flags.clone();
    let mut catalog = PulseCatalog::default();
    catalog.add_text("fixture.txt","on_actions={
        on_daily_GER={effect={if={limit={has_global_flag=enabled date>1936.1.1} set_country_flag=selected}}}
        on_daily={effect={if={limit={has_global_flag=enabled date>1936.1.1} set_state_flag=selected}}}
        on_daily_GER={effect={set_country_flag=would_commit set_global_flag=forbidden unsupported_fixture=yes}}
    }").unwrap();
    let direct = test("has_global_flag=enabled");
    let mut standalone = w.countries["GER"].clone();
    standalone.triggers.observed_date = Some(DateLabel::new(1936, 1, 2));
    let scope = PulseScope::Country("GER".into());
    assert!(catalog.preview(0, &scope, &standalone).is_err());
    let preview = catalog
        .preview_with_global_flags(0, &scope, &standalone, &globals)
        .unwrap();
    assert_eq!(preview.applied, 1);
    assert_eq!(preview.projected.evaluate(&direct), Truth::Unknown);
    assert!(!standalone.triggers.country.flags.contains_key("selected"));
    let sel = |declaration, scope, due| Selection {
        declaration,
        scope,
        schedule: Schedule::Once(GameHour(due)),
    };
    let calendar = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap();
    let mut runner = PulseRunner::new_with_calendar(
        w,
        &catalog,
        vec![
            sel(0, scope.clone(), 24),
            sel(1, PulseScope::State(7), 24),
            sel(2, scope, 48),
        ],
        calendar,
    )
    .unwrap();
    let first = runner.advance_budgeted(GameHour(24), 8).unwrap();
    assert_eq!(first.receipts.len(), 2);
    let w = runner.world();
    assert_eq!(
        w.eval_country("GER", &test("has_country_flag=selected")),
        Truth::True
    );
    assert_eq!(
        w.eval_state(7, &test("has_state_flag=selected")),
        Truth::True
    );
    assert_eq!(w.eval_state(7, &direct), Truth::True);
    assert_eq!(w.states[&7].evaluate(&direct), Truth::Unknown);
    assert_eq!(w.countries["GER"].evaluate(&direct), Truth::Unknown);
    assert!(
        w.countries
            .values()
            .chain(w.states.values())
            .all(|f| f.triggers.observed_date.is_none())
    );
    assert!(matches!(
        runner.advance_budgeted(GameHour(48), 8),
        Err(PulseRunError::Halted { .. })
    ));
    let w = runner.world();
    assert_eq!(
        w.eval_country("GER", &test("has_country_flag=would_commit")),
        Truth::Unknown
    );
    assert_eq!(w.global_flags, globals);
    assert!(
        w.countries
            .values()
            .chain(w.states.values())
            .all(|f| f.triggers.observed_date.is_none())
    );
}

fn find_flag<'a>(entries: &'a [Entry], name: &str) -> Option<&'a Entry> {
    entries.iter().find_map(|e| match e {
        Entry::Assign {
            key,
            op,
            value: Value::Atom(atom),
        } if key == "has_global_flag" && op == "=" && atom == name => Some(e),
        Entry::Assign {
            value: Value::Block(items),
            ..
        }
        | Entry::Bare(Value::Block(items)) => find_flag(items, name),
        _ => None,
    })
}
#[test]
#[ignore = "requires original installation; set HOI4_DIR"]
fn original_english_monthly_pulse_flag_atoms_use_shared_explicit_observations() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let docs =
        std::fs::read_to_string(root.join("documentation/triggers_documentation.md")).unwrap();
    assert!(
        parse_registry(&docs, "Triggers")
            .commands
            .contains_key("has_global_flag")
    );
    let text =
        std::fs::read_to_string(root.join("common/on_actions/12_wuw_on_actions.txt")).unwrap();
    let mut catalog = PulseCatalog::default();
    catalog.add_text("12_wuw_on_actions.txt", &text).unwrap();
    let decl = catalog
        .declarations()
        .iter()
        .enumerate()
        .find(|(i, d)| {
            d.hook.tag.as_deref() == Some("ENG")
                && d.effect_members.iter().enumerate().any(|(effect, _)| {
                    catalog.effect_entries(*i, effect).is_some_and(|items| {
                        find_flag(items, "jan_zumbach_fled_to_britain").is_some()
                    })
                })
        })
        .unwrap();
    let p = decl
        .1
        .effect_members
        .iter()
        .enumerate()
        .find_map(|(effect, _)| {
            find_flag(
                catalog.effect_entries(decl.0, effect)?,
                "jan_zumbach_fled_to_britain",
            )
        })
        .unwrap();
    let mut w = world();
    let pred = std::slice::from_ref(p);
    assert_eq!(w.eval_country("GER", pred), Truth::Unknown);
    w.global_flags
        .insert("jan_zumbach_fled_to_britain".into(), true);
    assert_eq!(w.eval_country("GER", pred), Truth::True);
    assert_eq!(w.eval_state(7, pred), Truth::True);
    w.global_flags
        .insert("jan_zumbach_fled_to_britain".into(), false);
    assert_eq!(w.eval_country("FRA", pred), Truth::False);
    // No claim that the original event fired or its unsupported sibling guard
    // and surrounding set_global_flag side effect have been executed.
}
