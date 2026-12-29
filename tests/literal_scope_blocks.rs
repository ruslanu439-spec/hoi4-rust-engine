use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts},
    history::Date,
    on_actions::{
        Period, PreviewError, PulseCatalog, PulseRunError, PulseRunIssue, PulseRunner, PulseScope,
        Schedule, Selection,
    },
    runtime::{RuntimeAction, RuntimeWorld},
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    script::{Entry, Value, parse},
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
fn p(s: &str) -> Vec<Entry> {
    parse(s).unwrap()
}

#[test]
fn explicit_top_level_targets_and_root_spans_share_one_ordered_transaction() {
    let mut w = world();
    let first = p("set_global_flag=shared set_country_flag=root
        FRA={if={limit={has_global_flag=shared} set_country_flag=foreign set_global_flag=phase}}
        7={if={limit={has_global_flag=phase} set_state_flag=foreign_state}}
        if={limit={has_global_flag=phase} set_country_flag=root_return}
        else={set_country_flag=wrong}");
    let second = p(
        "FRA={if={limit={has_country_flag=foreign} clr_global_flag=shared}}
        if={limit={NOT={has_global_flag=shared}} set_country_flag=root_done}",
    );
    let receipts = w
        .execute_literal_scoped_batch(&[
            RuntimeAction::Country("GER", &first),
            RuntimeAction::Country("GER", &second),
        ])
        .unwrap();
    assert_eq!(
        receipts.iter().map(|r| r.applied).collect::<Vec<_>>(),
        vec![6, 2]
    );
    assert_eq!(
        receipts
            .iter()
            .map(|r| r.selected_branches)
            .collect::<Vec<_>>(),
        vec![3, 2]
    );
    assert_eq!(
        w.eval_country(
            "GER",
            &p("has_country_flag=root has_country_flag=root_return has_country_flag=root_done")
        ),
        Truth::True
    );
    assert_eq!(
        w.eval_country("FRA", &p("has_country_flag=foreign")),
        Truth::True
    );
    assert_eq!(
        w.eval_country("GER", &p("has_country_flag=foreign")),
        Truth::Unknown
    );
    assert_eq!(
        w.eval_state(7, &p("has_state_flag=foreign_state")),
        Truth::True
    );
    assert_eq!(w.eval_state(7, &p("has_global_flag=shared")), Truth::False);
    assert!(
        !w.countries["GER"]
            .triggers
            .country
            .flags
            .contains_key("wrong")
    );
}

#[test]
fn scope_shape_identity_and_nested_errors_report_source_path_and_discard_everything() {
    for (script, path, reason) in [
        (
            "set_global_flag=prefix ZZZ={set_country_flag=nope}",
            vec![1],
            HaltReason::WrongOrUnknownScope,
        ),
        (
            "set_global_flag=prefix FRA=yes",
            vec![1],
            HaltReason::InvalidShape,
        ),
        (
            "set_global_flag=prefix 0={set_state_flag=nope}",
            vec![1],
            HaltReason::InvalidShape,
        ),
        (
            "set_global_flag=prefix 4294967296={set_state_flag=nope}",
            vec![1],
            HaltReason::InvalidShape,
        ),
        (
            "set_global_flag=prefix 8={set_state_flag=nope}",
            vec![1],
            HaltReason::WrongOrUnknownScope,
        ),
        (
            "set_global_flag=prefix FRA={set_country_flag=nope 7={set_state_flag=nested}}",
            vec![1, 1],
            HaltReason::UnsupportedEffect,
        ),
        (
            "set_global_flag=prefix ROOT={set_country_flag=nope}",
            vec![1],
            HaltReason::UnsupportedEffect,
        ),
        (
            "set_global_flag=prefix if={limit={always=yes} ZZZ={set_country_flag=nested}}",
            vec![1, 1],
            HaltReason::WrongOrUnknownScope,
        ),
        (
            "FRA={set_country_flag=nope} unsupported_fixture=yes",
            vec![1],
            HaltReason::UnsupportedEffect,
        ),
    ] {
        let mut w = world();
        let body = p(script);
        let err = w
            .execute_literal_scoped_batch(&[RuntimeAction::Country("GER", &body)])
            .unwrap_err();
        assert_eq!(err.block, 0, "{script}");
        assert_eq!(err.path, path, "{script}");
        assert_eq!(err.reason, reason, "{script}");
        assert!(w.global_flags.is_empty(), "{script}");
        assert!(
            w.countries
                .values()
                .all(|f| f.triggers.country.flags.is_empty()),
            "{script}"
        );
        assert!(w.states[&7].state_flags.is_empty(), "{script}");
    }
    let mut w = world();
    w.countries.get_mut("FRA").unwrap().triggers.country.tag = Some("ITA".into());
    let body = p("FRA={set_country_flag=nope}");
    assert_eq!(
        w.execute_literal_scoped_batch(&[RuntimeAction::Country("GER", &body)])
            .unwrap_err()
            .reason,
        HaltReason::WrongOrUnknownScope
    );
    let mut w = world();
    w.states.get_mut(&7).unwrap().triggers.state.id = Some(8);
    let body = p("7={set_state_flag=nope}");
    assert_eq!(
        w.execute_literal_scoped_batch(&[RuntimeAction::Country("GER", &body)])
            .unwrap_err()
            .reason,
        HaltReason::WrongOrUnknownScope
    );
    let first = p("FRA={set_country_flag=rolled_back}");
    let second = p("7={set_state_flag=rolled_back unsupported_fixture=yes}");
    let mut w = world();
    let err = w
        .execute_literal_scoped_batch(&[
            RuntimeAction::Country("GER", &first),
            RuntimeAction::Country("GER", &second),
        ])
        .unwrap_err();
    assert_eq!((err.block, err.path), (1, vec![0, 1]));
    assert!(w.countries["FRA"].triggers.country.flags.is_empty());
    assert!(w.states[&7].state_flags.is_empty());
}

#[test]
fn opted_in_pulse_routes_whole_occurrence_and_calendar_dates_without_leak() {
    let mut c = PulseCatalog::default();
    c.add_text("fixture.txt","on_actions={
      on_daily_GER={effect={set_global_flag=shared FRA={if={limit={has_global_flag=shared date>1936.1.1} set_country_flag=foreign}}}
                    effect={7={if={limit={has_global_flag=shared date>1936.1.1} set_state_flag=seen}}}}
      on_daily_GER={effect={FRA={clr_global_flag=shared set_country_flag=rolled_back}}
                    effect={7={set_state_flag=rolled_back unsupported_fixture=yes}}}
    }").unwrap();
    let selection = |d, due| Selection {
        declaration: d,
        scope: PulseScope::Country("GER".into()),
        schedule: Schedule::Once(GameHour(due)),
    };
    let mut legacy = PulseRunner::new(world(), &c, vec![selection(0, 24)]).unwrap();
    assert!(matches!(
        legacy.advance_budgeted(GameHour(24), 8),
        Err(PulseRunError::Halted { .. })
    ));
    assert!(legacy.world().global_flags.is_empty());
    let calendar = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap();
    let mut r = PulseRunner::new_with_calendar(
        world(),
        &c,
        vec![selection(0, 24), selection(1, 48)],
        calendar,
    )
    .unwrap()
    .with_literal_scope_blocks();
    let first = r.advance_budgeted(GameHour(24), 8).unwrap();
    assert_eq!(first.receipts[0].applied, 3);
    assert_eq!(first.receipts[0].selected_branches, 2);
    assert_eq!(
        r.world()
            .eval_country("FRA", &p("has_country_flag=foreign")),
        Truth::True
    );
    assert_eq!(
        r.world().eval_state(7, &p("has_state_flag=seen")),
        Truth::True
    );
    assert!(
        r.world()
            .countries
            .values()
            .chain(r.world().states.values())
            .all(|f| f.triggers.observed_date.is_none())
    );
    let Err(PulseRunError::Halted { failure, .. }) = r.advance_budgeted(GameHour(48), 8) else {
        panic!("expected scoped halt")
    };
    assert!(
        matches!(failure.issue,PulseRunIssue::Preview(PreviewError::Halt{effect:1,path,reason:HaltReason::UnsupportedEffect,..}) if path==vec![0,1])
    );
    assert_eq!(
        r.world().eval_country("GER", &p("has_global_flag=shared")),
        Truth::True
    );
    assert_eq!(
        r.world()
            .eval_country("FRA", &p("has_country_flag=rolled_back")),
        Truth::Unknown
    );
    assert_eq!(
        r.world().eval_state(7, &p("has_state_flag=rolled_back")),
        Truth::Unknown
    );
    assert!(
        r.world()
            .countries
            .values()
            .chain(r.world().states.values())
            .all(|f| f.triggers.observed_date.is_none())
    );
}

fn block_with_direct<'a>(
    entries: &'a [Entry],
    target: &str,
    field: &str,
    atom: &str,
) -> Option<&'a Entry> {
    entries.iter().find_map(|e| match e {
        Entry::Assign {
            key,
            op,
            value: Value::Block(items),
        } if key == target
            && op == "="
            && items.iter().any(|entry| match entry {
                Entry::Assign {
                    key,
                    value: Value::Atom(value),
                    ..
                } => key == field && value == atom,
                Entry::Assign {
                    key,
                    value: Value::Block(children),
                    ..
                } => {
                    key == field
                        && children
                            .iter()
                            .any(|entry| matches!(entry,Entry::Assign{key,..} if key==atom))
                }
                _ => false,
            }) =>
        {
            Some(e)
        }
        Entry::Assign {
            value: Value::Block(items),
            ..
        }
        | Entry::Bare(Value::Block(items)) => block_with_direct(items, target, field, atom),
        _ => None,
    })
}

