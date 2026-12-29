#![allow(unused_imports)]
#![allow(dead_code)]
use hoi4_data_engine::modifiers;
use hoi4_data_engine::script;

use modifiers::{ModifierIndex, SourceKind, ValueKind};
use std::path::Path;

#[test]
fn exact_atoms_and_conditions_stay_distinct() {
    let mut index = ModifierIndex::new(
        "## Modifiers for scope state\n* [local_org](#local_org)\n## local_org\n* Number with 2 decimal places\n* **Categories**: state\n",
    );
    index.index_text(SourceKind::Dynamic, Path::new("common/dynamic_modifiers/fixture.txt"), "owner_only={enable={ROOT={is_major=yes}} icon=GFX_none local_org=-0.050 local_org=var_strength improvement={factor=42}}").unwrap();
    let source = index
        .sources_named(SourceKind::Dynamic, "owner_only")
        .next()
        .unwrap();
    assert_eq!(source.assignments.len(), 3);
    assert_eq!(source.assignments[0].number.as_deref(), Some("-0.050"));
    assert_eq!(source.assignments[1].number, None);
    assert_eq!(source.assignments[2].number, None);
    assert!(
        matches!(source.assignment_entry(&source.assignments[1]), Some(script::Entry::Assign { value: script::Value::Atom(v), .. }) if v=="var_strength")
    );
    assert!(
        matches!(source.fields.first(), Some(script::Entry::Assign { key, .. }) if key=="enable")
    );
    assert_eq!(
        index.metadata_for("local_org").next().unwrap().format,
        Some(ValueKind::Number {
            display_decimals: 2
        })
    );
    assert_eq!(index.diagnostics.len(), 1);
}

