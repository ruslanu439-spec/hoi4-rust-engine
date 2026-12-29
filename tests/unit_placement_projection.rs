use hoi4_data_engine::{
    WorldMap,
    country::{CountryDataset, read_country_snapshot},
    history::Date,
    navigation::{MovementError, NavigationGraph, PathLayer},
    topology::Topology,
    units::*,
};
use std::{collections::BTreeMap, path::PathBuf};

fn fixture(text: &str) -> (CountryDataset, UnitsDataset) {
    let mut countries = CountryDataset::default();
    countries.snapshots.insert(
        "AAA".into(),
        read_country_snapshot("oob=shared", Date(1936, 1, 1)).unwrap(),
    );
    let mut units = UnitsDataset::default();
    units.history.insert(
        "shared".into(),
        parse_history_file("shared.txt".into(), text).unwrap(),
    );
    (countries, units)
}

#[test]
fn literal_placements_preserve_source_identity_and_diagnose_unresolved_fields() {
    use PlacementFieldIssue as F;
    use PlacementIssue as E;
    let (countries, units) = fixture(
        r#"
        division_template={name=Good}
        division_template={name=Dup}
        division_template={name=Dup}
        division_template={name=Mixed}
        division_template={name=BadName name=OtherBad}
        create_colonial_division_template={subject=BBB division_template={name=Colonial}}
        if={limit={has_dlc=X} division_template={name=Conditional} division_template={name=Mixed}}
        units={
          division={name=One location=1 division_template=Good}
          division={name=Two location=1 division_template=Good}
          division={name=NoLocation division_template=Good}
          division={name=RepeatLocation location=1 location=2 division_template=Good}
          division={name=BadLocation location={x=1} division_template=Good}
          division={name=BadOp location>1 division_template=Good}
          division={name=Zero location=0 division_template=Good}
          division={name=Overflow location=4294967296 division_template=Good}
          division={name=UnknownProvince location=99 division_template=Good}
          division={name=NoTemplate location=2}
          division={name=RepeatTemplate location=2 division_template=Good division_template=Good}
          division={name=BadTemplate location=2 division_template={key=Good}}
          division={name=MissingTemplate location=2 division_template=Missing}
          division={name=DuplicateTemplate location=2 division_template=Dup}
          division={name=ConditionalTemplate location=2 division_template=Conditional}
          division={name=ColonialTemplate location=2 division_template=Colonial}
          division={name=MixedTemplate location=2 division_template=Mixed}
          division={name=MalformedTemplate location=2 division_template=BadName}
          division={name=BareLocation location location=1 division_template=Good}
        }
        if={limit={has_dlc=X} units={division={name=ConditionalDivision location=1 division_template=Good}}}
        instant_effect={create_unit={division={location=2}}}
    "#,
    );
    let OobResolution::Projected(oob) =
        units.project_country_oob(&countries, "AAA", OobCommand::Oob, "shared")
    else {
        panic!("missing fixture OOB")
    };
    let index = oob.project_division_placements([1, 2]);
    assert_eq!(index.source().selected_country_tag, "AAA");
    assert_eq!(index.source().command, OobCommand::Oob);
    assert_eq!(index.source().oob_key, "shared");
    assert_eq!(index.source().file_path, PathBuf::from("shared.txt"));
    assert_eq!(index.placements().len(), 2);
    assert_eq!(index.at_province(1).count(), 2);
    assert_eq!(index.at_province(2).count(), 0);
    let a = &index.placements()[0];
    let b = &index.placements()[1];
    assert_eq!(a.province(), 1);
    assert_eq!(b.province(), 1);
    assert_ne!(a.declaration().path, b.declaration().path);
    assert_eq!(a.template().path, b.template().path);
    assert_eq!(a.template().name.as_deref(), Some("Good"));
    assert!(oob.file.entry_at(&a.declaration().path).is_some());
    assert!(oob.file.entry_at(&a.template().path).is_some());
    let issues: BTreeMap<_, _> = index
        .unresolved()
        .iter()
        .map(|r| (r.declaration.name.as_deref().unwrap(), &r.issue))
        .collect();
    assert_eq!(issues.len(), 18);
    for (name, issue) in [
        ("NoLocation", E::Location(F::Missing)),
        ("RepeatLocation", E::Location(F::Ambiguous)),
        ("BadLocation", E::Location(F::NonLiteral)),
        ("BadOp", E::Location(F::NonLiteral)),
        ("Zero", E::Location(F::InvalidLiteral)),
        ("Overflow", E::Location(F::InvalidLiteral)),
        ("UnknownProvince", E::UnknownProvince(99)),
        ("NoTemplate", E::Template(F::Missing)),
        ("RepeatTemplate", E::Template(F::Ambiguous)),
        ("BadTemplate", E::Template(F::NonLiteral)),
        ("MissingTemplate", E::UnknownNamedTemplate("Missing".into())),
        (
            "DuplicateTemplate",
            E::AmbiguousNamedTemplate {
                name: "Dup".into(),
                candidates: 2,
            },
        ),
        (
            "ConditionalTemplate",
            E::UnverifiedNamedTemplate("Conditional".into()),
        ),
        (
            "ColonialTemplate",
            E::UnverifiedNamedTemplate("Colonial".into()),
        ),
        (
            "MixedTemplate",
            E::AmbiguousNamedTemplate {
                name: "Mixed".into(),
                candidates: 2,
            },
        ),
        (
            "MalformedTemplate",
            E::UnverifiedNamedTemplate("BadName".into()),
        ),
        ("BareLocation", E::Location(F::Ambiguous)),
        ("ConditionalDivision", E::ConditionalDivision),
    ] {
        assert_eq!(issues[name], &issue, "{name}");
    }
}

