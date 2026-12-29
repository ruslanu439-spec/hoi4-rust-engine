use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts, execute},
    events::Catalog,
    focus_rules::{FocusCompletionError, project_confirmed_world_focus_completion},
    runtime::{RuntimeAction, RuntimeWorld},
    script::{Entry, Value, parse},
    triggers::{
        Scope,
        Truth::{False, True, Unknown},
    },
};
fn country(scope: Scope, slots: Option<u32>) -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = scope;
    f.triggers.country.tag = Some("ARG".into());
    f.triggers.country.research_slots = slots;
    f
}
#[test]
fn exact_set_add_and_current_only_comparison() {
    let mut f = country(Scope::Country, None);
    assert_eq!(
        f.evaluate(&parse("amount_research_slots>2").unwrap()),
        Unknown
    );
    let a=parse("set_research_slots=3 if={limit={amount_research_slots>2} add_research_slot=1} add_research_slot=-2 add_research_slot=+1").unwrap();
    let r = execute(&a, &mut f);
    assert!(r.complete(), "{r:?}");
    assert_eq!((r.applied, r.selected_branches), (4, 1));
    assert_eq!(f.triggers.country.research_slots, Some(3));
    assert_eq!(f.evaluate(&parse("amount_research_slots<4").unwrap()), True);
    assert_eq!(
        f.evaluate(&parse("amount_research_slots>3").unwrap()),
        False
    );
    for t in [
        "amount_research_slots=3",
        "amount_research_slots>2.5",
        "amount_research_slots>var:x",
        "original_research_slots>2",
    ] {
        assert_eq!(f.evaluate(&parse(t).unwrap()), Unknown, "{t}");
    }
    f.triggers.scope = Scope::State;
    assert_eq!(
        f.evaluate(&parse("amount_research_slots>2").unwrap()),
        Unknown
    );
}
#[test]
fn invalid_scope_missing_and_out_of_range_are_atomic() {
    for (scope, before, text, reason) in [
        (
            Scope::Country,
            None,
            "add_research_slot=0",
            HaltReason::MissingResearchSlots,
        ),
        (
            Scope::State,
            Some(3),
            "set_research_slots=4",
            HaltReason::WrongOrUnknownScope,
        ),
        (
            Scope::Unknown,
            Some(3),
            "add_research_slot=1",
            HaltReason::WrongOrUnknownScope,
        ),
        (
            Scope::Country,
            Some(3),
            "set_research_slots=-1",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(3),
            "set_research_slots=3.0",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(3),
            "set_research_slots=4294967296",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(3),
            "add_research_slot=var:x",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(3),
            "add_research_slot=0.5",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(3),
            "add_research_slot=-4",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(u32::MAX),
            "add_research_slot=1",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(3),
            "add_research_slot=9223372036854775808",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(3),
            "set_research_slots={value=3}",
            HaltReason::InvalidShape,
        ),
        (
            Scope::Country,
            Some(3),
            "set_research_slots>4",
            HaltReason::InvalidShape,
        ),
    ] {
        let mut f = country(scope, before);
        let a = parse(text).unwrap();
        let r = execute(&a, &mut f);
        assert_eq!(r.applied, 0);
        assert_eq!(r.halt.unwrap().reason, reason, "{text}");
        assert_eq!(f.triggers.country.research_slots, before);
    }
}
#[test]
fn exact_u32_boundaries_and_world_rollback() {
    let mut f = country(Scope::Country, None);
    let a = parse(
        "set_research_slots=4294967295 add_research_slot=-4294967295 add_research_slot=4294967295",
    )
    .unwrap();
    assert!(execute(&a, &mut f).complete());
    assert_eq!(f.triggers.country.research_slots, Some(u32::MAX));
    let mut w = RuntimeWorld::default();
    w.countries.insert("ARG".into(), f);
    let a = parse("set_research_slots=0 set_global_flag=prefix").unwrap();
    let b = parse("add_research_slot=-1").unwrap();
    assert!(
        w.execute_batch(&[
            RuntimeAction::Country("ARG", &a),
            RuntimeAction::Country("ARG", &b)
        ])
        .is_err()
    );
    assert_eq!(
        w.countries["ARG"].triggers.country.research_slots,
        Some(u32::MAX)
    );
    assert!(w.global_flags.is_empty());
}
#[test]
#[ignore = "requires HOI4_DIR, original files read-only"]
fn original_arg_focus_slot_reward_and_completion_atomic() {
    let root = std::env::var_os("HOI4_DIR").unwrap();
    let c = Catalog::load(std::path::Path::new(&root)).unwrap();
    let id = "ARG_universidad_de_buenos_aires";
    for (before, reason) in [
        (None, Some(HaltReason::MissingResearchSlots)),
        (Some(u32::MAX), Some(HaltReason::UnsupportedNumericValue)),
        (Some(3), None),
    ] {
        let mut f = country(Scope::Country, before);
        f.triggers
            .country
            .completed_focuses
            .insert(id.into(), false);
        f.triggers
            .country
            .completed_focuses
            .insert("ARG_towards_a_greater_argentina".into(), true);
        let mut w = RuntimeWorld::default();
        w.countries.insert("ARG".into(), f);
        let result = project_confirmed_world_focus_completion(&c, "ARG", id, True, &mut w);
        if let Some(reason) = reason {
            assert!(
                matches!(result,Err(FocusCompletionError::RewardHalt{reason:r,..}) if r==reason),
                "{result:?}"
            );
            assert_eq!(w.countries["ARG"].triggers.country.research_slots, before);
            assert!(!w.countries["ARG"].triggers.country.completed_focuses[id]);
        } else {
            assert_eq!(result.unwrap().applied, 1);
            assert_eq!(w.countries["ARG"].triggers.country.research_slots, Some(4));
            assert!(w.countries["ARG"].triggers.country.completed_focuses[id]);
        }
    }
}
#[test]
#[ignore = "requires HOI4_DIR, original files read-only"]
fn original_ger_history_selected_direct_setter() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").unwrap());
    let ast =
        parse(&std::fs::read_to_string(root.join("history/countries/GER - Germany.txt")).unwrap())
            .unwrap();
    let entries:Vec<_>=ast.iter().filter(|e|matches!(e,Entry::Assign{key,op,value:Value::Atom(_)} if key=="set_research_slots"&&op=="=")).collect();
    assert_eq!(entries.len(), 1);
    let mut f = country(Scope::Country, None);
    f.triggers.country.tag = Some("GER".into());
    let r = execute(std::slice::from_ref(entries[0]), &mut f);
    assert!(r.complete(), "{r:?}");
    assert_eq!(f.triggers.country.research_slots, Some(4));
    assert_eq!(f.evaluate(&parse("amount_research_slots>3").unwrap()), True);
    assert_eq!(
        f.evaluate(&parse("original_research_slots>3").unwrap()),
        Unknown
    );
}

