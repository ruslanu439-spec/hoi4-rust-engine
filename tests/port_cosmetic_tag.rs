use hoi4_data_engine::{
    effects::{
        CosmeticTagRegistryError as RegistryError, HaltReason, RuntimeFacts, VerifiedCosmeticTags,
        execute,
    },
    on_actions::{Period, PulseCatalog, PulseRunner, PulseScope, Schedule, Selection},
    runtime::{RuntimeAction, RuntimeWorld},
    scheduler::GameHour,
    script::parse,
    scripted_effects::{ExpansionLimits, ScriptedEffectCatalog},
    scripted_triggers::{ResolveError, ScriptedTriggerCatalog},
    triggers::{
        CosmeticTagObservation, Scope,
        Truth::{False, True, Unknown},
    },
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
fn country(tag: &str) -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some(tag.into());
    f.triggers.country.original_tag = Some(tag.into());
    f
}

#[test]
fn cosmetic_tag_presence_uses_only_independent_typed_observation() {
    let mut f = country("SYR");
    let q = parse("has_cosmetic_tag=SYR_mandate").unwrap();
    assert_eq!(f.evaluate(&q), Unknown);
    assert_eq!(f.evaluate(&parse("tag=SYR").unwrap()), True);
    f.triggers.country.cosmetic_tag = CosmeticTagObservation::Tag("SYR_mandate".into());
    assert_eq!(f.evaluate(&q), True);
    assert_eq!(
        f.evaluate(&parse("has_cosmetic_tag=LEB_vichy").unwrap()),
        False
    );
    for text in [
        "has_cosmetic_tag=ROOT",
        "has_cosmetic_tag=var:tag",
        "has_cosmetic_tag=ROOT.tag",
        "has_cosmetic_tag={tag=SYR_mandate}",
        "has_cosmetic_tag>SYR_mandate",
    ] {
        assert_eq!(f.evaluate(&parse(text).unwrap()), Unknown, "{text}");
    }
    f.triggers.country.cosmetic_tag = CosmeticTagObservation::NoTag;
    assert_eq!(f.evaluate(&q), False);
    f.triggers.country.cosmetic_tag = CosmeticTagObservation::Tag("ROOT.tag".into());
    assert_eq!(f.evaluate(&q), Unknown);
    f.triggers.country.cosmetic_tag = CosmeticTagObservation::Tag("SYR_mandate".into());
    f.triggers.scope = Scope::State;
    assert_eq!(f.evaluate(&q), Unknown);
}

#[test]
fn exact_cosmetic_drop_does_not_change_identity_and_unsupported_forms_are_atomic() {
    let mut f = country("SYR");
    f.triggers.country.cosmetic_tag = CosmeticTagObservation::Tag("SYR_mandate".into());
    for (text, reason) in [
        ("drop_cosmetic_tag=no", HaltReason::InvalidShape),
        (
            "drop_cosmetic_tag={tag=SYR_mandate}",
            HaltReason::InvalidShape,
        ),
        (
            "set_cosmetic_tag=SYR_vichy",
            HaltReason::UnverifiedCosmeticTag,
        ),
    ] {
        let ast = parse(text).unwrap();
        assert_eq!(execute(&ast, &mut f).halt.unwrap().reason, reason);
        assert_eq!(
            f.triggers.country.cosmetic_tag,
            CosmeticTagObservation::Tag("SYR_mandate".into())
        );
    }
    f.triggers.scope = Scope::State;
    let ast = parse("drop_cosmetic_tag=yes").unwrap();
    assert_eq!(
        execute(&ast, &mut f).halt.unwrap().reason,
        HaltReason::WrongOrUnknownScope
    );
    f.triggers.scope = Scope::Country;
    let ast=parse("drop_cosmetic_tag=yes if={limit={NOT={has_cosmetic_tag=SYR_mandate}} set_country_flag=observed_no_tag}").unwrap();
    let r = execute(&ast, &mut f);
    assert!(r.complete());
    assert_eq!((r.applied, r.selected_branches), (2, 1));
    assert_eq!(
        f.triggers.country.cosmetic_tag,
        CosmeticTagObservation::NoTag
    );
    assert_eq!(f.triggers.country.tag.as_deref(), Some("SYR"));
    assert_eq!(f.triggers.country.original_tag.as_deref(), Some("SYR"));
    assert!(f.triggers.country.flags["observed_no_tag"]);
    let mut w = RuntimeWorld::default();
    w.countries.insert("SYR".into(), country("SYR"));
    let ast = parse("drop_cosmetic_tag=yes unsupported=yes").unwrap();
    assert!(
        w.execute_batch(&[RuntimeAction::Country("SYR", &ast)])
            .is_err()
    );
    assert_eq!(
        w.countries["SYR"].triggers.country.cosmetic_tag,
        CosmeticTagObservation::Unknown
    );
}