#[test]
fn templates_expand_only_shipped_types_and_duplicates_are_not_overwritten() {
    let mut index = ModifierIndex::new(
        r#"
## Modifiers for scope state
* [local_org](#local_org)
## local_org
* Boolean
* **Categories**: state
## <span id="synthetic_"></span>synthetic_<Resource>
* Number with 1 decimal places
* **Categories**: state
* **Modified types**: oil, steel
## <span id="synthetic_"></span>synthetic_<Resource>
* Number with 2 decimal places
* **Categories**: state
* **Modified types**: steel, tungsten
"#,
    );
    assert_eq!(index.metadata.concrete_name_count(), 4);
    assert!(index.metadata.scope_memberships["local_org"].contains("state"));
    assert_eq!(index.metadata_for("synthetic_unlisted").count(), 0);
    assert_eq!(index.metadata_for("synthetic_steel").count(), 2);
    assert!(
        matches!(&index.diagnostics[0], modifiers::Diagnostic::MetadataConflict { name, .. } if name == "synthetic_steel")
    );
    for (path, text) in [
        ("one.txt", "same={local_org=1}"),
        ("two.txt", "same={local_org=2}"),
    ] {
        index
            .index_text(SourceKind::Static, Path::new(path), text)
            .unwrap();
    }
    let observed: Vec<_> = index
        .sources_named(SourceKind::Static, "same")
        .map(|s| s.assignments[0].number.as_deref())
        .collect();
    assert_eq!(observed, [Some("1"), Some("2")]);
    assert!(
        matches!(&index.diagnostics[1], modifiers::Diagnostic::DuplicateSource { first, repeated } if first.file.ends_with("one.txt") && repeated.file.ends_with("two.txt"))
    );
}

#[test]
fn nested_modifiers_are_indexed_only_in_explicit_source_roles() {
    let mut index = ModifierIndex::new("## local_org\n* Boolean\n");
    let file = Path::new("one.txt");
    index
        .index_text(
            SourceKind::ScriptedDefinition,
            file,
            "custom_stat={precision=2 category=army category=state}",
        )
        .unwrap();
    let d = index
        .custom_definitions_for("leader_modifier@custom_stat")
        .next()
        .unwrap();
    assert_eq!(d.fields.len(), 3);
    assert!(d.assignments.is_empty());
    index.index_text(SourceKind::Idea, file, "ideas={country={fixture={allowed={local_org=8} removal_cost=65 modifier={local_org=+0.5120 hidden_modifier={local_org=-.02}} targeted_modifier={tag=SOV local_org=var:x} targeted_modifier={tag=GER local_org>1}}}}").unwrap();
    let source = index
        .sources_named(SourceKind::Idea, "fixture")
        .next()
        .unwrap();
    assert_eq!(source.location.ancestors, ["ideas", "country"]);
    assert_eq!(
        source
            .assignments
            .iter()
            .filter_map(|a| a.number.as_deref())
            .collect::<Vec<_>>(),
        ["+0.5120", "-.02"]
    );
    assert_eq!(source.assignments.len(), 4);
    assert!(
        matches!(source.assignment_entry(&source.assignments[3]), Some(script::Entry::Assign { op, .. }) if op == ">")
    );
    assert!(index.diagnostics.is_empty());
    index
        .index_text(
            SourceKind::CountryLeaderTrait,
            file,
            "leader_traits={fixture={cost=10 local_org=1 modifier={local_org=var:x}}}",
        )
        .unwrap();
    let source = index
        .sources_named(SourceKind::CountryLeaderTrait, "fixture")
        .next()
        .unwrap();
    assert_eq!(source.assignments.len(), 2);
    assert_eq!(source.assignments[0].key, "local_org");
    assert_eq!(source.assignments[1].number, None);
}

#[test]
#[ignore = "requires the locally installed original game"]
fn installed_original_modifier_regressions() {
    let root = std::env::var_os("HOI4_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(
                r"C:\Program Files (x86)\Steam\steamapps\common\Hearts of Iron IV",
            )
        });
    let index = ModifierIndex::load_original(&root).unwrap();
    println!(
        "{} sections, {} distinct concrete keys, {} scopes, {} files",
        index.metadata.sections.len(),
        index.metadata.concrete_name_count(),
        index.metadata.scope_names.len(),
        index.files_parsed
    );
    let variants = [
        SourceKind::ScriptedDefinition,
        SourceKind::Static,
        SourceKind::Dynamic,
        SourceKind::Occupation,
        SourceKind::Idea,
        SourceKind::CountryLeaderTrait,
        SourceKind::ScientistTrait,
    ];
    for kind in variants {
        let same_kind = index.sources.iter().filter(|s| s.location.kind == kind);
        println!(
            "{kind:?}: {} sources, {} assignments, {} numbers, {} uncertain",
            same_kind.clone().count(),
            same_kind
                .clone()
                .map(|s| s.assignments.len())
                .sum::<usize>(),
            same_kind
                .clone()
                .flat_map(|s| &s.assignments)
                .filter(|a| a.number.is_some())
                .count(),
            same_kind
                .flat_map(|s| &s.assignments)
                .filter(|a| !index.metadata.is_documented(&a.key)
                    && index.custom_definitions_for(&a.key).next().is_none())
                .count()
        );
    }
    println!("diagnostics: #{}", index.diagnostics.len());
    for d in index.diagnostics.iter().take(6) {
        println!("{d:?}");
    }
    assert!(
        !index
            .diagnostics
            .iter()
            .any(|d| matches!(d, modifiers::Diagnostic::FileError { .. }))
    );
    assert_eq!(index.metadata.sections.len(), 764);
    assert_eq!(index.metadata.concrete_name_count(), 4528);
    assert_eq!(index.metadata.scope_names.len(), 19);
    assert_eq!(index.files_parsed, 240);
    assert_eq!(index.sources.len(), 9745);
    let recovered: std::collections::BTreeSet<_> = index
        .diagnostics
        .iter()
        .filter_map(|d| match d {
            modifiers::Diagnostic::RecoveredIdeaWrapper { file, .. } => {
                file.file_name().and_then(|n| n.to_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        recovered,
        std::collections::BTreeSet::from(["SOV.txt", "persia.txt", "switzerland.txt"])
    );
    assert!(
        index
            .sources_named(SourceKind::Idea, "SWI_swiss_neutrality")
            .next()
            .is_some()
    );
    assert!(
        index
            .assignments_for("air_detection")
            .any(|(s, a)| s.location.id == "weather_rain_light"
                && a.number.as_deref() == Some("-0.1"))
    );
    assert!(index.metadata.scope_memberships["army_attack_factor"].contains("aggressive"));
    assert!(
        index
            .metadata_for("army_attack_factor")
            .next()
            .unwrap()
            .categories
            .contains("army")
    );
    assert_eq!(
        index
            .metadata_for("temporary_state_resource_oil")
            .next()
            .unwrap()
            .name_or_template,
        "temporary_state_resource_<Resource>"
    );
    let static_rain = index
        .sources_named(SourceKind::Static, "weather_rain_light")
        .next()
        .unwrap();
    assert!(
        static_rain
            .location
            .file
            .ends_with("00_static_modifiers.txt")
    );
    assert!(
        static_rain
            .assignments
            .iter()
            .any(|a| a.key == "air_detection" && a.number.as_deref() == Some("-0.1"))
    );
    let sabotaged = index
        .sources_named(SourceKind::Dynamic, "sabotaged_resources")
        .next()
        .unwrap();
    let oil = sabotaged
        .assignments
        .iter()
        .find(|a| a.key == "temporary_state_resource_oil")
        .unwrap();
    assert_eq!(oil.number, None);
    assert!(
        matches!(sabotaged.assignment_entry(oil), Some(script::Entry::Assign { value: script::Value::Atom(v), .. }) if v=="sabotaged_oil")
    );
    assert!(
        matches!(sabotaged.fields.first(), Some(script::Entry::Assign { key, .. }) if key=="remove_trigger")
    );
    let occupation = index
        .sources_named(SourceKind::Occupation, "compliance_15")
        .next()
        .unwrap();
    assert!(occupation.assignments.iter().any(
        |a| a.key == "enemy_operative_detection_chance" && a.number.as_deref() == Some("0.25")
    ));
    assert!(occupation.assignments.iter().all(|a| a.key != "threshold"));
    let idea = index
        .sources_named(SourceKind::Idea, "add_production_efficiency")
        .next()
        .unwrap();
    assert!(
        idea.assignments
            .iter()
            .any(|a| a.key == "production_factory_efficiency_gain_factor"
                && a.number.as_deref() == Some("100"))
    );
    assert_eq!(
        index
            .custom_definitions_for("modifier@operation_cost")
            .count(),
        1
    );
    let trait_source = index
        .sources_named(SourceKind::CountryLeaderTrait, "dictator")
        .next()
        .unwrap();
    assert!(
        trait_source
            .assignments
            .iter()
            .any(|a| a.key == "political_power_factor" && a.number.as_deref() == Some("0.25"))
    );
}
