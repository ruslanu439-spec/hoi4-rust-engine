use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts},
    on_actions::{
        Period, PulseCatalog, PulseRunError, PulseRunIssue, PulseRunner, PulseScope, Schedule,
        ScriptedPulsePrepareError, Selection,
    },
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    script::parse,
    scripted_effects::{ExpansionError, ExpansionLimits, OriginTree, ScriptedEffectCatalog},
    triggers::{Scope, Truth},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const A: &str = "common/scripted_effects/a.txt";
const B: &str = "common/scripted_effects/b.txt";
fn bindings(items: &[(&str, &str)]) -> BTreeMap<String, PathBuf> {
    items
        .iter()
        .map(|(k, v)| ((*k).into(), PathBuf::from(v)))
        .collect()
}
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
fn selection(id: usize, when: Schedule) -> Selection {
    Selection {
        declaration: id,
        scope: PulseScope::Country("GER".into()),
        schedule: when,
    }
}
fn cal() -> CivilCalendar {
    CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap()
}
fn once(hour: u64) -> Schedule {
    Schedule::Once(GameHour(hour))
}
fn flags(w: &RuntimeWorld, tag: &str, name: &str) -> Truth {
    w.eval_country(tag, &parse(&format!("has_country_flag={name}")).unwrap())
}
fn global(w: &RuntimeWorld, name: &str) -> Truth {
    w.eval_state(7, &parse(&format!("has_global_flag={name}")).unwrap())
}

#[test]
fn preparation_is_selection_only_and_cached_across_explicit_repeats() {
    let mut pulse = PulseCatalog::default();
    pulse
        .add_text(
            "pulse.txt",
            "on_actions={
        on_daily_GER={effect={outer=yes if={limit={has_global_flag=ready} set_country_flag=seen}}}
        on_daily_GER={effect={unselected=yes}}
    }",
        )
        .unwrap();
    let mut scripted = ScriptedEffectCatalog::default();
    scripted
        .add_text(
            Path::new(A),
            "outer={ inner=yes } unselected={set_country_flag=bad}",
        )
        .unwrap();
    scripted
        .add_text(
            Path::new(B),
            "inner={if={limit={date>1936.1.1} add_to_variable={x=1} set_global_flag=ready}}",
        )
        .unwrap();
    let map = bindings(&[("outer", A), ("inner", B)]);
    let mut r = PulseRunner::new_with_calendar(
        world(),
        &pulse,
        vec![selection(
            0,
            Schedule::Repeat {
                first: GameHour(24),
                interval_hours: 24,
                last: GameHour(48),
            },
        )],
        cal(),
    )
    .unwrap();
    r.prepare_scripted_effects(&scripted, &map, ExpansionLimits::default())
        .unwrap();
    let usage = r.scripted_effect_usage().unwrap();
    assert_eq!(usage.calls, 2);
    assert!(r.prepared_scripted_effect(0, 0).is_some());
    assert!(r.prepared_scripted_effect(1, 0).is_none());
    drop(scripted); // prepared AST is owned, not a reference into macro sources
    let first = r.advance_budgeted(GameHour(48), 1).unwrap();
    assert_eq!(first.receipts[0].applied, 3);
    assert!(!first.reached_end);
    let last = r.advance_budgeted(GameHour(48), 1).unwrap();
    assert_eq!(last.receipts[0].applied, 3);
    assert!(last.reached_end);
    assert_eq!(r.world().countries["GER"].variables["x"], 2.0);
    assert_eq!(global(r.world(), "ready"), Truth::True);
    assert_eq!(flags(r.world(), "GER", "seen"), Truth::True);
    assert_eq!(flags(r.world(), "GER", "bad"), Truth::Unknown);
    assert_eq!(r.scripted_effect_usage().unwrap(), usage);
    assert!(r.world().countries["GER"].triggers.observed_date.is_none());
}

