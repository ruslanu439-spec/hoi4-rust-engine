use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts},
    events::{Catalog, FileKind},
    focus_rules::{FocusCompletionError, QueryError, project_confirmed_focus_completion},
    script::parse,
    triggers::{
        Scope,
        Truth::{False, True, Unknown},
    },
};

fn catalog() -> Catalog {
    let mut c = Catalog::default();
    assert!(c.add_text("fixture_focus.txt".into(), FileKind::Focus, r#"
        focus_tree = { id = fixture
            focus = { id = selected prerequisite = { focus = A focus = B }
                mutually_exclusive = { focus = rival }
                available = { has_political_power > 49 NOT={has_completed_focus=blocked} }
                completion_reward = { add_political_power=120 set_country_flag=done }
            }
            focus = { id = bad_reward completion_reward={ add_political_power=5 unknown_effect=yes } }
            focus = { id = global_reward completion_reward={ add_political_power=5 set_global_flag=global } }
            focus = { id = duplicate_reward completion_reward={ add_political_power=5 } completion_reward={} }
            focus = { id = malformed_reward completion_reward=yes }
            focus = { id = missing_reward }
            focus = { id = duplicate completion_reward={} }
            focus = { id = duplicate completion_reward={} }
            focus = { id = self_gate completion_reward={ if={ limit={ has_completed_focus=self_gate } add_political_power=5 } } }
        }
        shared_focus = { id = shared completion_reward={} }
    "#));
    c.finish();
    c
}

fn facts(id: &str) -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.country_political_power = Some(50.0);
    f.triggers.country.completed_focuses.extend([
        (id.into(), false),
        ("A".into(), true),
        ("rival".into(), false),
        ("blocked".into(), false),
    ]);
    f
}

#[test]
fn completion_reward_and_canonical_completion_commit_together() {
    let c = catalog();
    let mut f = facts("selected");
    let receipt = project_confirmed_focus_completion(&c, "selected", True, &mut f).unwrap();
    assert_eq!(receipt.applied, 2);
    assert_eq!(f.country_political_power, Some(170.0));
    assert_eq!(
        f.triggers.country.completed_focuses.get("selected"),
        Some(&true)
    );
    assert_eq!(f.triggers.country.flags.get("done"), Some(&true));
    assert_eq!(
        f.evaluate(&parse("has_completed_focus=selected").unwrap()),
        True
    );
    assert_eq!(
        project_confirmed_focus_completion(&c, "selected", True, &mut f),
        Err(FocusCompletionError::CompletionNotKnownIncomplete(True))
    );
    assert_eq!(f.country_political_power, Some(170.0));
}

#[test]
fn confirmation_scope_completion_and_gates_fail_closed() {
    let c = catalog();
    let mut f = facts("selected");
    for caller in [False, Unknown] {
        assert_eq!(
            project_confirmed_focus_completion(&c, "selected", caller, &mut f),
            Err(FocusCompletionError::CallerUnconfirmed(caller))
        );
    }
    f.triggers.scope = Scope::State;
    assert_eq!(
        project_confirmed_focus_completion(&c, "selected", True, &mut f),
        Err(FocusCompletionError::WrongScope)
    );
    f.triggers.scope = Scope::Country;
    f.triggers.country.completed_focuses.remove("selected");
    assert_eq!(
        project_confirmed_focus_completion(&c, "selected", True, &mut f),
        Err(FocusCompletionError::CompletionNotKnownIncomplete(Unknown))
    );
    f.triggers
        .country
        .completed_focuses
        .insert("selected".into(), false);
    f.triggers.country.completed_focuses.remove("A");
    assert!(
        matches!(project_confirmed_focus_completion(&c,"selected",True,&mut f),Err(FocusCompletionError::Gate(g)) if g.prerequisites==Unknown)
    );
    f.triggers
        .country
        .completed_focuses
        .insert("A".into(), true);
    f.triggers
        .country
        .completed_focuses
        .insert("rival".into(), true);
    assert!(
        matches!(project_confirmed_focus_completion(&c,"selected",True,&mut f),Err(FocusCompletionError::Gate(g)) if g.exclusive_clear==False)
    );
    f.triggers.country.completed_focuses.remove("rival");
    assert!(
        matches!(project_confirmed_focus_completion(&c,"selected",True,&mut f),Err(FocusCompletionError::Gate(g)) if g.exclusive_clear==Unknown)
    );
    f.triggers
        .country
        .completed_focuses
        .insert("rival".into(), false);
    f.triggers
        .country
        .completed_focuses
        .insert("blocked".into(), true);
    assert!(
        matches!(project_confirmed_focus_completion(&c,"selected",True,&mut f),Err(FocusCompletionError::Gate(g)) if g.available==False)
    );
    f.triggers.country.completed_focuses.remove("blocked");
    assert!(
        matches!(project_confirmed_focus_completion(&c,"selected",True,&mut f),Err(FocusCompletionError::Gate(g)) if g.available==Unknown)
    );
    assert_eq!(f.country_political_power, Some(50.0));
    assert_eq!(
        f.triggers.country.completed_focuses.get("selected"),
        Some(&false)
    );
    assert!(f.triggers.country.flags.is_empty());
}

#[test]
fn malformed_ambiguous_and_unsupported_rewards_roll_back() {
    let c = catalog();
    for id in [
        "bad_reward",
        "global_reward",
        "duplicate_reward",
        "malformed_reward",
        "missing_reward",
        "duplicate",
        "self_gate",
        "shared",
        "absent",
    ] {
        let mut f = facts(id);
        let error = project_confirmed_focus_completion(&c, id, True, &mut f).unwrap_err();
        match id {
            "bad_reward" | "global_reward" => assert!(matches!(
                error,
                FocusCompletionError::RewardHalt {
                    reason: HaltReason::UnsupportedEffect,
                    ..
                }
            )),
            "duplicate" => assert_eq!(error, FocusCompletionError::Query(QueryError::Ambiguous)),
            "absent" => assert_eq!(error, FocusCompletionError::Query(QueryError::Missing)),
            "self_gate" => assert_eq!(error, FocusCompletionError::SelfCompletionRewardDependency),
            "shared" => assert_eq!(error, FocusCompletionError::UnsupportedFocusKind),
            _ => assert_eq!(error, FocusCompletionError::InvalidReward),
        }
        assert_eq!(f.country_political_power, Some(50.0), "{id}");
        assert_eq!(
            f.triggers.country.completed_focuses.get(id),
            Some(&false),
            "{id}"
        );
        assert!(f.triggers.country.flags.is_empty(), "{id}");
    }
}

#[test]
#[ignore = "requires installed original HOI4_DIR"]
fn original_hungarian_balanced_budget_reward_uses_observed_exclusivity() {
    let root = std::env::var_os("HOI4_DIR").expect("HOI4_DIR");
    let c = Catalog::load(std::path::Path::new(&root)).unwrap();
    let id = "HUN_balanced_budget";
    let mut f = facts(id);
    assert!(
        matches!(project_confirmed_focus_completion(&c,id,True,&mut f),Err(FocusCompletionError::Gate(g)) if g.exclusive_clear==Unknown)
    );
    assert_eq!(f.country_political_power, Some(50.0));
    assert_eq!(f.triggers.country.completed_focuses.get(id), Some(&false));
    f.triggers
        .country
        .completed_focuses
        .insert("HUN_economic_intervention".into(), false);
    let receipt = project_confirmed_focus_completion(&c, id, True, &mut f).unwrap();
    assert_eq!(receipt.applied, 1);
    assert_eq!(f.country_political_power, Some(170.0));
    assert_eq!(f.triggers.country.completed_focuses.get(id), Some(&true));
}