#[test]
#[ignore = "requires original installation; set HOI4_DIR"]
fn actual_yun_and_state_scope_atoms_route_only_the_supplied_blocks() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let startup = parse(
        &std::fs::read_to_string(root.join("common/on_actions/14_sea_on_actions.txt")).unwrap(),
    )
    .unwrap();
    let events =
        parse(&std::fs::read_to_string(root.join("events/NSB_Soviet.txt")).unwrap()).unwrap();
    let variable = "political_power_warlord_integration_cost";
    let yun = block_with_direct(&startup, "YUN", "set_variable", variable).unwrap();
    let flag = "SOV_soviet_resource_rights_iran_flag";
    let state = block_with_direct(&events, "411", "set_state_flag", flag).unwrap();
    let mut w = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    let root_before = w.countries["GER"].variables.get(variable).copied();
    let receipts = w
        .execute_literal_scoped_batch(&[
            RuntimeAction::Country("GER", std::slice::from_ref(yun)),
            RuntimeAction::Country("GER", std::slice::from_ref(state)),
        ])
        .unwrap();
    assert_eq!(
        receipts.iter().map(|r| r.applied).collect::<Vec<_>>(),
        vec![1, 1]
    );
    assert_eq!(w.countries["YUN"].variables.get(variable), Some(&100.0));
    assert_eq!(
        w.countries["GER"].variables.get(variable).copied(),
        root_before
    );
    assert_eq!(w.states[&411].state_flags.get(flag), Some(&true));
    // These are explicitly selected fragments, not simulated startup or event firing.
}

