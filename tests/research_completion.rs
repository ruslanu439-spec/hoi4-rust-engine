use hoi4_data_engine::{
    production::{Catalog, Kind},
    script::parse,
    tech_rules::{ResearchCompletionConfirmation, ResearchCompletionError, TechnologyCatalog},
    triggers::{CountryFacts, Scope, TriggerFacts, Truth, evaluate},
};
use std::collections::BTreeMap;

fn catalog() -> TechnologyCatalog {
    TechnologyCatalog::from_catalog(&Catalog::from_text(
        Kind::Technology,
        "common/technologies/fixture.txt",
        "technologies={prior={path={leads_to_tech=target research_cost_coeff=1}} prerequisite={} lock={} target={dependencies={prerequisite=1} XOR={lock} allow={has_country_flag=permit} allow_branch={ROOT={has_country_flag=branch}}}}",
    ))
}
fn facts() -> TriggerFacts {
    TriggerFacts {
        scope: Scope::Country,
        country: CountryFacts {
            tag: Some("AAA".into()),
            manpower: Some(99),
            stability: Some(0.5),
            technologies: BTreeMap::from([
                ("prior".into(), true),
                ("prerequisite".into(), true),
                ("lock".into(), false),
                ("target".into(), false),
                ("unrelated".into(), false),
            ]),
            flags: BTreeMap::from([("permit".into(), true), ("branch".into(), true)]),
            ..Default::default()
        },
        ..Default::default()
    }
}
fn confirmed() -> ResearchCompletionConfirmation {
    ResearchCompletionConfirmation {
        time_completed: true,
        slot_confirmed: true,
        tree_selection_confirmed: true,
        bind_root_to_selected_country: true,
    }
}

#[test]
fn explicit_confirmed_completion_mutates_only_existing_canonical_membership() {
    let catalog = catalog();
    let mut selected = facts();
    let mut expected = selected.clone();
    *expected.country.technologies.get_mut("target").unwrap() = true;
    let receipt = catalog
        .complete_observed_research("AAA", "target", &mut selected, confirmed())
        .unwrap();
    assert_eq!(receipt.country, "AAA");
    assert_eq!(receipt.technology, "target");
    assert_eq!(receipt.source, "common/technologies/fixture.txt");
    assert_eq!(receipt.prerequisites, Truth::True);
    assert_eq!(receipt.allow, Truth::True);
    assert_eq!(receipt.allow_branch, Truth::True);
    assert_eq!(format!("{selected:?}"), format!("{expected:?}"));
    assert_eq!(
        evaluate(&parse("has_tech=target").unwrap(), &selected),
        Truth::True
    );
    assert_eq!(
        evaluate(&parse("has_tech=missing").unwrap(), &selected),
        Truth::Unknown
    );
    let before = format!("{selected:?}");
    assert!(matches!(
        catalog.complete_observed_research("AAA", "target", &mut selected, confirmed()),
        Err(ResearchCompletionError::AlreadyResearched)
    ));
    assert_eq!(format!("{selected:?}"), before);
}