#[test]
fn duplicate_source_path_is_not_invented_as_another_placement() {
    let (countries, mut units) = fixture(
        "division_template={name=Good} units={division={location=1 division_template=Good} division={location=1 division_template=Good}}",
    );
    let file = units.history.get_mut("shared").unwrap();
    // Public index records can be malformed; both references to one raw path
    // must remain unresolved instead of counting an invented extra declaration.
    file.declarations[2].path = file.declarations[1].path.clone();
    let OobResolution::Projected(oob) =
        units.project_country_oob(&countries, "AAA", OobCommand::Oob, "shared")
    else {
        panic!("missing fixture OOB")
    };
    let index = oob.project_division_placements([1]);
    assert!(index.placements().is_empty());
    assert_eq!(index.unresolved().len(), 2);
    assert!(
        index
            .unresolved()
            .iter()
            .all(|r| r.issue == PlacementIssue::DuplicateSourcePath)
    );
}

#[test]
fn stale_declaration_metadata_does_not_borrow_another_source_path() {
    let (countries, mut units) = fixture(
        "division_template={name=Good} units={division={name=First location=1 division_template=Good} division={name=Second location=2 division_template=Good}}",
    );
    let file = units.history.get_mut("shared").unwrap();
    let first = file.declarations[1].path.clone();
    file.declarations[1].path = file.declarations[2].path.clone();
    file.declarations[2].path = first;
    let OobResolution::Projected(oob) =
        units.project_country_oob(&countries, "AAA", OobCommand::Oob, "shared")
    else {
        panic!("missing fixture OOB")
    };
    let index = oob.project_division_placements([1, 2]);
    assert!(index.placements().is_empty());
    assert_eq!(index.unresolved().len(), 2);
    assert!(
        index
            .unresolved()
            .iter()
            .all(|r| r.issue == PlacementIssue::InvalidSourcePath)
    );
}
fn graph() -> NavigationGraph {
    let topology = Topology {
        physical_borders: BTreeMap::from([((1, 2), 3), ((2, 3), 5)]),
        special_links: vec![],
        railways: vec![],
        supply_nodes: vec![],
        warnings: vec![],
    };
    NavigationGraph::from_topology([1, 2, 3], &topology, BTreeMap::new()).unwrap()
}

