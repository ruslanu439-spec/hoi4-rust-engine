use hoi4_data_engine::{
    effects::RuntimeFacts,
    events::Catalog,
    explicit_hooks::{ExplicitHook, HookSource},
    on_actions::{
        ExplicitHookRowBuildError, PulseCatalog, PulseScope, RecurringScenarioBuildError,
        RecurringScenarioReceipt, RecurringScenarioRunError, RecurringScenarioRunner,
        RecurringScenarioSelection, ScenarioIssue,
    },
    runtime::RuntimeWorld,
    scheduler::GameHour,
    triggers::{Scope, Truth},
};
use std::sync::Arc;
fn hook(name: &str, body: &str) -> Arc<ExplicitHook> {
    Arc::new(
        ExplicitHook::from_text(
            HookSource {
                path: "common/on_actions/synthetic.txt".into(),
                root_index: 0,
                member_index: 0,
                name: name.into(),
            },
            &format!("on_actions={{{name}={{effect={{{body}}}}}}}"),
        )
        .unwrap(),
    )
}
fn world() -> RuntimeWorld {
    let mut w = RuntimeWorld::default();
    for tag in ["GER", "FRA"] {
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        f.triggers.country.tag = Some(tag.into());
        f.triggers.country.flags.insert("ready".into(), false);
        w.countries.insert(tag.into(), f);
    }
    w
}
fn row(at: u64, proof: Truth, h: Arc<ExplicitHook>) -> RecurringScenarioSelection {
    RecurringScenarioSelection::ExplicitHook {
        at: GameHour(at),
        caller_confirmed: proof,
        current: PulseScope::Country("FRA".into()),
        root: PulseScope::Country("GER".into()),
        hook: h,
    }
}
#[test]
fn selector_keeps_identity_and_rolls_back_failed_hook() {
    let p = PulseCatalog::default();
    let e = Catalog::default();
    let first = hook("on_leave_faction", "ROOT={set_country_flag=ready}");
    let second = hook(
        "on_join_faction",
        "ROOT={clr_country_flag=ready} unsupported=yes",
    );
    let mut r = RecurringScenarioRunner::new(
        world(),
        &p,
        &e,
        vec![
            row(5, Truth::True, first.clone()),
            row(7, Truth::True, second.clone()),
        ],
        None,
    )
    .unwrap();
    assert_eq!(r.pending_explicit_hooks(), 2);
    assert!(
        matches!(&r.advance_budgeted(1).unwrap().receipts[0],RecurringScenarioReceipt::ExplicitHook{selection:0,source,receipt} if source==first.source()&&receipt.applied==1)
    );
    assert!(
        matches!(r.advance_budgeted(1),Err(RecurringScenarioRunError::Halted{failure,receipts}) if receipts.is_empty()&&failure.selection==1&&matches!(&failure.issue,ScenarioIssue::ExplicitHook{source,..} if source==second.source()))
    );
    assert_eq!(r.now(), GameHour(5));
    assert!(r.world().countries["GER"].triggers.country.flags["ready"]);
    assert!(!r.world().countries["FRA"].triggers.country.flags["ready"]);
    assert_eq!(r.pending_explicit_hooks(), 1);
    assert!(r.advance_budgeted(1).is_err());
}
#[test]
fn periodic_and_unconfirmed_rows_fail_preflight() {
    let p = PulseCatalog::default();
    let e = Catalog::default();
    assert!(matches!(
        RecurringScenarioRunner::new(
            world(),
            &p,
            &e,
            vec![row(
                0,
                Truth::True,
                hook("on_daily_GER", "set_country_flag=ready")
            )],
            None
        ),
        Err(RecurringScenarioBuildError::ExplicitHook {
            selection: 0,
            issue: ExplicitHookRowBuildError::Periodic
        })
    ));
    assert!(matches!(
        RecurringScenarioRunner::new(
            world(),
            &p,
            &e,
            vec![row(
                0,
                Truth::Unknown,
                hook("on_leave_faction", "set_country_flag=ready")
            )],
            None
        ),
        Err(RecurringScenarioBuildError::ExplicitHook {
            selection: 0,
            issue: ExplicitHookRowBuildError::Unconfirmed(Truth::Unknown)
        })
    ));
}

