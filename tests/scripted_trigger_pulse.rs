use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts},
    on_actions::{
        PulseCatalog, PulseRunError, PulseRunIssue, PulseRunner, PulseScope, Schedule,
        ScriptedPulsePrepareError, Selection,
    },
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, GameHour, LeapPolicy},
    script::parse,
    scripted_effects::{ExpansionLimits, ScriptedEffectCatalog},
    scripted_triggers::ScriptedTriggerCatalog,
    triggers::{Scope, Truth},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const E: &str = "common/scripted_effects/e.txt";
const T: &str = "common/scripted_triggers/t.txt";
fn map(name: &str, source: &str) -> BTreeMap<String, PathBuf> {
    [(name.into(), PathBuf::from(source))].into()
}
fn catalogs() -> (PulseCatalog, ScriptedEffectCatalog, ScriptedTriggerCatalog) {
    let mut p = PulseCatalog::default();
    p.add_text("pulse.txt","on_actions={on_daily_GER={effect={outer=yes}} on_daily_GER={effect={if={limit={unselected=yes} bad=yes}}}}").unwrap();
    let mut e = ScriptedEffectCatalog::default();
    e.add_text(Path::new(E),"outer={set_global_flag=began if={limit={ready=yes date>1936.1.1} add_to_variable={x=1} FRA={set_country_flag=ran}} else={set_country_flag=skipped}}").unwrap();
    let mut t = ScriptedTriggerCatalog::default();
    t.add_text(
        Path::new(T),
        "ready={has_global_flag=began has_country_flag=go} unselected={has_country_flag=never}",
    )
    .unwrap();
    (p, e, t)
}
fn runner<'a>(p: &'a PulseCatalog, go: Option<bool>, repeat: bool) -> PulseRunner<'a> {
    let mut w = RuntimeWorld::default();
    for tag in ["GER", "FRA"] {
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        f.triggers.country.tag = Some(tag.into());
        f.variables.insert("x".into(), 0.);
        w.countries.insert(tag.into(), f);
    }
    if let Some(go) = go {
        w.countries
            .get_mut("GER")
            .unwrap()
            .triggers
            .country
            .flags
            .insert("go".into(), go);
    }
    let selection = Selection {
        declaration: 0,
        scope: PulseScope::Country("GER".into()),
        schedule: if repeat {
            Schedule::Repeat {
                first: GameHour(24),
                interval_hours: 24,
                last: GameHour(48),
            }
        } else {
            Schedule::Once(GameHour(24))
        },
    };
    let calendar = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap();
    PulseRunner::new_with_calendar(w, p, vec![selection], calendar)
        .unwrap()
        .with_literal_scope_blocks()
}
fn flag(r: &PulseRunner<'_>, tag: &str, k: &str) -> Truth {
    r.world()
        .eval_country(tag, &parse(&format!("has_country_flag={k}")).unwrap())
}
#[test]
fn prepared_combined_plan_repeats_and_staged_global_is_visible() {
    let (p, e, t) = catalogs();
    let mut r = runner(&p, Some(true), true);
    r.prepare_scripted_effects_and_triggers(
        &e,
        &map("outer", E),
        &t,
        &map("ready", T),
        ExpansionLimits::default(),
    )
    .unwrap();
    let usage = r.scripted_effect_usage().unwrap();
    assert_eq!(usage.calls, 2);
    assert_eq!(r.prepared_scripted_limits(0, 0).unwrap().len(), 1);
    assert!(r.prepared_scripted_limits(1, 0).is_none());
    drop((e, t));
    assert_eq!(
        r.advance_budgeted(GameHour(48), 1).unwrap().receipts[0].applied,
        3
    );
    assert_eq!(
        r.advance_budgeted(GameHour(48), 1).unwrap().receipts[0].applied,
        3
    );
    assert_eq!(r.world().countries["GER"].variables["x"], 2.);
    assert_eq!(flag(&r, "FRA", "ran"), Truth::True);
    assert_eq!(flag(&r, "GER", "skipped"), Truth::Unknown);
    assert_eq!(r.scripted_effect_usage().unwrap(), usage);
    assert!(
        r.world()
            .countries
            .values()
            .all(|f| f.triggers.observed_date.is_none())
    );
}
#[test]
fn known_false_skips_and_unknown_rolls_back_with_limit_provenance() {
    let (p, e, t) = catalogs();
    let prepare = |r: &mut PulseRunner<'_>| {
        r.prepare_scripted_effects_and_triggers(
            &e,
            &map("outer", E),
            &t,
            &map("ready", T),
            ExpansionLimits::default(),
        )
    };
    let mut r = runner(&p, Some(false), false);
    prepare(&mut r).unwrap();
    assert_eq!(
        r.advance_budgeted(GameHour(24), 1).unwrap().receipts[0].applied,
        2
    );
    assert_eq!(flag(&r, "GER", "skipped"), Truth::True);
    assert_eq!(flag(&r, "FRA", "ran"), Truth::Unknown);
    let mut r = runner(&p, None, false);
    prepare(&mut r).unwrap();
    let PulseRunError::Halted { failure, receipts } =
        r.advance_budgeted(GameHour(24), 1).unwrap_err()
    else {
        panic!("not halted")
    };
    assert!(receipts.is_empty());
    let PulseRunIssue::ScriptedTriggerHalt {
        expanded_path,
        reason,
        invocation_chain,
        limit,
        ..
    } = failure.issue
    else {
        panic!("missing trigger provenance")
    };
    assert_eq!(reason, HaltReason::UnknownCondition);
    assert_eq!(expanded_path, vec![1]);
    assert_eq!(invocation_chain[0].definition.name, "outer");
    assert_eq!(limit.limit_path, vec![1, 0]);
    assert_eq!(limit.invocations[0].definition.name, "ready");
    assert!(r.world().global_flags.is_empty());
    assert_eq!(r.world().countries["GER"].variables["x"], 0.);
    assert_eq!(flag(&r, "FRA", "ran"), Truth::Unknown);
    assert!(
        r.world()
            .countries
            .values()
            .all(|f| f.triggers.observed_date.is_none())
    );
}
#[test]
fn invalid_or_unselected_bindings_and_combined_budget_leave_no_cache() {
    let (p, e, t) = catalogs();
    let mut r = runner(&p, Some(true), false);
    let err = r
        .prepare_scripted_effects_and_triggers(
            &e,
            &map("outer", E),
            &t,
            &BTreeMap::new(),
            ExpansionLimits::default(),
        )
        .unwrap_err();
    assert!(matches!(
        err,
        ScriptedPulsePrepareError::PredicateExpansion { .. }
    ));
    assert!(r.scripted_effect_usage().is_none());
    assert!(
        r.prepare_scripted_effects_and_triggers(
            &e,
            &map("outer", E),
            &t,
            &map("ready", T),
            ExpansionLimits {
                max_calls: 1,
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(r.scripted_effect_usage().is_none());
    assert!(r.prepared_scripted_effect(0, 0).is_none());
    assert_eq!(r.pending_series(), 1);
    r.prepare_scripted_effects_and_triggers(
        &e,
        &map("outer", E),
        &t,
        &map("ready", T),
        ExpansionLimits::default(),
    )
    .unwrap();
    assert!(matches!(
        r.prepare_scripted_effects(&e, &map("outer", E), ExpansionLimits::default()),
        Err(ScriptedPulsePrepareError::AlreadyPrepared)
    ));
}

#[test]
#[ignore = "requires original installation via HOI4_DIR"]
fn original_syr_fra_definition_does_not_expand_opaque_overlord_predicate() {
    use hoi4_data_engine::on_actions::Period;
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let mut p = PulseCatalog::default();
    p.add_text(
        "13_goe_on_actions.txt",
        &std::fs::read_to_string(root.join("common/on_actions/13_goe_on_actions.txt")).unwrap(),
    )
    .unwrap();
    let (id, _) = p
        .declarations()
        .iter()
        .enumerate()
        .find(|(_, d)| d.hook.period == Period::Monthly && d.hook.tag.as_deref() == Some("SYR"))
        .unwrap();
    let e = ScriptedEffectCatalog::load_original(&root).unwrap();
    let t = ScriptedTriggerCatalog::load_original(&root).unwrap();
    let w = RuntimeWorld::load(&root, hoi4_data_engine::history::Date(1936, 1, 1)).unwrap();
    let before = w.countries["SYR"].triggers.country.flags.clone();
    let mut r = PulseRunner::new(
        w,
        &p,
        vec![Selection {
            declaration: id,
            scope: PulseScope::Country("SYR".into()),
            schedule: Schedule::Once(GameHour(0)),
        }],
    )
    .unwrap();
    r.prepare_scripted_effects_and_triggers(
        &e,
        &map(
            "FRA_sync_levant_cosmetic_tag_effect",
            "common/scripted_effects/FRA_scripted_effects.txt",
        ),
        &t,
        &map(
            "is_vichy_france",
            "common/scripted_triggers/FRA_scripted_triggers.txt",
        ),
        ExpansionLimits::default(),
    )
    .unwrap();
    assert_eq!(r.scripted_effect_usage().unwrap().calls, 1);
    assert!(
        r.prepared_scripted_limits(id, 0)
            .unwrap()
            .iter()
            .all(|limit| limit.invocations.is_empty())
    );
    let PulseRunError::Halted { failure, receipts } =
        r.advance_budgeted(GameHour(0), 1).unwrap_err()
    else {
        panic!("missing halt")
    };
    assert!(receipts.is_empty());
    assert!(matches!(
        failure.issue,
        PulseRunIssue::ScriptedHalt {
            reason: HaltReason::UnknownCondition,
            ..
        }
    ));
    assert_eq!(r.world().countries["SYR"].triggers.country.flags, before);
}

#[test]
fn aggregate_combined_budget_and_malformed_limit_are_not_partial_preparations() {
    let mut p = PulseCatalog::default();
    p.add_text(
        "pulse.txt",
        "on_actions={on_daily_GER={effect={outer=yes} effect={outer=yes}}}",
    )
    .unwrap();
    let mut e = ScriptedEffectCatalog::default();
    e.add_text(
        Path::new(E),
        "outer={if={limit={ready=yes} set_country_flag=ran}}",
    )
    .unwrap();
    let mut t = ScriptedTriggerCatalog::default();
    t.add_text(Path::new(T), "ready={always=yes}").unwrap();
    let mut r = runner(&p, Some(true), false);
    assert!(
        r.prepare_scripted_effects_and_triggers(
            &e,
            &map("outer", E),
            &t,
            &map("ready", T),
            ExpansionLimits {
                max_calls: 3,
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(r.prepared_scripted_effect(0, 0).is_none());
    assert_eq!(r.pending_series(), 1);
    r.prepare_scripted_effects_and_triggers(
        &e,
        &map("outer", E),
        &t,
        &map("ready", T),
        ExpansionLimits::default(),
    )
    .unwrap();
    assert_eq!(r.scripted_effect_usage().unwrap().calls, 4);
    assert_eq!(
        r.advance_budgeted(GameHour(24), 1).unwrap().receipts[0].applied,
        2
    );

    let mut p = PulseCatalog::default();
    p.add_text("pulse.txt","on_actions={on_daily_GER={effect={if={limit={ready=yes} limit={always=yes} set_country_flag=bad}}}}").unwrap();
    let mut r = runner(&p, Some(true), false);
    assert!(
        r.prepare_scripted_effects_and_triggers(
            &e,
            &BTreeMap::new(),
            &t,
            &map("ready", T),
            ExpansionLimits::default()
        )
        .is_err()
    );
    assert!(r.scripted_effect_usage().is_none());
    assert_eq!(r.pending_series(), 1);
}