#[test]
fn caller_selected_placement_binds_route_start_and_retains_declaration_provenance() {
    let (countries, units) = fixture(
        "division_template={name=Good} units={division={location=1 division_template=Good}}",
    );
    let OobResolution::Projected(oob) =
        units.project_country_oob(&countries, "AAA", OobCommand::Oob, "shared")
    else {
        panic!("missing fixture OOB")
    };
    let index = oob.project_division_placements([1, 2, 3]);
    let p = &index.placements()[0];
    let graph = graph();
    assert!(matches!(
        p.project_movement(&graph, PathLayer::Physical, &[2, 3], &[1], 10),
        Err(PlacementMovementError::WrongStart {
            expected: 1,
            actual: 2
        })
    ));
    assert!(matches!(
        p.project_movement(&graph, PathLayer::Physical, &[1, 3], &[1], 10),
        Err(PlacementMovementError::Navigation(
            MovementError::NonAdjacent { .. }
        ))
    ));
    let mut movement = p
        .project_movement(&graph, PathLayer::Physical, &[1, 2, 3], &[2, 4], 10)
        .unwrap();
    let first = movement.advance_budgeted(16, 1).unwrap();
    assert_eq!(first.receipts[0].arrive_hour, 12);
    assert!(!first.reached_horizon);
    assert_eq!(movement.projection().last_arrived_province(), 2);
    let finish = movement.advance_budgeted(16, 1).unwrap();
    assert_eq!(finish.receipts[0].arrive_hour, 16);
    assert!(finish.route_complete);
    assert_eq!(movement.projection().last_arrived_province(), 3);
    assert_eq!(
        movement.placement().declaration().path,
        p.declaration().path
    );
    assert_eq!(movement.placement().source(), p.source());
    assert_eq!(p.province(), 1);
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_arg_order_of_battle_division_locations_and_template_paths() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let countries = CountryDataset::load(&root, Date(1936, 1, 1)).unwrap();
    let units = UnitsDataset::load(&root).unwrap();
    let OobResolution::Projected(oob) =
        units.project_country_oob(&countries, "ARG", OobCommand::Oob, "ARG_1936")
    else {
        panic!("ARG source OOB missing")
    };
    let map = WorldMap::load(&root).unwrap();
    let index = oob.project_division_placements(map.provinces.keys().copied());
    assert_eq!(index.placements().len(), 8);
    assert!(index.unresolved().is_empty());
    assert_eq!(
        index
            .placements()
            .iter()
            .map(|p| p.province())
            .collect::<Vec<_>>(),
        [12364, 10953, 7500, 12942, 8216, 12364, 10992, 8216]
    );
    assert_eq!(index.at_province(12364).count(), 2);
    assert_eq!(index.at_province(8216).count(), 2);
    assert!(
        index
            .placements()
            .iter()
            .all(|p| map.provinces.contains_key(&p.province())
                && oob.file.entry_at(&p.declaration().path).is_some()
                && oob.file.entry_at(&p.template().path).is_some())
    );
    assert_eq!(
        index.placements()[0].template().name.as_deref(),
        Some("Divisi\u{f3}n de Infanteria")
    );
    assert_eq!(
        index.placements()[5].template().name.as_deref(),
        Some("Divisi\u{f3}n de Caballer\u{ed}a")
    );
    assert_eq!(
        index.placements()[6].template().name.as_deref(),
        Some("Brigada Monta\u{f1}a")
    );
    assert_eq!(index.source().selected_country_tag, "ARG");
    assert_eq!(oob.deferred_effects.len(), 1);
    let topology = Topology::load(&root, &map).unwrap();
    let graph = NavigationGraph::load(&root, &map, &topology).unwrap();
    let p = &index.placements()[0];
    let neighbor = graph
        .neighbors(p.province())
        .unwrap()
        .iter()
        .find(|n| {
            n.physical_border_pixels.is_some()
                && !n.declared_impassable
                && map.provinces[&n.province].kind == "land"
        })
        .unwrap()
        .province;
    let mut movement = p
        .project_movement(
            &graph,
            PathLayer::PhysicalExcludingDeclaredImpassable,
            &[p.province(), neighbor],
            &[3],
            0,
        )
        .unwrap();
    let receipt = movement.advance_budgeted(3, 1).unwrap();
    assert!(receipt.route_complete);
    assert_eq!(receipt.receipts[0].to, neighbor);
    assert_eq!(movement.placement().province(), 12364);
}