#[test]
#[ignore = "requires original HOI4_DIR"]
fn original_nordic_exact_hook_prepared_four_flags_then_independent_pulse() {
    use hoi4_data_engine::{
        on_actions::{
            ExplicitHookRunIssue, IntegerDrawPrepareError, PulseIntegerDrawSelection,
            PulseRunIssue, Schedule, Selection,
        },
        scheduler::{CivilCalendar, DateLabel, LeapPolicy},
        scripted_effects::{ExpansionLimits, ScriptedEffectCatalog},
        scripted_triggers::ScriptedTriggerCatalog,
    };
    use std::{collections::BTreeMap, path::PathBuf};
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let source = HookSource {
        path: "common/on_actions/09_aat_on_actions.txt".into(),
        root_index: 0,
        member_index: 33,
        name: "on_leave_faction".into(),
    };
    let h = Arc::new(ExplicitHook::load(&root, source.clone()).unwrap());
    h.verify_source(&root).unwrap();
    let effects = ScriptedEffectCatalog::load_original(&root).unwrap();
    let triggers = ScriptedTriggerCatalog::load_original(&root).unwrap();
    let trigger_map = BTreeMap::from([(
        "NORDIC_is_nordic".into(),
        "common/scripted_triggers/NORDIC_scripted_triggers.txt".into(),
    )]);
    let flags = [
        "NORDIC_council_leader",
        "NORDIC_league_leader",
        "NORDIC_union_leader",
        "NORDIC_alliance_member",
    ];
    let mut p = PulseCatalog::default();
    p.add_text("consumer.txt","on_actions={on_daily_NOR={effect={if={limit={NOT={has_country_flag=NORDIC_council_leader}} add_to_variable={x=1}}}}}").unwrap();
    let e = Catalog::default();
    let scope = PulseScope::Country("NOR".into());
    for known in [true, false] {
        let mut w = RuntimeWorld::default();
        let mut f = RuntimeFacts::default();
        f.triggers.scope = Scope::Country;
        f.triggers.country.tag = Some("NOR".into());
        f.triggers.country.original_tag = known.then(|| "NOR".into());
        f.triggers.country.in_faction = Some(true);
        f.triggers.country.faction_leader = Some(true);
        for flag in flags {
            f.triggers.country.flags.insert(flag.into(), true);
        }
        f.variables.insert("x".into(), 0.);
        w.countries.insert("NOR".into(), f);
        let cal = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian).unwrap();
        let mut r = RecurringScenarioRunner::new(
            w,
            &p,
            &e,
            vec![
                RecurringScenarioSelection::ExplicitHook {
                    at: GameHour(24),
                    caller_confirmed: Truth::True,
                    current: scope.clone(),
                    root: scope.clone(),
                    hook: h.clone(),
                },
                RecurringScenarioSelection::Pulse(Selection {
                    declaration: 0,
                    scope: scope.clone(),
                    schedule: Schedule::Repeat {
                        first: GameHour(0),
                        interval_hours: 24,
                        last: GameHour(24),
                    },
                }),
            ],
            Some(cal),
        )
        .unwrap();
        assert!(matches!(
            r.prepare_integer_draws(vec![PulseIntegerDrawSelection {
                selection: 0,
                due: GameHour(24),
                declaration: 0,
                source: p.declarations()[0].source.clone(),
                scope: scope.clone(),
                draws: vec![]
            }]),
            Err(IntegerDrawPrepareError::MissingSelection { selection: 0 })
        ));
        let tiny = ExpansionLimits {
            max_entries: 1,
            ..ExpansionLimits::default()
        };
        assert!(
            r.prepare_explicit_hook_scripts(
                &effects,
                &BTreeMap::new(),
                &triggers,
                &trigger_map,
                tiny
            )
            .is_err()
        );
        assert!(r.explicit_hook_script_usage().is_none());
        r.prepare_explicit_hook_scripts(
            &effects,
            &BTreeMap::new(),
            &triggers,
            &trigger_map,
            ExpansionLimits::default(),
        )
        .unwrap();
        assert!(r.explicit_hook_script_usage().unwrap().calls >= 1);
        let a = r.advance_budgeted(1).unwrap();
        assert!(
            matches!(&a.receipts[0],RecurringScenarioReceipt::Pulse{selection:1,receipt} if receipt.applied==0)
        );
        if known {
            let a = r.advance_budgeted(2).unwrap();
            assert!(a.complete);
            assert!(
                matches!(&a.receipts[0],RecurringScenarioReceipt::ExplicitHook{selection:0,source:s,receipt} if s==&source&&receipt.applied==4)
            );
            assert!(
                matches!(&a.receipts[1],RecurringScenarioReceipt::Pulse{selection:1,receipt} if receipt.applied==1)
            );
            assert_eq!(r.world().countries["NOR"].variables["x"], 1.);
            assert!(
                flags
                    .iter()
                    .all(|flag| !r.world().countries["NOR"].triggers.country.flags[*flag])
            );
        } else {
            match r.advance_budgeted(2) {
                Err(RecurringScenarioRunError::Halted { failure, receipts }) => {
                    assert!(receipts.is_empty());
                    assert_eq!(failure.selection, 0);
                    match failure.issue {
                        ScenarioIssue::ExplicitHook {
                            source: s,
                            issue: ExplicitHookRunIssue::Scripted(issue),
                        } => {
                            assert_eq!(s, source);
                            assert!(
                                matches!(*issue,PulseRunIssue::ScriptedTriggerHalt{limit,..} if limit.invocations.len()==1)
                            );
                        }
                        other => panic!("unexpected halt {other:?}"),
                    }
                }
                other => panic!("unexpected {other:?}"),
            }
            assert_eq!(r.now(), GameHour(0));
            assert_eq!(r.world().countries["NOR"].variables["x"], 0.);
            assert!(
                flags
                    .iter()
                    .all(|flag| r.world().countries["NOR"].triggers.country.flags[*flag])
            );
        }
        assert_eq!(
            r.world().countries["NOR"].triggers.country.in_faction,
            Some(true)
        );
        assert_eq!(
            r.world().countries["NOR"].triggers.country.faction_leader,
            Some(true)
        );
        assert!(r.world().countries["NOR"].triggers.observed_date.is_none());
    }
    h.verify_source(&root).unwrap();
}