#[test]
fn cosmetic_trigger_and_effect_cannot_be_selected_as_scripted_shadow() {
    let path = Path::new("common/scripted_triggers/fixture.txt");
    let mut c = ScriptedTriggerCatalog::default();
    c.add_text(path, "has_cosmetic_tag={always=yes}").unwrap();
    let call = parse("has_cosmetic_tag=yes").unwrap();
    assert_eq!(
        c.resolve(path, &call[0]).unwrap_err(),
        ResolveError::ReservedName
    );
    let path = Path::new("common/scripted_effects/fixture.txt");
    let mut c = ScriptedEffectCatalog::default();
    c.add_text(path, "drop_cosmetic_tag={set_country_flag=wrong}")
        .unwrap();
    let call = parse("drop_cosmetic_tag=yes").unwrap();
    assert!(
        matches!(c.expand(&call,&BTreeMap::from([("drop_cosmetic_tag".into(),path.to_owned())]),ExpansionLimits::default()),
        Err(hoi4_data_engine::scripted_effects::ExpansionError::ReservedBinding{name}) if name=="drop_cosmetic_tag")
    );
}

#[test]
#[ignore = "requires original HOI4_DIR"]
fn original_levant_monthly_hooks_drop_observed_cosmetic_tag_without_identity_change() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let source = root.join("common/on_actions/13_goe_on_actions.txt");
    let mut c = PulseCatalog::default();
    c.add_text(&source, &std::fs::read_to_string(&source).unwrap())
        .unwrap();
    let scripted = ScriptedEffectCatalog::load_original(&root).unwrap();
    let selected = BTreeMap::from([(
        "FRA_sync_levant_cosmetic_tag_effect".to_owned(),
        PathBuf::from("common/scripted_effects/FRA_scripted_effects.txt"),
    )]);
    for (tag, cosmetic) in [("SYR", "SYR_mandate"), ("LEB", "LEB_mandate")] {
        let matches: Vec<_> = c
            .declarations()
            .iter()
            .enumerate()
            .filter(|(_, d)| d.hook.period == Period::Monthly && d.hook.tag.as_deref() == Some(tag))
            .collect();
        assert_eq!(matches.len(), 1);
        let (id, d) = matches[0];
        assert!(d.verified_shape());
        assert_eq!(d.effect_members.len(), 1);
        let mut w = RuntimeWorld::default();
        let mut f = country(tag);
        f.triggers.country.cosmetic_tag = CosmeticTagObservation::Tag(cosmetic.into());
        f.triggers.country.is_subject = Some(false);
        w.countries.insert(tag.into(), f);
        let sel = Selection {
            declaration: id,
            scope: PulseScope::Country(tag.into()),
            schedule: Schedule::Once(GameHour(0)),
        };
        let mut runner = PulseRunner::new(w, &c, vec![sel]).unwrap();
        runner
            .prepare_scripted_effects(&scripted, &selected, ExpansionLimits::default())
            .unwrap();
        let prepared = runner.prepared_scripted_effect(id, 0).unwrap();
        assert_eq!(prepared.invocations.len(), 1);
        assert_eq!(
            prepared.invocations[0].definition.name,
            "FRA_sync_levant_cosmetic_tag_effect"
        );
        let batch = runner.advance_budgeted(GameHour(0), 1).unwrap();
        assert_eq!(batch.receipts.len(), 1);
        assert_eq!(
            (
                batch.receipts[0].applied,
                batch.receipts[0].selected_branches
            ),
            (1, 2)
        );
        let f = &runner.world().countries[tag];
        assert_eq!(
            f.triggers.country.cosmetic_tag,
            CosmeticTagObservation::NoTag
        );
        assert_eq!(f.triggers.country.tag.as_deref(), Some(tag));
        assert_eq!(f.triggers.country.original_tag.as_deref(), Some(tag));
        assert!(f.variables.is_empty());
        assert!(f.triggers.country.flags.is_empty());
        assert!(runner.world().global_flags.is_empty());
    }
}