#[test]
fn failed_preparation_is_atomic_and_limits_aggregate_unique_blocks() {
    let mut pulse = PulseCatalog::default();
    pulse
        .add_text(
            "pulse.txt",
            "on_actions={on_daily_GER={effect={outer=yes} effect={outer=yes}}}",
        )
        .unwrap();
    let mut scripted = ScriptedEffectCatalog::default();
    scripted
        .add_text(Path::new(A), "outer={inner=yes}")
        .unwrap();
    scripted
        .add_text(Path::new(B), "inner={set_country_flag=seen}")
        .unwrap();
    let mut r = PulseRunner::new(world(), &pulse, vec![selection(0, once(0))]).unwrap();
    let incomplete = bindings(&[("outer", A)]);
    let err = r
        .prepare_scripted_effects(&scripted, &incomplete, ExpansionLimits::default())
        .unwrap_err();
    let ScriptedPulsePrepareError::Expansion {
        declaration: 0,
        effect: 0,
        member: 0,
        failure,
        ..
    } = err
    else {
        panic!("wrong preparation failure {err:?}")
    };
    assert!(matches!(
        failure.error,
        ExpansionError::UnselectedCall { .. }
    ));
    assert_eq!(failure.invocations.len(), 1);
    assert_eq!(failure.invocations[0].definition.name, "outer");
    assert_eq!(r.pending_series(), 1);
    assert!(r.scripted_effect_usage().is_none());
    assert!(r.world().global_flags.is_empty());
    let map = bindings(&[("outer", A), ("inner", B)]);
    assert!(
        r.prepare_scripted_effects(
            &scripted,
            &map,
            ExpansionLimits {
                max_calls: 3,
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(r.scripted_effect_usage().is_none());
    assert!(r.prepared_scripted_effect(0, 0).is_none());
    r.prepare_scripted_effects(&scripted, &map, ExpansionLimits::default())
        .unwrap();
    assert_eq!(r.scripted_effect_usage().unwrap().calls, 4);
    assert!(
        r.prepare_scripted_effects(&scripted, &map, ExpansionLimits::default())
            .is_err()
    );
    assert_eq!(
        r.advance_budgeted(GameHour(0), 1).unwrap().receipts[0].applied,
        2
    );
    assert!(
        r.prepare_scripted_effects(&scripted, &map, ExpansionLimits::default())
            .is_err()
    );
}

#[test]
fn nested_scripted_halt_retains_exact_source_chain_and_rolls_back_all_effects() {
    let mut pulse = PulseCatalog::default();
    pulse
        .add_text(
            "pulse.txt",
            "on_actions={on_daily_GER={effect={set_country_flag=prefix} effect={outer=yes}}}",
        )
        .unwrap();
    let mut scripted = ScriptedEffectCatalog::default();
    scripted
        .add_text(
            Path::new(A),
            "outer={set_global_flag=rolled_back inner=yes}",
        )
        .unwrap();
    scripted
        .add_text(
            Path::new(B),
            "inner={set_country_flag=rolled_back unsupported_fixture=yes}",
        )
        .unwrap();
    let mut r = PulseRunner::new(world(), &pulse, vec![selection(0, once(0))]).unwrap();
    r.prepare_scripted_effects(
        &scripted,
        &bindings(&[("outer", A), ("inner", B)]),
        ExpansionLimits::default(),
    )
    .unwrap();
    let Err(PulseRunError::Halted { failure, receipts }) = r.advance_budgeted(GameHour(0), 1)
    else {
        panic!("expected halt")
    };
    assert!(receipts.is_empty());
    let PulseRunIssue::ScriptedHalt {
        effect,
        member,
        expanded_path,
        reason,
        origin,
        invocation_chain,
    } = failure.issue
    else {
        panic!("missing scripted source")
    };
    assert_eq!((effect, member), (1, 1));
    assert_eq!(expanded_path, vec![2]);
    assert_eq!(reason, HaltReason::UnsupportedEffect);
    let origin = origin.unwrap();
    assert_eq!(origin.tree, OriginTree::Invocation(1));
    assert_eq!(origin.path, vec![1]);
    assert_eq!(
        invocation_chain
            .iter()
            .map(|i| i.definition.name.as_str())
            .collect::<Vec<_>>(),
        vec!["outer", "inner"]
    );
    assert_eq!(invocation_chain[0].site.tree, OriginTree::Input);
    assert_eq!(invocation_chain[0].site.path, vec![0]);
    assert_eq!(invocation_chain[1].site.tree, OriginTree::Invocation(0));
    assert_eq!(invocation_chain[1].site.path, vec![1]);
    assert_eq!(flags(r.world(), "GER", "prefix"), Truth::Unknown);
    assert_eq!(flags(r.world(), "GER", "rolled_back"), Truth::Unknown);
    assert_eq!(global(r.world(), "rolled_back"), Truth::Unknown);
    assert!(matches!(
        r.advance_budgeted(GameHour(0), 1),
        Err(PulseRunError::Halted { .. })
    ));
}

#[test]
fn selected_expansion_cooperates_with_opted_in_literal_scope_and_preserves_opaque_calls() {
    let mut pulse = PulseCatalog::default();
    pulse
        .add_text(
            "pulse.txt",
            "on_actions={
        on_daily_GER={effect={set_global_flag=enabled routed=yes}}
        on_daily_GER={effect={clr_global_flag=enabled} effect={FRA={inner=yes}}}
    }",
        )
        .unwrap();
    let mut scripted = ScriptedEffectCatalog::default();
    scripted.add_text(Path::new(A),"routed={FRA={if={limit={date>1936.1.1 has_global_flag=enabled} set_country_flag=seen}}} inner={set_country_flag=unexpected}").unwrap();
    let map = bindings(&[("routed", A), ("inner", A)]);
    let mut r = PulseRunner::new_with_calendar(
        world(),
        &pulse,
        vec![selection(0, once(24)), selection(1, once(48))],
        cal(),
    )
    .unwrap()
    .with_literal_scope_blocks();
    r.prepare_scripted_effects(&scripted, &map, ExpansionLimits::default())
        .unwrap();
    assert_eq!(
        r.advance_budgeted(GameHour(24), 1).unwrap().receipts[0].applied,
        2
    );
    assert_eq!(flags(r.world(), "FRA", "seen"), Truth::True);
    let Err(PulseRunError::Halted { failure, .. }) = r.advance_budgeted(GameHour(48), 1) else {
        panic!("opaque call should halt")
    };
    let PulseRunIssue::ScriptedHalt {
        effect,
        expanded_path,
        origin,
        invocation_chain,
        ..
    } = failure.issue
    else {
        panic!("expected scripted provenance")
    };
    assert_eq!(effect, 1);
    assert_eq!(expanded_path, vec![0, 0]);
    let origin = origin.unwrap();
    assert_eq!((origin.tree, origin.path), (OriginTree::Input, vec![0, 0]));
    assert!(invocation_chain.is_empty());
    assert_eq!(global(r.world(), "enabled"), Truth::True);
    assert_eq!(flags(r.world(), "FRA", "unexpected"), Truth::Unknown);
    assert!(
        r.world()
            .countries
            .values()
            .chain(r.world().states.values())
            .all(|f| f.triggers.observed_date.is_none())
    );
}

#[test]
#[ignore = "requires original installation via HOI4_DIR"]
fn original_syr_selected_scripted_effect_halts_with_real_source_provenance() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let mut pulse = PulseCatalog::default();
    pulse
        .add_text(
            "13_goe_on_actions.txt",
            &std::fs::read_to_string(root.join("common/on_actions/13_goe_on_actions.txt")).unwrap(),
        )
        .unwrap();
    let (id, _) = pulse
        .declarations()
        .iter()
        .enumerate()
        .find(|(_, d)| d.hook.period == Period::Monthly && d.hook.tag.as_deref() == Some("SYR"))
        .unwrap();
    let script = ScriptedEffectCatalog::load_original(&root).unwrap();
    let source = "common/scripted_effects/FRA_scripted_effects.txt";
    let source_name = "FRA_sync_levant_cosmetic_tag_effect";
    let w = RuntimeWorld::load(&root, hoi4_data_engine::history::Date(1936, 1, 1)).unwrap();
    let before = w.countries["SYR"].triggers.country.flags.clone();
    let mut r = PulseRunner::new(
        w,
        &pulse,
        vec![Selection {
            declaration: id,
            scope: PulseScope::Country("SYR".into()),
            schedule: once(0),
        }],
    )
    .unwrap();
    r.prepare_scripted_effects(
        &script,
        &bindings(&[(source_name, source)]),
        ExpansionLimits::default(),
    )
    .unwrap();
    let Err(PulseRunError::Halted { failure, .. }) = r.advance_budgeted(GameHour(0), 1) else {
        panic!("unsupported original guard must halt")
    };
    let PulseRunIssue::ScriptedHalt {
        reason,
        origin,
        invocation_chain,
        ..
    } = failure.issue
    else {
        panic!("missing provenance")
    };
    assert_eq!(reason, HaltReason::UnknownCondition);
    assert!(matches!(origin.unwrap().tree, OriginTree::Invocation(0)));
    assert_eq!(invocation_chain[0].definition.path, PathBuf::from(source));
    assert_eq!(invocation_chain[0].definition.name, source_name);
    assert_eq!(r.world().countries["SYR"].triggers.country.flags, before);
}

fn find_literal_call<'a>(
    entries: &'a [hoi4_data_engine::script::Entry],
    name: &str,
) -> Option<&'a hoi4_data_engine::script::Entry> {
    use hoi4_data_engine::script::{Entry, Value};
    entries.iter().find_map(|entry| match entry {
        Entry::Assign {
            key,
            op,
            value: Value::Atom(atom),
        } if key == name && op == "=" && atom == "yes" => Some(entry),
        Entry::Assign {
            value: Value::Block(items),
            ..
        }
        | Entry::Bare(Value::Block(items)) => find_literal_call(items, name),
        _ => None,
    })
}

