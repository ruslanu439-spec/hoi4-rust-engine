use hoi4_data_engine::{
    country::CountrySnapshot,
    effects::{HaltReason, RuntimeFacts},
    history::Date,
    runtime::{LiteralRootBinding, RootBoundAction, RuntimeAction, RuntimeWorld},
    script::{Entry, parse},
    triggers::{Scope, Truth},
};
use std::{fs, path::PathBuf};
fn p(s: &str) -> Vec<Entry> {
    parse(s).unwrap()
}
fn fixture() -> RuntimeWorld {
    let mut w = RuntimeWorld::default();
    for tag in ["GER", "FRA", "DEN"] {
        w.insert_country(tag, &CountrySnapshot::default());
    }
    let mut state = RuntimeFacts::default();
    state.triggers.scope = Scope::State;
    state.triggers.state.id = Some(7);
    state.state_flags.insert("initial".into(), true);
    w.states.insert(7, state);
    w.countries
        .get_mut("DEN")
        .unwrap()
        .triggers
        .country
        .flags
        .insert("initial".into(), true);
    w
}

#[test]
fn caller_bound_root_is_fixed_when_current_scope_changes_and_per_block() {
    let mut w = fixture();
    let first = p(
        "GER={if={limit={ROOT={has_country_flag=initial}} ROOT={set_country_flag=from_nested give_military_access=FRA}}} if={limit={ROOT={has_country_flag=from_nested} FRA={has_military_access_to=DEN}} set_country_flag=current_saw_root}",
    );
    let second = p(
        "if={limit={ROOT={always=yes} DEN={has_country_flag=from_nested}} ROOT={set_country_flag=second_root}}",
    );
    let receipts = w
        .execute_literal_scoped_batch_with_root(&[
            RootBoundAction {
                current: RuntimeAction::Country("FRA", &first),
                root: LiteralRootBinding::Country("DEN"),
            },
            RootBoundAction {
                current: RuntimeAction::Country("FRA", &second),
                root: LiteralRootBinding::Country("GER"),
            },
        ])
        .unwrap();
    assert_eq!(
        receipts
            .iter()
            .map(|r| (r.applied, r.selected_branches))
            .collect::<Vec<_>>(),
        vec![(3, 2), (1, 1)]
    );
    assert_eq!(
        w.eval_country("DEN", &p("has_country_flag=from_nested")),
        Truth::True
    );
    assert_eq!(
        w.eval_country(
            "FRA",
            &p("has_country_flag=current_saw_root has_military_access_to=DEN")
        ),
        Truth::True
    );
    assert_eq!(
        w.eval_country("GER", &p("has_country_flag=second_root")),
        Truth::True
    );
    assert_eq!(
        w.eval_country("DEN", &p("has_country_flag=second_root")),
        Truth::Unknown
    );
    assert_eq!(
        w.eval_country("FRA", &p("has_country_flag=from_nested")),
        Truth::Unknown
    );
}

#[test]
fn explicitly_bound_state_root_uses_canonical_state_and_can_be_seen_later() {
    let mut w = fixture();
    let first = p(
        "if={limit={ROOT={has_state_flag=initial}} ROOT={clr_state_flag=initial}} if={limit={ROOT={NOT={has_state_flag=initial}}} set_country_flag=state_cleared}",
    );
    let second = p("ROOT={set_state_flag=second}");
    let r = w
        .execute_literal_scoped_batch_with_root(&[
            RootBoundAction {
                current: RuntimeAction::Country("FRA", &first),
                root: LiteralRootBinding::State(7),
            },
            RootBoundAction {
                current: RuntimeAction::Country("DEN", &second),
                root: LiteralRootBinding::State(7),
            },
        ])
        .unwrap();
    assert_eq!(r.iter().map(|r| r.applied).collect::<Vec<_>>(), vec![2, 1]);
    assert_eq!(w.eval_state(7, &p("has_state_flag=initial")), Truth::False);
    assert_eq!(w.eval_state(7, &p("has_state_flag=second")), Truth::True);
    assert_eq!(
        w.eval_country("FRA", &p("has_country_flag=state_cleared")),
        Truth::True
    );
}

