use hoi4_data_engine::{
    production::{
        Catalog, CreditProgressError, Kind, LineCredit, ProductionBook, ProductionBookError,
        ProductionKey, ProgressCostBasis, ResearchLineCost, ResearchLineError,
    },
    tech_rules::{
        ResearchCompletionConfirmation, ResearchEquipmentProjectionError, TechnologyCatalog,
    },
    triggers::{CountryFacts, Scope, TriggerFacts},
};
use std::collections::BTreeMap;

fn mixed(technologies: &str, equipment: &str) -> Catalog {
    let mut tech = Catalog::from_text(
        Kind::Technology,
        "common/technologies/fixture.txt",
        technologies,
    );
    let mut eq = Catalog::from_text(
        Kind::Equipment,
        "common/units/equipment/fixture.txt",
        equipment,
    );
    let offset = tech.files.len();
    for definition in &mut eq.definitions {
        definition.file += offset;
    }
    tech.files.append(&mut eq.files);
    tech.definitions.append(&mut eq.definitions);
    tech.errors.append(&mut eq.errors);
    tech.attempted += eq.attempted;
    tech
}
fn key(country: &str, equipment: &str) -> ProductionKey {
    ProductionKey {
        country: country.into(),
        equipment: equipment.into(),
    }
}
fn facts(tech: &str, status: Option<bool>) -> TriggerFacts {
    let mut technologies = BTreeMap::new();
    if let Some(status) = status {
        technologies.insert(tech.to_owned(), status);
    }
    TriggerFacts {
        scope: Scope::Country,
        country: CountryFacts {
            tag: Some("AAA".into()),
            technologies,
            ..Default::default()
        },
        ..Default::default()
    }
}
fn catalog() -> Catalog {
    mixed(
        "technologies={done={enable_equipments={variant}} observed={enable_equipments={no_cost}} archetype_only={enable_equipments={base}}}",
        "equipments={base={is_archetype=yes} variant={archetype=base build_cost_ic=1.25} other={archetype=base build_cost_ic=1.25} no_cost={archetype=base}}",
    )
}

#[test]
fn exact_researched_variant_registration_retains_source_evidence_and_stock_is_not_inferred() {
    let catalog = catalog();
    let f = facts("done", Some(true));
    let mut book = ProductionBook::new(0);
    let k = key("AAA", "variant");
    book.add_line_from_researched_declaration(
        "line",
        k.clone(),
        &catalog,
        "done",
        &f,
        ResearchLineCost::CatalogRaw,
    )
    .unwrap();
    let evidence = book.line_research_declaration("line").unwrap().clone();
    assert_eq!(evidence.country, "AAA");
    assert_eq!(evidence.technology, "done");
    assert_eq!(
        evidence.technology_source,
        "common/technologies/fixture.txt"
    );
    assert_eq!(evidence.equipment, "variant");
    assert_eq!(
        evidence.equipment_source,
        "common/units/equipment/fixture.txt"
    );
    assert_eq!(evidence.archetype, "base");
    assert_eq!(
        evidence.archetype_source,
        "common/units/equipment/fixture.txt"
    );
    assert_eq!(book.stock_count(&k), None);
    let before = book.clone();
    assert!(matches!(
        book.apply_slice(
            1,
            &[LineCredit {
                line: "line",
                credit_milli: 3000
            }]
        ),
        Err(ProductionBookError::MissingStock { .. })
    ));
    assert_eq!(book, before);
    book.observe_initial_stock(k.clone(), 0).unwrap();
    book.apply_slice(
        1,
        &[LineCredit {
            line: "line",
            credit_milli: 3000,
        }],
    )
    .unwrap();
    assert_eq!(book.stock_count(&k), Some(2));
    assert_eq!(book.line("line").unwrap().residual_milli(), 500);
    assert_eq!(book.line_research_declaration("line"), Some(&evidence));
    assert!(
        matches!(book.line("line").unwrap().cost_basis(),ProgressCostBasis::CatalogRawEquipment{id,..} if id=="variant")
    );
}

#[test]
fn unknown_unresearched_or_non_declared_equipment_and_wrong_country_cannot_register() {
    let catalog = catalog();
    let mut book = ProductionBook::new(0);
    let before = book.clone();
    for status in [None, Some(false)] {
        assert!(matches!(
            book.add_line_from_researched_declaration(
                "line",
                key("AAA", "variant"),
                &catalog,
                "done",
                &facts("done", status),
                ResearchLineCost::CatalogRaw
            ),
            Err(ResearchLineError::Projection(
                ResearchEquipmentProjectionError::NotResearched
                    | ResearchEquipmentProjectionError::ResearchStatusUnknown
            ))
        ));
    }
    let f = facts("done", Some(true));
    assert!(matches!(
        book.add_line_from_researched_declaration(
            "line",
            key("AAA", "other"),
            &catalog,
            "done",
            &f,
            ResearchLineCost::CatalogRaw
        ),
        Err(ResearchLineError::NotDirectlyDeclared { .. })
    ));
    assert!(matches!(
        book.add_line_from_researched_declaration(
            "line",
            key("BBB", "variant"),
            &catalog,
            "done",
            &f,
            ResearchLineCost::CatalogRaw
        ),
        Err(ResearchLineError::Projection(
            ResearchEquipmentProjectionError::CountryScopeMismatch { .. }
        ))
    ));
    assert!(matches!(
        book.add_line_from_researched_declaration(
            "line",
            key("AAA", "base"),
            &catalog,
            "archetype_only",
            &facts("archetype_only", Some(true)),
            ResearchLineCost::CallerObservedEffective { unit_cost_milli: 1 }
        ),
        Err(ResearchLineError::VariantIdentity(_))
    ));
    assert_eq!(book, before);
}