#[test]
#[ignore = "requires original installation; set HOI4_DIR"]
fn actual_weekly_ger_wrapper_still_halts_at_unsupported_nested_loop() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let mut c = PulseCatalog::default();
    c.add_text(
        "00_on_actions.txt",
        &std::fs::read_to_string(root.join("common/on_actions/00_on_actions.txt")).unwrap(),
    )
    .unwrap();
    let (id,_)=c.declarations().iter().enumerate().find(|(i,d)|d.hook.period==Period::Weekly&&d.hook.tag.as_deref()==Some("GER")&&c.effect_entries(*i,0).is_some_and(|body|matches!(body.first(),Some(Entry::Assign{key,value:Value::Block(children),..}) if key=="GER"&&matches!(children.first(),Some(Entry::Assign{key,..}) if key=="every_core_state")))).unwrap();
    let w = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    let mut r = PulseRunner::new(
        w,
        &c,
        vec![Selection {
            declaration: id,
            scope: PulseScope::Country("GER".into()),
            schedule: Schedule::Once(GameHour(0)),
        }],
    )
    .unwrap()
    .with_literal_scope_blocks();
    let Err(PulseRunError::Halted { failure, receipts }) = r.advance_budgeted(GameHour(0), 1)
    else {
        panic!("unsupported loop should halt")
    };
    assert!(receipts.is_empty());
    assert!(
        matches!(failure.issue,PulseRunIssue::Preview(PreviewError::Halt{effect:0,path,reason:HaltReason::UnsupportedEffect,..}) if path==vec![0,0])
    );
    assert!(r.world().global_flags.is_empty());
}
