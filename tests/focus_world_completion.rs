use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts},
    events::{Catalog, FileKind},
    focus_rules::{
        FocusCompletionError, project_confirmed_focus_completion,
        project_confirmed_world_focus_completion,
    },
    runtime::RuntimeWorld,
    script::parse,
    triggers::{
        Scope,
        Truth::{False, True, Unknown},
    },
};

fn catalog() -> Catalog {
    let mut c = Catalog::default();
    assert!(c.add_text(
        "focus.txt".into(),
        FileKind::Focus,
        r#"
      focus_tree={id=fixture
        focus={id=success available={has_global_flag=ready}
          completion_reward={
            set_global_flag=signal
            if={limit={has_global_flag=signal} add_political_power=5}
            clr_global_flag=signal
            if={limit={NOT={has_global_flag=signal}} set_country_flag=done}
            set_global_flag=visible
          }}
        focus={id=failed completion_reward={
            set_global_flag=signal add_political_power=5 set_country_flag=prefix unsupported=yes
          }}
        focus={id=unknown completion_reward={
            set_global_flag=signal add_political_power=5
            if={limit={has_global_flag=unobserved} set_country_flag=never}
          }}
        focus={id=dispatch completion_reward={
            set_global_flag=signal country_event=fixture.1
          }}
        focus={id=routed completion_reward={ set_global_flag=signal BBB={set_country_flag=routed} }}
      }
    "#
    ));
    c.finish();
    c
}
fn country(tag: &str, id: &str) -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some(tag.into());
    f.country_political_power = Some(50.0);
    f.triggers
        .country
        .completed_focuses
        .insert(id.into(), false);
    f
}
fn world(tag: &str, id: &str) -> RuntimeWorld {
    let mut w = RuntimeWorld::default();
    w.countries.insert(tag.into(), country(tag, id));
    w.countries.insert("BBB".into(), country("BBB", id));
    w.global_flags.insert("signal".into(), false);
    w.global_flags.insert("preserve".into(), true);
    w
}

#[test]
fn world_reward_and_completion_commit_staged_flags_visible_to_later_guards() {
    let c = catalog();
    let mut w = world("AAA", "success");
    w.global_flags.insert("ready".into(), true);
    let receipt =
        project_confirmed_world_focus_completion(&c, "AAA", "success", True, &mut w).unwrap();
    assert_eq!(receipt.applied, 5);
    assert_eq!(receipt.selected_branches, 2);
    let a = &w.countries["AAA"];
    assert_eq!(a.country_political_power, Some(55.0));
    assert_eq!(a.triggers.country.completed_focuses["success"], true);
    assert_eq!(a.triggers.country.flags["done"], true);
    assert_eq!(w.global_flags["signal"], false);
    assert_eq!(w.global_flags["visible"], true);
    assert_eq!(w.global_flags["preserve"], true);
    let b = &w.countries["BBB"];
    assert_eq!(b.triggers.country.completed_focuses["success"], false);
    assert_eq!(b.country_political_power, Some(50.0));
    assert!(b.triggers.country.flags.is_empty());
    assert_eq!(
        b.evaluate_with_global_flags(&parse("has_global_flag=visible").unwrap(), &w.global_flags),
        True
    );
    assert_eq!(
        project_confirmed_world_focus_completion(&c, "AAA", "success", True, &mut w),
        Err(FocusCompletionError::CompletionNotKnownIncomplete(True))
    );
}