#[test]
fn verified_registry_and_literal_setter_are_exact_and_independent() {
    let ast = parse(
        "fixture_cosmetic={color=rgb{1 2 3} color_ui=rgb{1 2 3}} other_cosmetic={color=rgb{4 5 6} alternate_metadata=unknown}",
    )
    .unwrap();
    for (source, selection, expected) in [
        (
            "fixture_cosmetic={color=rgb{1 2 3}} fixture_cosmetic={color=rgb{4 5 6}}",
            vec!["fixture_cosmetic"],
            RegistryError::DuplicateDefinition,
        ),
        (
            "fixture_cosmetic=yes",
            vec!["fixture_cosmetic"],
            RegistryError::InvalidDefinition,
        ),
        (
            "fixture_cosmetic={}",
            vec!["fixture_cosmetic"],
            RegistryError::InvalidDefinition,
        ),
        (
            "outer={ fixture_cosmetic={color=rgb{1 2 3}} }",
            vec!["fixture_cosmetic"],
            RegistryError::MissingDefinition,
        ),
        (
            "fixture_cosmetic={color=rgb{1 2 3}}",
            vec!["fixture_cosmetic", "fixture_cosmetic"],
            RegistryError::DuplicateSelection,
        ),
        (
            "ROOT={color=rgb{1 2 3}}",
            vec!["ROOT"],
            RegistryError::InvalidIdentifier,
        ),
        (
            "fixture_cosmetic={color=rgb{1 2 3}}",
            vec!["ROOT.tag"],
            RegistryError::InvalidIdentifier,
        ),
    ] {
        assert_eq!(
            VerifiedCosmeticTags::from_direct_definitions(&parse(source).unwrap(), &selection)
                .unwrap_err(),
            expected,
            "{source}"
        );
    }
    assert_eq!(
        VerifiedCosmeticTags::from_direct_definitions(&ast, &["other_cosmetic"]).unwrap_err(),
        RegistryError::InvalidDefinition
    );
    for text in [
        "fixture_cosmetic={color=rgb{1 2 256}}",
        "fixture_cosmetic={color=rgb{1 2}}",
        "fixture_cosmetic={color=rgb{1 2 3} color=rgb{4 5 6}}",
    ] {
        assert_eq!(
            VerifiedCosmeticTags::from_direct_definitions(
                &parse(text).unwrap(),
                &["fixture_cosmetic"]
            )
            .unwrap_err(),
            RegistryError::InvalidDefinition
        );
    }
    let mut f = country("SYR");
    f.verified_cosmetic_tags =
        VerifiedCosmeticTags::from_direct_definitions(&ast, &["fixture_cosmetic"]).unwrap();
    for (text, reason) in [
        (
            "set_cosmetic_tag=other_cosmetic",
            HaltReason::UnverifiedCosmeticTag,
        ),
        ("set_cosmetic_tag=ROOT", HaltReason::InvalidShape),
        ("set_cosmetic_tag=var:name", HaltReason::InvalidShape),
        ("set_cosmetic_tag=ROOT.tag", HaltReason::InvalidShape),
        (
            "set_cosmetic_tag={tag=fixture_cosmetic}",
            HaltReason::InvalidShape,
        ),
        (
            "set_cosmetic_tag>fixture_cosmetic",
            HaltReason::InvalidShape,
        ),
    ] {
        let a = parse(text).unwrap();
        let r = execute(&a, &mut f);
        assert_eq!(r.halt.unwrap().reason, reason, "{text}");
        assert_eq!(
            f.triggers.country.cosmetic_tag,
            CosmeticTagObservation::Unknown
        );
    }
    let call=parse("set_cosmetic_tag=fixture_cosmetic if={limit={has_cosmetic_tag=fixture_cosmetic} set_country_flag=done}").unwrap();
    f.triggers.scope = Scope::State;
    assert_eq!(
        execute(&call, &mut f).halt.unwrap().reason,
        HaltReason::WrongOrUnknownScope
    );
    f.triggers.scope = Scope::Country;
    let r = execute(&call, &mut f);
    assert!(r.complete(), "{r:?}");
    assert_eq!(r.applied, 2);
    assert_eq!(
        f.triggers.country.cosmetic_tag,
        CosmeticTagObservation::Tag("fixture_cosmetic".into())
    );
    assert_eq!(f.triggers.country.tag.as_deref(), Some("SYR"));
    assert_eq!(f.triggers.country.original_tag.as_deref(), Some("SYR"));
    assert!(f.triggers.country.flags["done"]);
    let path = Path::new("common/scripted_effects/fixture.txt");
    let mut c = ScriptedEffectCatalog::default();
    c.add_text(path, "set_cosmetic_tag={set_country_flag=wrong}")
        .unwrap();
    let call = parse("set_cosmetic_tag=yes").unwrap();
    assert!(
        matches!(c.expand(&call,&BTreeMap::from([("set_cosmetic_tag".into(),path.to_owned())]),ExpansionLimits::default()),Err(hoi4_data_engine::scripted_effects::ExpansionError::ReservedBinding{name}) if name=="set_cosmetic_tag")
    );
}