#[test]
fn observed_cost_does_not_require_raw_cost_but_preserves_registration_evidence() {
    let catalog = catalog();
    let mut book = ProductionBook::new(0);
    let k = key("AAA", "no_cost");
    let f = facts("observed", Some(true));
    let before = book.clone();
    assert!(matches!(
        book.add_line_from_researched_declaration(
            "line",
            k.clone(),
            &catalog,
            "observed",
            &f,
            ResearchLineCost::CatalogRaw
        ),
        Err(ResearchLineError::Cost(
            CreditProgressError::UnavailableDeclaredCost
        ))
    ));
    assert!(matches!(
        book.add_line_from_researched_declaration(
            "line",
            k.clone(),
            &catalog,
            "observed",
            &f,
            ResearchLineCost::CallerObservedEffective { unit_cost_milli: 0 }
        ),
        Err(ResearchLineError::Cost(CreditProgressError::ZeroCost))
    ));
    assert_eq!(book, before);
    book.add_line_from_researched_declaration(
        "line",
        k.clone(),
        &catalog,
        "observed",
        &f,
        ResearchLineCost::CallerObservedEffective {
            unit_cost_milli: 1000,
        },
    )
    .unwrap();
    assert_eq!(book.stock_count(&k), None);
    assert_eq!(
        book.line_research_declaration("line").unwrap().equipment,
        "no_cost"
    );
    assert!(matches!(
        book.line("line").unwrap().cost_basis(),
        ProgressCostBasis::CallerObservedEffective
    ));
    let before = book.clone();
    assert!(matches!(
        book.add_line_from_researched_declaration(
            "line",
            k,
            &catalog,
            "observed",
            &f,
            ResearchLineCost::CallerObservedEffective { unit_cost_milli: 1 }
        ),
        Err(ResearchLineError::Line(
            ProductionBookError::DuplicateLine { .. }
        ))
    ));
    assert_eq!(book, before);
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_infantry_weapons1_line_exact_token_and_explicit_synthetic_ic() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let catalog = Catalog::load(&root).unwrap();
    let research = TechnologyCatalog::from_catalog(&catalog);
    let mut f = facts("infantry_weapons1", Some(false));
    f.country
        .technologies
        .insert("infantry_weapons".into(), true);
    let mut book = ProductionBook::new(0);
    let exact = key("AAA", "infantry_equipment_1");
    let other = key("AAA", "infantry_equipment_0");
    assert!(matches!(
        book.add_line_from_researched_declaration(
            "line",
            exact.clone(),
            &catalog,
            "infantry_weapons1",
            &f,
            ResearchLineCost::CatalogRaw
        ),
        Err(ResearchLineError::Projection(
            ResearchEquipmentProjectionError::NotResearched
        ))
    ));
    research
        .complete_observed_research(
            "AAA",
            "infantry_weapons1",
            &mut f,
            ResearchCompletionConfirmation {
                time_completed: true,
                slot_confirmed: true,
                tree_selection_confirmed: true,
                bind_root_to_selected_country: false,
            },
        )
        .unwrap();
    assert!(matches!(
        book.add_line_from_researched_declaration(
            "wrong",
            other.clone(),
            &catalog,
            "infantry_weapons1",
            &f,
            ResearchLineCost::CatalogRaw
        ),
        Err(ResearchLineError::NotDirectlyDeclared { .. })
    ));
    book.add_line_from_researched_declaration(
        "line",
        exact.clone(),
        &catalog,
        "infantry_weapons1",
        &f,
        ResearchLineCost::CatalogRaw,
    )
    .unwrap();
    let evidence = book.line_research_declaration("line").unwrap();
    assert_eq!(evidence.technology, "infantry_weapons1");
    assert_eq!(evidence.equipment, "infantry_equipment_1");
    assert_eq!(evidence.archetype, "infantry_equipment");
    assert_eq!(book.line("line").unwrap().unit_cost_milli(), 500);
    assert_eq!(book.stock_count(&exact), None);
    book.observe_initial_stock(exact.clone(), 0).unwrap();
    book.observe_initial_stock(other.clone(), 4).unwrap();
    book.apply_slice(
        1,
        &[LineCredit {
            line: "line",
            credit_milli: 1250,
        }],
    )
    .unwrap();
    assert_eq!(book.stock_count(&exact), Some(2));
    assert_eq!(book.stock_count(&other), Some(4));
    assert_eq!(book.line("line").unwrap().residual_milli(), 250);
    assert_eq!(
        book.line_research_declaration("line").unwrap().technology,
        "infantry_weapons1"
    );
}