#[test]
fn world_gates_and_identity_fail_closed_and_local_api_unchanged() {
    let c = catalog();
    let mut w = world("AAA", "success");
    for (tag, expected) in [
        ("missing", FocusCompletionError::CountryIdentityMismatch),
        ("CCC", FocusCompletionError::MissingCountry),
    ] {
        assert_eq!(
            project_confirmed_world_focus_completion(&c, tag, "success", True, &mut w),
            Err(expected)
        );
    }
    assert!(
        matches!(project_confirmed_world_focus_completion(&c,"AAA","success",True,&mut w),Err(FocusCompletionError::Gate(g)) if g.available==Unknown)
    );
    w.global_flags.insert("ready".into(), false);
    assert!(
        matches!(project_confirmed_world_focus_completion(&c,"AAA","success",True,&mut w),Err(FocusCompletionError::Gate(g)) if g.available==False)
    );
    w.global_flags.insert("ready".into(), true);
    w.countries.get_mut("AAA").unwrap().triggers.country.tag = Some("BBB".into());
    assert_eq!(
        project_confirmed_world_focus_completion(&c, "AAA", "success", True, &mut w),
        Err(FocusCompletionError::CountryIdentityMismatch)
    );
    w.countries.get_mut("AAA").unwrap().triggers.country.tag = Some("AAA".into());
    w.countries.get_mut("AAA").unwrap().triggers.scope = Scope::State;
    assert_eq!(
        project_confirmed_world_focus_completion(&c, "AAA", "success", True, &mut w),
        Err(FocusCompletionError::CountryIdentityMismatch)
    );
    w.countries.get_mut("AAA").unwrap().triggers.scope = Scope::Country;
    assert_eq!(
        project_confirmed_world_focus_completion(&c, "AAA", "success", Unknown, &mut w),
        Err(FocusCompletionError::CallerUnconfirmed(Unknown))
    );
    assert!(
        matches!(project_confirmed_focus_completion(&c,"success",True,w.countries.get_mut("AAA").unwrap()),Err(FocusCompletionError::Gate(g)) if g.available==Unknown)
    );
    assert_eq!(w.countries["AAA"].country_political_power, Some(50.0));
    assert_eq!(
        w.countries["AAA"].triggers.country.completed_focuses["success"],
        false
    );
    assert_eq!(w.global_flags["signal"], false);
    assert_eq!(w.global_flags.get("visible"), None);
}

#[test]
fn unsupported_and_unknown_reward_prefix_rolls_back_every_scope_and_global() {
    let c = catalog();
    for (id, expected) in [
        ("failed", HaltReason::UnsupportedEffect),
        ("unknown", HaltReason::UnknownCondition),
        ("dispatch", HaltReason::UnsupportedEffect),
        ("routed", HaltReason::UnsupportedEffect),
    ] {
        let mut w = world("AAA", id);
        let global_before = w.global_flags.clone();
        let error =
            project_confirmed_world_focus_completion(&c, "AAA", id, True, &mut w).unwrap_err();
        assert!(
            matches!(error, FocusCompletionError::RewardHalt{reason,applied_before_halt,..} if reason==expected && applied_before_halt>0),
            "{error:?}"
        );
        assert_eq!(w.global_flags, global_before);
        for tag in ["AAA", "BBB"] {
            assert_eq!(w.countries[tag].country_political_power, Some(50.0));
            assert_eq!(
                w.countries[tag].triggers.country.completed_focuses[id],
                false
            );
            assert!(w.countries[tag].triggers.country.flags.is_empty());
        }
    }
}

#[test]
#[ignore = "requires installed original HOI4_DIR"]
fn original_spain_focus_commits_exact_pp_and_global_reward_or_neither() {
    let root = std::env::var_os("HOI4_DIR").expect("HOI4_DIR");
    let c = Catalog::load(std::path::Path::new(&root)).unwrap();
    let id = "SPA_sin_paquito";
    let mut w = world("SPA", id);
    w.countries
        .get_mut("SPA")
        .unwrap()
        .triggers
        .country
        .completed_focuses
        .insert("SPA_secure_the_northern_garrisons".into(), true);
    assert!(
        matches!(project_confirmed_world_focus_completion(&c,"SPA",id,True,&mut w),Err(FocusCompletionError::Gate(g)) if g.exclusive_clear==Unknown)
    );
    assert!(!w.global_flags.contains_key("SPR_sin_paquito"));
    assert_eq!(w.countries["SPA"].country_political_power, Some(50.0));
    let a = w.countries.get_mut("SPA").unwrap();
    a.triggers
        .country
        .completed_focuses
        .insert("SPA_con_paquito".into(), false);
    a.country_political_power = None;
    assert!(matches!(
        project_confirmed_world_focus_completion(&c, "SPA", id, True, &mut w),
        Err(FocusCompletionError::RewardHalt {
            reason: HaltReason::MissingPoliticalPower,
            ..
        })
    ));
    assert!(!w.global_flags.contains_key("SPR_sin_paquito"));
    assert_eq!(
        w.countries["SPA"].triggers.country.completed_focuses[id],
        false
    );
    w.countries.get_mut("SPA").unwrap().country_political_power = Some(50.0);
    let r = project_confirmed_world_focus_completion(&c, "SPA", id, True, &mut w).unwrap();
    assert_eq!(r.applied, 2);
    assert_eq!(w.countries["SPA"].country_political_power, Some(110.0));
    assert_eq!(
        w.countries["SPA"].triggers.country.completed_focuses[id],
        true
    );
    assert_eq!(w.global_flags["SPR_sin_paquito"], true);
    assert_eq!(w.countries["BBB"].country_political_power, Some(50.0));
}
