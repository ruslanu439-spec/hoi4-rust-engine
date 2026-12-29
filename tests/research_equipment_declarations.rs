use hoi4_data_engine::{
    production::{Catalog, Kind},
    tech_rules::{
        DirectEquipmentResolution, ResearchCompletionConfirmation,
        ResearchEquipmentProjectionError, TechnologyCatalog,
        project_researched_equipment_declarations,
    },
    triggers::{CountryFacts, Scope, TriggerFacts},
    units::declared_equipment_archetype,
};
use std::collections::BTreeMap;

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

#[test]
fn direct_literal_tokens_keep_raw_provenance_and_independent_definition_resolution() {
    let catalog = mixed(
        "technologies={done={enable_equipments={item_1 missing ambiguous}} absent={if={limit={always=yes} enable_equipments={other}}} empty={enable_equipments={}}}",
        "equipments={item_1={archetype=base} ambiguous={build_cost_ic=1} ambiguous={build_cost_ic=2}}",
    );
    let f = facts("done", Some(true));
    let before = format!("{f:?}");
    let projection =
        project_researched_equipment_declarations(&catalog, "AAA", "done", &f).unwrap();
    assert_eq!(projection.country, "AAA");
    assert_eq!(projection.technology.id, "done");
    assert_eq!(
        projection.technology_source,
        "common/technologies/fixture.txt"
    );
    let entries = projection.direct_items.as_ref().unwrap();
    assert_eq!(entries.len(), 3);
    assert_eq!(
        entries.iter().map(|item| item.token).collect::<Vec<_>>(),
        vec!["item_1", "missing", "ambiguous"]
    );
    assert_eq!(
        entries[0].raw_path,
        [
            projection.technology.outer,
            projection.technology.inner,
            0,
            0
        ]
    );
    assert_eq!(
        entries[2].raw_path,
        [
            projection.technology.outer,
            projection.technology.inner,
            0,
            2
        ]
    );
    assert!(
        matches!(&entries[0].equipment,DirectEquipmentResolution::Exact{definition,source_path} if definition.id=="item_1" && *source_path=="common/units/equipment/fixture.txt")
    );
    assert!(matches!(
        entries[1].equipment,
        DirectEquipmentResolution::MissingDefinition
    ));
    assert!(matches!(
        entries[2].equipment,
        DirectEquipmentResolution::AmbiguousDefinition { count: 2 }
    ));
    assert_eq!(format!("{f:?}"), before);

    let f = facts("absent", Some(true));
    let absent = project_researched_equipment_declarations(&catalog, "AAA", "absent", &f).unwrap();
    assert!(absent.direct_items.is_none());
    let f = facts("empty", Some(true));
    let empty = project_researched_equipment_declarations(&catalog, "AAA", "empty", &f).unwrap();
    assert!(empty.direct_items.unwrap().is_empty());
}

#[test]
fn only_exact_known_researched_membership_and_country_are_accepted() {
    let catalog = mixed(
        "technologies={done={enable_equipments={item}}}",
        "equipments={item={}}",
    );
    assert!(matches!(
        project_researched_equipment_declarations(
            &catalog,
            "AAA",
            "done",
            &facts("done", Some(false))
        ),
        Err(ResearchEquipmentProjectionError::NotResearched)
    ));
    assert!(matches!(
        project_researched_equipment_declarations(&catalog, "AAA", "done", &facts("done", None)),
        Err(ResearchEquipmentProjectionError::ResearchStatusUnknown)
    ));
    let mut f = facts("done", Some(true));
    let before = format!("{f:?}");
    assert!(matches!(
        project_researched_equipment_declarations(&catalog, "BBB", "done", &f),
        Err(ResearchEquipmentProjectionError::CountryScopeMismatch { .. })
    ));
    assert!(matches!(
        project_researched_equipment_declarations(&catalog, "aaa", "done", &f),
        Err(ResearchEquipmentProjectionError::InvalidCountry { .. })
    ));
    assert!(matches!(
        project_researched_equipment_declarations(&catalog, "AAA", "Done", &f),
        Err(ResearchEquipmentProjectionError::UnknownTechnology { .. })
    ));
    assert_eq!(format!("{f:?}"), before);
    f.scope = Scope::State;
    assert!(matches!(
        project_researched_equipment_declarations(&catalog, "AAA", "done", &f),
        Err(ResearchEquipmentProjectionError::CountryScopeMismatch { .. })
    ));
}

#[test]
fn malformed_or_duplicate_direct_declarations_never_get_guessed() {
    for body in [
        "enable_equipments=item",
        "enable_equipments>{item}",
        "enable_equipments={item other=1}",
        "enable_equipments={@dynamic}",
        "enable_equipments={item item}",
        "enable_equipments={item} enable_equipments={other}",
        "enable_equipments { item }",
    ] {
        let catalog = mixed(
            &format!("technologies={{done={{{body}}}}}"),
            "equipments={item={} other={}}",
        );
        assert!(
            project_researched_equipment_declarations(
                &catalog,
                "AAA",
                "done",
                &facts("done", Some(true))
            )
            .is_err(),
            "accepted {body}"
        );
    }
    let duplicate = mixed(
        "technologies={done={enable_equipments={item}} done={enable_equipments={item}}}",
        "equipments={item={}}",
    );
    assert!(matches!(
        project_researched_equipment_declarations(
            &duplicate,
            "AAA",
            "done",
            &facts("done", Some(true))
        ),
        Err(ResearchEquipmentProjectionError::AmbiguousTechnology { count: 2, .. })
    ));
    let broken = mixed("technologies={done={", "equipments={item={}}");
    assert!(matches!(
        project_researched_equipment_declarations(
            &broken,
            "AAA",
            "done",
            &facts("done", Some(true))
        ),
        Err(ResearchEquipmentProjectionError::IncompleteCatalog { .. })
    ));
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_confirmed_research_exposes_only_direct_equipment_literal_and_exact_mapping_provenance()
{
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let catalog = Catalog::load(&root).unwrap();
    let research = TechnologyCatalog::from_catalog(&catalog);
    let mut f = facts("infantry_weapons1", Some(false));
    f.country
        .technologies
        .insert("infantry_weapons".into(), true);
    assert!(matches!(
        project_researched_equipment_declarations(&catalog, "AAA", "infantry_weapons1", &f),
        Err(ResearchEquipmentProjectionError::NotResearched)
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
    let before = format!("{f:?}");
    let projected =
        project_researched_equipment_declarations(&catalog, "AAA", "infantry_weapons1", &f)
            .unwrap();
    let items = projected.direct_items.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].token, "infantry_equipment_1");
    assert!(projected.technology_source.ends_with("infantry.txt"));
    let DirectEquipmentResolution::Exact {
        definition,
        source_path,
    } = items[0].equipment
    else {
        panic!("original item not resolved")
    };
    assert_eq!(definition.id, "infantry_equipment_1");
    assert_eq!(definition.kind, Kind::Equipment);
    assert!(source_path.ends_with("infantry.txt"));
    let relation = declared_equipment_archetype(&catalog, "infantry_equipment_1").unwrap();
    assert_eq!(relation.variant.id, "infantry_equipment_1");
    assert_eq!(relation.archetype.id, "infantry_equipment");
    assert_eq!(format!("{f:?}"), before);
    assert_eq!(f.country.technologies.len(), 2);
}