#[test]
#[ignore = "requires original installation via HOI4_DIR"]
fn isolated_original_rom_scripted_call_projects_explicit_caller_and_literal_rom_scope() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let actual = parse(
        &std::fs::read_to_string(root.join("common/on_actions/17_ttbe_on_actions.txt")).unwrap(),
    )
    .unwrap();
    let name = "ROM_diplo_start_improving_tier";
    let actual_call = find_literal_call(&actual, name).unwrap();
    // This is an isolated, explicitly selected literal call, not the enclosing
    // stock hook or its unsupported iteration/conditions.
    let mut pulse = PulseCatalog::default();
    pulse
        .add_text(
            "isolated_rom_call.txt",
            "on_actions={on_daily_GER={effect={ROM_diplo_start_improving_tier=yes}}}",
        )
        .unwrap();
    assert_eq!(
        pulse.effect_entries(0, 0).unwrap(),
        std::slice::from_ref(actual_call)
    );
    let scripted = ScriptedEffectCatalog::load_original(&root).unwrap();
    let source = "common/scripted_effects/ROM_scripted_effects.txt";
    let mut w = world();
    let mut rom = RuntimeFacts::default();
    rom.triggers.scope = Scope::Country;
    rom.triggers.country.tag = Some("ROM".into());
    rom.variables
        .insert("ROM_one_country_relations_boosting_cost".into(), 2.5);
    rom.variables.insert(
        "ROM_international_relations_political_power_cost".into(),
        10.0,
    );
    rom.variables
        .insert("ROM_current_improving_countries".into(), 0.0);
    w.countries.insert("ROM".into(), rom);
    let mut r = PulseRunner::new(w, &pulse, vec![selection(0, once(0))])
        .unwrap()
        .with_literal_scope_blocks();
    r.prepare_scripted_effects(
        &scripted,
        &bindings(&[(name, source)]),
        ExpansionLimits::default(),
    )
    .unwrap();
    assert_eq!(
        r.advance_budgeted(GameHour(0), 1).unwrap().receipts[0].applied,
        3
    );
    assert_eq!(
        flags(r.world(), "GER", "ROM_improving_relations"),
        Truth::True
    );
    assert_eq!(
        flags(r.world(), "ROM", "ROM_improving_relations"),
        Truth::Unknown
    );
    assert_eq!(
        r.world().countries["ROM"].variables["ROM_international_relations_political_power_cost"],
        12.5
    );
    assert_eq!(
        r.world().countries["ROM"].variables["ROM_current_improving_countries"],
        1.0
    );
}
