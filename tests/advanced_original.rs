use hoi4_data_engine::{
    WorldMap,
    ai_index::{AiIndex, AiKind},
    decisions,
    diplomacy::DiplomacyDataset,
    economy::Economy,
    history::{Date, Snapshot},
    logistics::LogisticsIndex,
    modifiers::ModifierIndex,
    navigation::NavigationGraph,
    production::Catalog as Production,
    tech_rules::TechnologyCatalog,
    topology::Topology,
};
use std::path::PathBuf;
#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn advanced_catalogs_match_original_revision() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let w = WorldMap::load(&root).unwrap();
    let t = Topology::load(&root, &w).unwrap();
    let nav = NavigationGraph::load(&root, &w, &t).unwrap();
    let history = Snapshot::load(&root, Date(1936, 1, 1)).unwrap();
    let prod = Production::load(&root).unwrap();
    let logi = LogisticsIndex::from_original(&w, &nav, &history).unwrap();
    assert_eq!(logi.province_count(), 13414);
    assert_eq!(logi.rail_edge_count(), 3369);
    assert_eq!(logi.supply_node_count(), 727);
    assert_eq!(logi.reachable_supply_nodes(6521).unwrap().len(), 347);
    let route = logi.widest_route(6521, 321).unwrap().unwrap();
    assert_eq!(route.provinces, vec![6521, 375, 11219, 11276, 321]);
    assert_eq!(route.bottleneck_declared_level, Some(2));
    let econ = Economy::from_snapshot(&history, &prod, &w.states);
    assert_eq!(econ.countries.len(), 90);
    assert!(econ.unowned.state_ids.is_empty());
    assert_eq!(econ.global.state_ids.len(), 1081);
    assert_eq!(econ.global.resources["steel"], 2596.0);
    assert_eq!(econ.global.resources["coal"], 1466.0);
    assert_eq!(econ.global.state_buildings["industrial_complex"], 805);
    assert_eq!(econ.global.state_buildings["arms_factory"], 317);
    assert_eq!(econ.global.state_buildings["dockyard"], 151);
    assert_eq!(econ.global.province_buildings["naval_base"], 1382);
    assert_eq!(econ.deferred_commands, 178);
    let tech = TechnologyCatalog::from_catalog(&prod);
    assert_eq!(tech.len(), 553);
    assert!(tech.diagnostics.is_empty());
    let d = decisions::Catalog::load_original(&root).unwrap();
    let c = d.counts();
    assert_eq!(c.categories.parsed, 57);
    assert_eq!(c.decisions.parsed, 89);
    assert_eq!(c.category_definitions, 615);
    assert_eq!(c.decision_definitions, 4297);
    assert!(d.diagnostics().is_empty());
    let dip = DiplomacyDataset::load(&root, Date(1936, 1, 1)).unwrap();
    assert_eq!(dip.country_files_parsed, 364);
    assert_eq!(dip.declarations.len(), 32);
    assert_eq!(dip.unresolved.len(), 109);
    assert_eq!(dip.faction_templates.len(), 69);
    assert_eq!(dip.opinion_modifiers.len(), 815);
    assert!(dip.unreadable_files.is_empty());
    assert_eq!(dip.deferred_country_suffixes.len(), 1);
    assert_eq!(dip.deferred_country_suffixes[0].history_country, "NOR");
    let m = ModifierIndex::load_original(&root).unwrap();
    assert_eq!(m.files_parsed, 240);
    assert_eq!(m.metadata.concrete_name_count(), 4528);
    assert_eq!(m.sources.len(), 9745);
    assert_eq!(
        m.sources.iter().map(|s| s.assignments.len()).sum::<usize>(),
        26073
    );
    let ai = AiIndex::load_original(&root);
    let c = ai.coverage();
    assert_eq!(c[&AiKind::Strategy].definitions, 1016);
    assert_eq!(c[&AiKind::Plan].definitions, 384);
    assert_eq!(c[&AiKind::Focus].definitions, 72);
    assert_eq!(c.values().map(|v| v.files_parsed).sum::<usize>(), 188);
}