#[test]
fn unknown_false_unconfirmed_and_foreign_scope_reject_without_mutation() {
    let catalog = catalog();
    let mut f = facts();
    let before = format!("{f:?}");
    let mut incomplete = confirmed();
    incomplete.slot_confirmed = false;
    assert!(matches!(
        catalog.complete_observed_research("AAA", "target", &mut f, incomplete),
        Err(ResearchCompletionError::UnconfirmedConditions { .. })
    ));
    assert!(matches!(
        catalog.complete_observed_research("BBB", "target", &mut f, confirmed()),
        Err(ResearchCompletionError::CountryScopeMismatch { .. })
    ));
    assert!(matches!(
        catalog.complete_observed_research("aaa", "target", &mut f, confirmed()),
        Err(ResearchCompletionError::InvalidCountry { .. })
    ));
    assert!(matches!(
        catalog.complete_observed_research("AAA", "missing", &mut f, confirmed()),
        Err(ResearchCompletionError::UnknownTechnology { .. })
    ));
    assert_eq!(format!("{f:?}"), before);

    let mut variants = Vec::new();
    let mut unknown = facts();
    unknown.country.technologies.remove("target");
    variants.push((unknown, ResearchCompletionError::ResearchStatusUnknown));
    let mut predecessor = facts();
    predecessor.country.technologies.remove("prior");
    variants.push((
        predecessor,
        ResearchCompletionError::Blocked {
            prerequisites: Truth::Unknown,
            allow: Truth::True,
            allow_branch: Truth::True,
        },
    ));
    let mut dependency = facts();
    dependency
        .country
        .technologies
        .insert("prerequisite".into(), false);
    variants.push((
        dependency,
        ResearchCompletionError::Blocked {
            prerequisites: Truth::False,
            allow: Truth::True,
            allow_branch: Truth::True,
        },
    ));
    let mut excluded = facts();
    excluded.country.technologies.insert("lock".into(), true);
    variants.push((
        excluded,
        ResearchCompletionError::Blocked {
            prerequisites: Truth::False,
            allow: Truth::True,
            allow_branch: Truth::True,
        },
    ));
    let mut gate = facts();
    gate.country.flags.insert("permit".into(), false);
    variants.push((
        gate,
        ResearchCompletionError::Blocked {
            prerequisites: Truth::True,
            allow: Truth::False,
            allow_branch: Truth::True,
        },
    ));
    for (mut f, error) in variants {
        let before = format!("{f:?}");
        assert_eq!(
            catalog.complete_observed_research("AAA", "target", &mut f, confirmed()),
            Err(error)
        );
        assert_eq!(format!("{f:?}"), before);
    }

    let mut unbound = confirmed();
    unbound.bind_root_to_selected_country = false;
    let mut f = facts();
    let before = format!("{f:?}");
    assert!(matches!(
        catalog.complete_observed_research("AAA", "target", &mut f, unbound),
        Err(ResearchCompletionError::Blocked {
            allow_branch: Truth::Unknown,
            ..
        })
    ));
    assert_eq!(format!("{f:?}"), before);
    f.scope = Scope::State;
    let before = format!("{f:?}");
    assert!(matches!(
        catalog.complete_observed_research("AAA", "target", &mut f, confirmed()),
        Err(ResearchCompletionError::CountryScopeMismatch { .. })
    ));
    assert_eq!(format!("{f:?}"), before);
}

#[test]
fn incomplete_or_duplicate_source_is_not_treated_as_unique_completion() {
    let mut f = facts();
    let before = format!("{f:?}");
    let duplicate = TechnologyCatalog::from_catalog(&Catalog::from_text(
        Kind::Technology,
        "common/technologies/duplicate.txt",
        "technologies={target={} target={}}",
    ));
    assert!(matches!(
        duplicate.complete_observed_research("AAA", "target", &mut f, confirmed()),
        Err(ResearchCompletionError::AmbiguousTechnology { count: 2, .. })
    ));
    let broken = TechnologyCatalog::from_catalog(&Catalog::from_text(
        Kind::Technology,
        "common/technologies/broken.txt",
        "technologies={target={",
    ));
    assert!(matches!(
        broken.complete_observed_research("AAA", "target", &mut f, confirmed()),
        Err(ResearchCompletionError::IncompleteCatalog { .. })
    ));
    assert_eq!(format!("{f:?}"), before);
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_construction2_literal_prerequisite_and_explicit_completion_observation() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let catalog = TechnologyCatalog::from_catalog(&Catalog::load(&root).unwrap());
    assert!(catalog.diagnostics.is_empty());
    let technology = catalog.find("construction2").unwrap();
    assert!(technology.source.ends_with("industry.txt"));
    let mut f = TriggerFacts {
        scope: Scope::Country,
        country: CountryFacts {
            tag: Some("AAA".into()),
            technologies: BTreeMap::from([
                ("construction1".into(), true),
                ("construction2".into(), false),
            ]),
            ..Default::default()
        },
        ..Default::default()
    };
    let query = catalog.query("construction2", &f).unwrap();
    assert_eq!(query.inbound, vec![("construction1".into(), Truth::True)]);
    assert!(query.dependency_facts.is_empty() && query.exclusion_facts.is_empty());
    assert_eq!(
        (
            query.researched,
            query.prerequisites,
            query.allow,
            query.allow_branch
        ),
        (Truth::False, Truth::True, Truth::True, Truth::True)
    );
    // This is an explicitly caller-confirmed synthetic observation, not an
    // assertion that an original country's actual research elapsed.
    catalog
        .complete_observed_research("AAA", "construction2", &mut f, confirmed())
        .unwrap();
    assert_eq!(
        evaluate(&parse("has_tech=construction2").unwrap(), &f),
        Truth::True
    );
    assert_eq!(
        evaluate(&parse("has_tech=construction3").unwrap(), &f),
        Truth::Unknown
    );
    assert_eq!(f.country.technologies.len(), 2);
}