#[test]
fn legacy_and_dynamic_contexts_stay_unknown_invalid_bindings_and_late_halts_are_atomic() {
    let first = p("ROOT={set_country_flag=before} set_global_flag=before");
    let mut w = fixture();
    let legacy = p("if={limit={ROOT={always=yes}} set_country_flag=bad}");
    assert_eq!(
        w.execute_literal_scoped_batch(&[RuntimeAction::Country("FRA", &legacy)])
            .unwrap_err()
            .reason,
        HaltReason::UnknownCondition
    );
    assert!(
        w.execute_literal_scoped_batch(&[RuntimeAction::Country("FRA", &first)])
            .is_err()
    );
    for (bad, expected_path, reason) in [
        (
            "if={limit={FROM={always=yes}} set_country_flag=bad}",
            vec![0],
            HaltReason::UnknownCondition,
        ),
        (
            "if={limit={PREV={always=yes}} set_country_flag=bad}",
            vec![0],
            HaltReason::UnknownCondition,
        ),
        (
            "if={limit={THIS={always=yes}} set_country_flag=bad}",
            vec![0],
            HaltReason::UnknownCondition,
        ),
        (
            "if={limit={tag=ROOT} set_country_flag=bad}",
            vec![0],
            HaltReason::UnknownCondition,
        ),
        (
            "if={limit={ROOT.FROM={always=yes}} set_country_flag=bad}",
            vec![0],
            HaltReason::UnknownCondition,
        ),
        ("ROOT=yes", vec![0], HaltReason::InvalidShape),
        (
            "ROOT>{set_country_flag=bad}",
            vec![0],
            HaltReason::InvalidShape,
        ),
        (
            "ROOT={unsupported_fixture=yes}",
            vec![0, 0],
            HaltReason::UnsupportedEffect,
        ),
    ] {
        let bad = p(bad);
        let e = w
            .execute_literal_scoped_batch_with_root(&[
                RootBoundAction {
                    current: RuntimeAction::Country("FRA", &first),
                    root: LiteralRootBinding::Country("DEN"),
                },
                RootBoundAction {
                    current: RuntimeAction::Country("GER", &bad),
                    root: LiteralRootBinding::Country("DEN"),
                },
            ])
            .unwrap_err();
        assert_eq!((e.block, e.path, e.reason), (1, expected_path, reason));
        assert!(w.global_flags.is_empty());
        assert_eq!(
            w.eval_country("DEN", &p("has_country_flag=before")),
            Truth::Unknown
        );
    }
    let plain = p("set_country_flag=plain");
    for root in [
        LiteralRootBinding::Country("ZZZ"),
        LiteralRootBinding::State(8),
        LiteralRootBinding::State(0),
    ] {
        let e = w
            .execute_literal_scoped_batch_with_root(&[
                RootBoundAction {
                    current: RuntimeAction::Country("FRA", &first),
                    root: LiteralRootBinding::Country("DEN"),
                },
                RootBoundAction {
                    current: RuntimeAction::Country("GER", &plain),
                    root,
                },
            ])
            .unwrap_err();
        assert_eq!((e.block, e.path), (1, vec![]));
        assert!(w.global_flags.is_empty());
        assert_eq!(
            w.eval_country("DEN", &p("has_country_flag=before")),
            Truth::Unknown
        );
    }
    w.countries.get_mut("DEN").unwrap().triggers.country.tag = Some("GER".into());
    assert!(
        w.execute_literal_scoped_batch_with_root(&[RootBoundAction {
            current: RuntimeAction::Country("FRA", &plain),
            root: LiteralRootBinding::Country("DEN")
        }])
        .is_err()
    );
    assert_eq!(
        w.eval_country("FRA", &p("has_country_flag=plain")),
        Truth::Unknown
    );
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_on_subject_free_root_flag_clear_uses_only_explicit_bound_country() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").unwrap());
    let text = fs::read_to_string(root.join("common/on_actions/09_aat_on_actions.txt")).unwrap();
    let lines: Vec<_> = text.lines().collect();
    let body = p(&lines[2466..2476].join("\n"));
    assert_eq!(
        body,
        p(
            "if={limit={ROOT={has_country_flag=DEN_is_protectorate_flag}} ROOT={clr_country_flag=DEN_is_protectorate_flag}}"
        )
    );
    let mut w = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    for tag in ["DEN", "FRA"] {
        w.countries
            .get_mut(tag)
            .unwrap()
            .triggers
            .country
            .flags
            .insert("DEN_is_protectorate_flag".into(), true);
    }
    // The flag observations and ROOT/current binding are caller-supplied; the
    // original on_subject_free event is not automatically dispatched.
    assert_eq!(
        w.execute_literal_scoped_batch(&[RuntimeAction::Country("FRA", &body)])
            .unwrap_err()
            .reason,
        HaltReason::UnknownCondition
    );
    let action = RootBoundAction {
        current: RuntimeAction::Country("FRA", &body),
        root: LiteralRootBinding::Country("DEN"),
    };
    let r = w.execute_literal_scoped_batch_with_root(&[action]).unwrap();
    assert_eq!((r[0].applied, r[0].selected_branches), (1, 1));
    assert_eq!(
        w.eval_country("DEN", &p("has_country_flag=DEN_is_protectorate_flag")),
        Truth::False
    );
    assert_eq!(
        w.eval_country("FRA", &p("has_country_flag=DEN_is_protectorate_flag")),
        Truth::True
    );
    let r = w.execute_literal_scoped_batch_with_root(&[action]).unwrap();
    assert_eq!((r[0].applied, r[0].selected_branches), (0, 0));
}