#[test]
#[ignore = "requires original HOI4_DIR"]
fn original_persian_focus_projects_verified_cosmetic_observation_and_stability_atomically() {
    use hoi4_data_engine::{
        events::Catalog,
        focus_rules::{FocusCompletionError, project_confirmed_world_focus_completion},
    };
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").unwrap());
    let c = Catalog::load(&root).unwrap();
    let source = std::fs::read_to_string(root.join("common/countries/cosmetic.txt")).unwrap();
    let registry = parse(&source).unwrap();
    let verified =
        VerifiedCosmeticTags::from_direct_definitions(&registry, &["PER_persian_empire"]).unwrap();
    let id = "PER_third_persian_empire";
    for (stability, use_registry, reason) in [
        (Some(0.5), false, Some(HaltReason::UnverifiedCosmeticTag)),
        (None, true, Some(HaltReason::MissingCountryRatio)),
        (Some(0.5), true, None),
    ] {
        let mut f = country("PER");
        f.triggers.country.government = Some("neutrality".into());
        f.triggers
            .country
            .completed_focuses
            .insert(id.into(), false);
        f.triggers
            .country
            .completed_focuses
            .insert("PER_his_fathers_footsteps".into(), true);
        f.triggers.country.stability = stability;
        if use_registry {
            f.verified_cosmetic_tags = verified.clone();
        }
        let mut w = RuntimeWorld::default();
        w.countries.insert("PER".into(), f);
        let result = project_confirmed_world_focus_completion(&c, "PER", id, True, &mut w);
        let f = &w.countries["PER"];
        if let Some(reason) = reason {
            assert!(
                matches!(result,Err(FocusCompletionError::RewardHalt{reason:r,..}) if r==reason),
                "{result:?}"
            );
            assert_eq!(
                f.triggers.country.cosmetic_tag,
                CosmeticTagObservation::Unknown
            );
            assert_eq!(f.triggers.country.stability, stability);
            assert!(!f.triggers.country.completed_focuses[id]);
        } else {
            assert_eq!(result.unwrap().applied, 2);
            assert_eq!(
                f.triggers.country.cosmetic_tag,
                CosmeticTagObservation::Tag("PER_persian_empire".into())
            );
            assert_eq!(f.triggers.country.stability, Some(0.55));
            assert!(f.triggers.country.completed_focuses[id]);
        }
        assert_eq!(f.triggers.country.tag.as_deref(), Some("PER"));
        assert_eq!(f.triggers.country.original_tag.as_deref(), Some("PER"));
    }
}
