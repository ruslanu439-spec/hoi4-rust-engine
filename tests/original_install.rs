//! Opt-in parity smoke test for the locally installed HOI4 1.20.2.1 data revision.
use hoi4_data_engine::{
    WorldMap,
    history::{Date, Snapshot},
    script::audit_original_scripts,
    topology::Topology,
};
use std::path::PathBuf;
#[test]
#[ignore = "requires original HOI4 1.20.2.1 installed locally; set HOI4_DIR"]
fn original_installation_data_matches_verified_revision() {
    let root = PathBuf::from(
        std::env::var_os("HOI4_DIR").expect("set HOI4_DIR to the original installation"),
    );
    let world = WorldMap::load(&root).expect("original province/state data");
    assert_eq!((world.raster.width, world.raster.height), (5632, 2048));
    assert_eq!(world.provinces.len(), 13414);
    assert_eq!(world.states.len(), 1081);
    assert_eq!(world.province_to_state.len(), 10272);
    assert!(world.warnings.is_empty());
    assert!(world.unknown_colors.is_empty());
    let topology = Topology::load(&root, &world).expect("original topology data");
    assert_eq!(topology.physical_borders.len(), 39629);
    assert_eq!(topology.special_links.len(), 251);
    assert_eq!(topology.railways.len(), 924);
    assert_eq!(topology.supply_nodes.len(), 727);
    assert!(topology.warnings.is_empty());
    let s = Snapshot::load(&root, Date(1936, 1, 1)).expect("original state history");
    assert_eq!(s.states.len(), 1081);
    assert_eq!(s.country_tags.len(), 439);
    assert!(s.unknown_owners.is_empty());
    assert_eq!(
        s.states.values().filter(|v| v.owner.is_some()).count(),
        1081
    );
    assert_eq!(
        s.states
            .values()
            .filter(|v| !v.resources.is_empty())
            .count(),
        467
    );
    assert_eq!(
        s.states
            .values()
            .filter(|v| !v.declared_buildings.is_empty())
            .count(),
        1051
    );
    assert_eq!(
        s.states
            .values()
            .map(|v| v.declared_province_buildings.len())
            .sum::<usize>(),
        602
    );
    assert_eq!(s.deferred_commands, 178);
    let countries = hoi4_data_engine::country::CountryDataset::load(&root, Date(1936, 1, 1))
        .expect("original country histories");
    assert_eq!(countries.files, 364);
    assert_eq!(countries.snapshots.len(), 364);
    assert_eq!(countries.errors.len(), 1);
    assert!(countries.errors[0].contains("NOR - Norway.txt"));
    assert!(countries.errors[0].contains("deferred incomplete future suffix"));
    let nor = &countries.snapshots["NOR"];
    assert_eq!(nor.explicit.get("capital").map(String::as_str), Some("110"));
    let omitted = nor
        .deferred_future_suffix
        .as_ref()
        .expect("explicit future suffix warning");
    assert_eq!(
        (omitted.date, omitted.line, omitted.byte_offset),
        (Date(1939, 1, 1), 422, 11872)
    );
    assert_eq!(
        countries
            .snapshots
            .values()
            .map(|v| v.recruited_character_tokens.len())
            .sum::<usize>(),
        3405
    );
    assert_eq!(
        countries
            .snapshots
            .values()
            .map(|v| v.numeric_variables.len())
            .sum::<usize>(),
        1714
    );
    assert_eq!(
        countries
            .snapshots
            .values()
            .map(|v| v.declared_doctrines.len())
            .sum::<usize>(),
        283
    );
    assert_eq!(countries.deferred.values().sum::<usize>(), 1888);
    let effects = hoi4_data_engine::registry::parse_registry(
        &std::fs::read_to_string(root.join("documentation/effects_documentation.md")).unwrap(),
        "Effects",
    );
    let triggers = hoi4_data_engine::registry::parse_registry(
        &std::fs::read_to_string(root.join("documentation/triggers_documentation.md")).unwrap(),
        "Triggers",
    );
    assert_eq!(effects.commands.len(), 554);
    assert_eq!(triggers.commands.len(), 601);
    let characters =
        hoi4_data_engine::characters::CharacterDataset::load(&root).expect("original characters");
    assert_eq!(characters.files, 232);
    assert_eq!(characters.definitions.len(), 5470);
    assert_eq!(characters.declaration_count(), 5470);
    assert_eq!(characters.repeated_tokens(), 0);
    assert!(characters.issues.is_empty());
    let roles = characters
        .definitions
        .values()
        .flatten()
        .map(|d| d.roles.values().sum::<usize>())
        .sum::<usize>();
    assert_eq!(roles, 5387);
    let recruited = countries
        .snapshots
        .values()
        .flat_map(|s| s.recruited_character_tokens.iter())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(recruited.len(), 3405);
    assert!(recruited.iter().all(|t| characters.query(t).is_some()));
    let a = audit_original_scripts(&root).expect("original script audit");
    assert_eq!(a.attempted, 4421);
    assert_eq!(a.parsed, 4406);
    assert_eq!(a.errors.len(), 15);
    assert_eq!(a.non_utf8, 0);
}

