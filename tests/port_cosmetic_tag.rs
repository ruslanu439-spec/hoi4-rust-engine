use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts, execute},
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
        ("set_cosmetic_tag=SYR_vichy", HaltReason::UnsupportedEffect),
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