#[test]
fn current_and_unmodeled_original_research_names_cannot_shadow_builtin() {
    use hoi4_data_engine::scripted_effects::{
        ExpansionError, ExpansionLimits, ScriptedEffectCatalog,
    };
    use hoi4_data_engine::scripted_triggers::{ResolveError, ScriptedTriggerCatalog};
    let path = std::path::Path::new("common/scripted_triggers/fixture.txt");
    let mut triggers = ScriptedTriggerCatalog::default();
    triggers
        .add_text(
            path,
            "amount_research_slots={always=yes} original_research_slots={always=yes}",
        )
        .unwrap();
    for key in ["amount_research_slots", "original_research_slots"] {
        let call = parse(&format!("{key}=yes")).unwrap();
        assert_eq!(
            triggers.resolve(path, &call[0]).unwrap_err(),
            ResolveError::ReservedName
        );
    }
    let path = std::path::Path::new("common/scripted_effects/fixture.txt");
    let mut effects = ScriptedEffectCatalog::default();
    effects.add_text(path,"add_research_slot={set_country_flag=wrong} set_research_slots={set_country_flag=wrong}").unwrap();
    for key in ["add_research_slot", "set_research_slots"] {
        let call = parse(&format!("{key}=yes")).unwrap();
        assert!(
            matches!(effects.expand(&call,&std::collections::BTreeMap::from([(key.into(),path.to_owned())]),ExpansionLimits::default()),Err(ExpansionError::ReservedBinding{name}) if name==key)
        );
    }
}