#[test]
#[ignore = "requires original HOI4 1.20.2.1 installed locally; set HOI4_DIR"]
fn parallel_catalogs_match_original_revision() {
    use hoi4_data_engine::{
        events,
        navigation::{NavigationGraph, PathLayer},
        production::{Catalog as Production, Kind},
        ui_resources::{InterfaceIndex, LocalisationIndex},
        units::{DeclarationKind, UnitsDataset},
    };
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let events = events::Catalog::load(&root).expect("events/focus index");
    assert_eq!(
        (events.parsed_event_files, events.attempted_event_files),
        (129, 129)
    );
    assert_eq!(
        (events.parsed_focus_files, events.attempted_focus_files),
        (81, 82)
    );
    assert_eq!(events.events.len(), 7155);
    assert_eq!(events.namespaces.len(), 459);
    assert_eq!(events.focuses.len(), 11184);
    assert_eq!(events.focus_trees.len(), 68);
    assert_eq!(events.event_calls.len(), 7821);
    assert_eq!(events.focus_refs.len(), 28042);
    assert_eq!(events.diagnostics.len(), 97);
    drop(events);
    let u = UnitsDataset::load(&root).expect("units catalog");
    assert_eq!((u.history.len(), u.history_attempted), (604, 609));
    assert_eq!(
        (u.definition_files.len(), u.definitions_attempted),
        (45, 45)
    );
    assert_eq!(u.diagnostics.len(), 5);
    assert_eq!(u.history_count(DeclarationKind::DivisionTemplate), 790);
    assert_eq!(u.history_count(DeclarationKind::Division), 4919);
    assert_eq!(u.history_count(DeclarationKind::Ship), 6340);
    assert_eq!(u.history_count(DeclarationKind::AirEquipment), 997);
    assert_eq!(u.definitions_count(), 158);
    drop(u);
    let p = Production::load(&root).expect("production catalog");
    assert_eq!(p.attempted, 67);
    assert_eq!(p.files.len(), 67);
    assert_eq!(p.definitions.len(), 1273);
    assert!(p.errors.is_empty());
    assert_eq!(p.count(Kind::Building), 56);
    assert_eq!(p.count(Kind::Technology), 553);
    assert_eq!(p.count(Kind::Equipment), 308);
    assert_eq!(p.count(Kind::EquipmentModule), 312);
    assert_eq!(p.count(Kind::Resource), 7);
    assert_eq!(p.count(Kind::EquipmentUpgrade), 37);
    assert!(p.duplicate_ids().is_empty());
    assert_eq!(
        p.definitions
            .iter()
            .map(|d| d.relations.len())
            .sum::<usize>(),
        1874
    );
    drop(p);
    let w = WorldMap::load(&root).expect("map");
    let t = Topology::load(&root, &w).expect("topology");
    let g = NavigationGraph::load(&root, &w, &t).expect("static navigation");
    assert_eq!(g.province_count(), 13414);
    assert_eq!(g.edge_count(PathLayer::Physical), 39629);
    assert_eq!(g.edge_count(PathLayer::Rail), 3369);
    assert_eq!(g.special_links.len(), 251);
    assert_eq!(g.rules.len(), 9);
    assert!(g.diagnostics.is_empty());
    assert!(
        g.shortest_path(6521, 321, PathLayer::Rail)
            .unwrap()
            .is_some()
    );
    drop(g);
    drop(t);
    drop(w);
    for (lang, files, keys) in [("english", 215, 131842), ("russian", 216, 151459)] {
        let l = LocalisationIndex::load(&root, lang).expect("localisation");
        assert_eq!(l.files_seen, files);
        assert_eq!(l.files_parsed, files);
        assert_eq!(l.entries.len(), keys);
        assert!(l.diagnostics.is_empty());
    }
    let i = InterfaceIndex::load(&root).expect("interface metadata");
    assert_eq!((i.gui_parsed, i.gui_files), (451, 455));
    assert_eq!((i.gfx_parsed, i.gfx_files), (161, 162));
    assert_eq!(i.controls.len(), 25335);
    assert_eq!(i.sprites.len(), 25681);
    assert_eq!(i.distinct_sprite_names(), 25549);
    assert_eq!(i.diagnostics.len(), 5);
    assert_eq!(i.unresolved_sprite_refs().len(), 46);
}
