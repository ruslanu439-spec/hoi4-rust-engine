use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts},
    history::Date,
    on_actions::{
        PreviewError, PulseCatalog, PulseRunError, PulseRunIssue, PulseRunner, PulseScope,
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
        f.variables.insert("x".into(), 0.0);
        w.countries.insert(tag.into(), f);
    }
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::State;
    f.triggers.state.id = Some(7);
    w.states.insert(7, f);
    w
}
fn p(s: &str) -> Vec<Entry> {
    parse(s).unwrap()
}
fn global(w: &RuntimeWorld, flag: &str) -> Truth {
    w.eval_state(7, &p(&format!("has_global_flag={flag}")))
}

#[test]
fn selected_branch_routes_literal_targets_and_observes_current_draft() {
    let mut w = world();
    let body = p("set_global_flag=enabled
        IF={limit={has_global_flag=enabled}
            FRA={set_variable={x=1} set_global_flag=phase
                if={limit={check_variable={x=1} has_global_flag=phase}
                    7={set_state_flag=seen set_global_flag=state_seen}}}
            if={limit={has_global_flag=state_seen check_variable={x=0}}
                set_country_flag=root_returned}
        } ELSE={set_country_flag=wrong}");
    let receipts = w
        .execute_literal_scoped_batch(&[RuntimeAction::Country("GER", &body)])
        .unwrap();
    assert_eq!((receipts[0].applied, receipts[0].selected_branches), (6, 3));
    assert_eq!(w.countries["FRA"].variables["x"], 1.0);
    assert_eq!(w.countries["GER"].variables["x"], 0.0);
    assert_eq!(
        w.eval_country("GER", &p("has_country_flag=root_returned")),
        Truth::True
    );
    assert_eq!(
        w.eval_country("FRA", &p("has_country_flag=root_returned")),
        Truth::Unknown
    );
    assert_eq!(w.eval_state(7, &p("has_state_flag=seen")), Truth::True);
    assert_eq!(global(&w, "state_seen"), Truth::True);
    assert!(
        !w.countries["GER"]
            .triggers
            .country
            .flags
            .contains_key("wrong")
    );
}

#[test]
fn false_branches_skip_unreached_targets_but_unknown_or_selected_failures_roll_back() {
    let mut w = world();
    let ok = p("if={limit={always=no} ZZZ={unsupported_effect=yes}}
              else_if={limit={always=yes} FRA={set_country_flag=selected}}
              else={ROOT={unsupported_effect=yes}}");
    assert_eq!(
        w.execute_literal_scoped_batch(&[RuntimeAction::Country("GER", &ok)])
            .unwrap()[0]
            .selected_branches,
        1
    );
    assert_eq!(
        w.eval_country("FRA", &p("has_country_flag=selected")),
        Truth::True
    );
    for (text, path, reason) in [
        (
            "set_global_flag=rolled_back FRA={set_country_flag=rolled_back} if={limit={has_global_flag=missing} 7={set_state_flag=wrong}} else={7={set_state_flag=wrong}}",
            vec![2],
            HaltReason::UnknownCondition,
        ),
        (
            "set_global_flag=rolled_back if={limit={always=yes} FRA={set_country_flag=rolled_back} ZZZ={set_country_flag=wrong}}",
            vec![1, 2],
            HaltReason::WrongOrUnknownScope,
        ),
        (
            "set_global_flag=rolled_back if={limit={always=yes} FRA={set_country_flag=rolled_back} ROOT={set_country_flag=wrong}}",
            vec![1, 2],
            HaltReason::UnsupportedEffect,
        ),
        (
            "set_global_flag=rolled_back if={limit={always=yes} FRA={set_country_flag=rolled_back every_core_state={set_state_flag=wrong}}}",
            vec![1, 1, 1],
            HaltReason::UnsupportedEffect,
        ),
        (
            "set_global_flag=rolled_back if={limit={always=no} ELSE={set_country_flag=wrong}}",
            vec![1],
            HaltReason::InvalidShape,
        ),
        (
            "set_global_flag=rolled_back if={FRA={set_country_flag=rolled_back} limit={always=yes} 7={unsupported_effect=yes}}",
            vec![1, 2, 0],
            HaltReason::UnsupportedEffect,
        ),
    ] {
        let body = p(text);
        let err = w
            .execute_literal_scoped_batch(&[RuntimeAction::Country("GER", &body)])
            .unwrap_err();
        assert_eq!(
            (err.block, err.path, err.reason),
            (0, path, reason),
            "{text}"
        );
        assert_eq!(global(&w, "rolled_back"), Truth::Unknown);
        assert_eq!(
            w.eval_country("FRA", &p("has_country_flag=rolled_back")),
            Truth::Unknown
        );
        assert_eq!(w.eval_state(7, &p("has_state_flag=wrong")), Truth::Unknown);
        assert_eq!(
            w.eval_country("FRA", &p("has_country_flag=selected")),
            Truth::True
        );
    }
}

#[test]
fn explicit_routing_and_branch_depth_is_bounded_and_default_executor_unchanged() {
    let mut w = world();
    let mut source = "set_country_flag=deep".to_owned();
    for _ in 0..65 {
        source = format!("if={{limit={{always=yes}} {source}}}");
    }
    let body = p(&source);
    let err = w
        .execute_literal_scoped_batch(&[RuntimeAction::Country("GER", &body)])
        .unwrap_err();
    assert_eq!(err.reason, HaltReason::NestingLimit);
    assert_eq!(err.path.len(), 65);
    assert!(w.countries["GER"].triggers.country.flags.is_empty());
    let nested = p("if={limit={always=yes} FRA={set_country_flag=selected}}");
    assert_eq!(
        w.execute_country("GER", &nested)
            .unwrap()
            .halt
            .unwrap()
            .reason,
        HaltReason::UnsupportedEffect
    );
    assert!(
        w.execute_literal_scoped_batch(&[RuntimeAction::Country("GER", &nested)])
            .is_ok()
    );
    assert_eq!(
        w.eval_country("FRA", &p("has_country_flag=selected")),
        Truth::True
    );
}

#[test]
fn opted_in_pulse_nested_scope_dates_and_stage_paths_are_atomic() {
    let mut c = PulseCatalog::default();
    c.add_text("fixture.txt","on_actions={
      on_daily_GER={effect={if={limit={date>1936.1.1} FRA={set_global_flag=shared if={limit={date>1936.1.1} 7={set_state_flag=seen}}}}}}
      on_daily_GER={effect={if={limit={has_global_flag=shared} FRA={set_global_flag=rolled_back}}} effect={if={limit={always=yes} 7={unsupported_effect=yes}}}}
    }").unwrap();
    let selection = |id, due| Selection {
        declaration: id,
        scope: PulseScope::Country("GER".into()),
        schedule: Schedule::Once(GameHour(due)),
    };
    let cal = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap();
    let mut r =
        PulseRunner::new_with_calendar(world(), &c, vec![selection(0, 24), selection(1, 48)], cal)
            .unwrap()
            .with_literal_scope_blocks();
    let first = r.advance_budgeted(GameHour(24), 8).unwrap();
    assert_eq!(
        (
            first.receipts[0].applied,
            first.receipts[0].selected_branches
        ),
        (2, 2)
    );
    assert_eq!(global(r.world(), "shared"), Truth::True);
    assert_eq!(
        r.world().eval_state(7, &p("has_state_flag=seen")),
        Truth::True
    );
    let Err(PulseRunError::Halted { failure, .. }) = r.advance_budgeted(GameHour(48), 8) else {
        panic!("unsupported nested target should halt")
    };
    assert!(
        matches!(failure.issue,PulseRunIssue::Preview(PreviewError::Halt{effect:1,path,reason:HaltReason::UnsupportedEffect,..}) if path==vec![0,1,0])
    );
    assert_eq!(global(r.world(), "rolled_back"), Truth::Unknown);
    assert_eq!(global(r.world(), "shared"), Truth::True);
    assert!(
        r.world()
            .countries
            .values()
            .chain(r.world().states.values())
            .all(|f| f.triggers.observed_date.is_none())
    );
}

fn find_if_with_direct_scope<'a>(
    entries: &'a [Entry],
    scope_id: &str,
    flag: &str,
) -> Option<&'a Entry> {
    entries.iter().find_map(|e|match e{
        Entry::Assign{key,op,value:Value::Block(body)} if (key=="if"||key=="IF")&&op=="="&&body.iter().any(|e|matches!(e,Entry::Assign{key,value:Value::Block(items),..} if key==scope_id&&items.iter().any(|e|matches!(e,Entry::Assign{key,value:Value::Atom(value),..} if (key=="set_state_flag"||key=="set_country_flag")&&value==flag))))=>Some(e),
        Entry::Assign{value:Value::Block(items),..}|Entry::Bare(Value::Block(items))=>find_if_with_direct_scope(items,scope_id,flag),
        _=>None,
    })
}
#[test]
#[ignore = "requires original installation via HOI4_DIR"]
fn isolated_original_state_and_country_branch_effects_use_explicit_observations() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let war =
        parse(&std::fs::read_to_string(root.join("events/BBA_ItaloEthiopianWar.txt")).unwrap())
            .unwrap();
    let on_actions = parse(
        &std::fs::read_to_string(root.join("common/on_actions/07_nsb_on_actions.txt")).unwrap(),
    )
    .unwrap();
    let state_flag = "ITA_forced_peace_states_flag";
    let country_flag = "SOV_great_patriotic_war_flag";
    let state_branch = find_if_with_direct_scope(&war, "550", state_flag).unwrap();
    let country_branch = find_if_with_direct_scope(&on_actions, "SOV", country_flag).unwrap();
    let mut w = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    w.global_flags
        .insert("second_italo_ethiopian_war_flag".into(), true);
    w.countries
        .get_mut("GER")
        .unwrap()
        .triggers
        .country
        .flags
        .insert(country_flag.into(), false);
    let receipts = w
        .execute_literal_scoped_batch(&[
            RuntimeAction::Country("ITA", std::slice::from_ref(state_branch)),
            RuntimeAction::Country("GER", std::slice::from_ref(country_branch)),
        ])
        .unwrap();
    assert_eq!(
        receipts.iter().map(|r| r.applied).collect::<Vec<_>>(),
        vec![5, 1]
    );
    for id in [550, 908, 559, 844] {
        assert_eq!(w.states[&id].state_flags.get(state_flag), Some(&true));
    }
    assert_eq!(
        w.global_flags.get("end_of_second_italo_ethiopian_war_flag"),
        Some(&true)
    );
    assert_eq!(
        w.countries["SOV"].triggers.country.flags.get(country_flag),
        Some(&true)
    );
    assert_eq!(
        w.countries["GER"].triggers.country.flags.get(country_flag),
        Some(&false)
    );
    // Only the two explicitly supplied branch fragments are executed. Their
    // enclosing stock event/hook and dynamic trigger routing are not simulated.
}
