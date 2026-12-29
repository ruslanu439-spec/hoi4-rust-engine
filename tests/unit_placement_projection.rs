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

fn fixture_world_map(ids: &[u32]) -> WorldMap {
    use hoi4_data_engine::{Province, Raster};
    WorldMap {
        provinces: ids
            .iter()
            .map(|&key| {
                (
                    key,
                    Province {
                        id: key,
                        rgb: [0, 0, 0],
                        kind: "fixture".into(),
                        coastal: false,
                        terrain: "fixture".into(),
                        continent: 0,
                    },
                )
            })
            .collect(),
        states: BTreeMap::new(),
        province_to_state: Default::default(),
        raster: Raster {
            width: 1,
            height: 1,
            colors: vec![[0, 0, 0]],
        },
        pixels_by_province: Default::default(),
        unknown_colors: Default::default(),
        warnings: Vec::new(),
    }
}

fn assert_map_parity(oob: &OobProjection<'_>, map: &WorldMap) {
    let reference = oob.project_division_placements(map.provinces.keys().copied());
    let direct = oob.project_division_placements_on_map(map);
    assert_eq!(direct, reference);
    for (placement, expected) in direct.placements().iter().zip(reference.placements()) {
        assert!(std::ptr::eq(
            placement.declaration(),
            expected.declaration()
        ));
        assert!(std::ptr::eq(placement.template(), expected.template()));
        assert_eq!(
            direct.placement_by_path(&placement.declaration().path),
            Some(placement)
        );
        assert_eq!(
            direct.at_province(placement.province()).collect::<Vec<_>>(),
            reference
                .at_province(placement.province())
                .collect::<Vec<_>>()
        );
    }
    for (row, expected) in direct.unresolved().iter().zip(reference.unresolved()) {
        assert!(std::ptr::eq(row.declaration, expected.declaration));
        assert_eq!(direct.placement_by_path(&row.declaration.path), None);
    }
}

#[test]
fn map_membership_preserves_exact_source_rows_and_iterator_semantics() {
    let (countries, units) = fixture(
        r#"
        division_template={name=Good}
        division_template={name=Duplicate}
        division_template={name=Duplicate}
        if={limit={has_dlc=X} division_template={name=Conditional}}
        units={
            division={name=First location=1 division_template=Good}
            division={name=Second location=1 division_template=Good}
            division={name=Third location=2 division_template=Good}
            division={name=Zero location=0 division_template=Good}
            division={name=Unknown location=99 division_template=Good}
            division={name=Ambiguous location=2 division_template=Duplicate}
            division={name=Conditional location=2 division_template=Conditional}
            division={name=Missing location=2}
            division={name=WrongShape location={x=1} division_template=Good}
        }
        if={limit={has_dlc=X} units={division={name=Deferred location=1 division_template=Good}}}
    "#,
    );
    let OobResolution::Projected(oob) =
        units.project_country_oob(&countries, "AAA", OobCommand::Oob, "shared")
    else {
        panic!("fixture OOB missing")
    };
    for ids in [&[0, 1, 2][..], &[1][..], &[][..]] {
        let mut map = fixture_world_map(ids);
        // New path follows map keys exactly, not province record fields or
        // owner/terrain/raster, just as the existing keys iterator does.
        if let Some(province) = map.provinces.get_mut(&1) {
            province.id = 100;
            province.kind = "unusual".into();
        }
        assert_map_parity(&oob, &map);
    }
    let map = fixture_world_map(&[0, 1, 2]);
    let direct = oob.project_division_placements_on_map(&map);
    assert_eq!(direct, oob.project_division_placements([2, 1, 1, 0]));
    assert_eq!(direct.placements().len(), 3);
    assert_eq!(direct.unresolved().len(), 7);
    assert_eq!(direct.at_province(1).count(), 2);
    assert_eq!(direct.at_province(0).count(), 0);
}

#[test]
fn map_membership_keeps_duplicate_and_stale_source_diagnostics() {
    for stale in [false, true] {
        let (countries, mut units) = fixture(
            "division_template={name=Good} units={division={location=1 division_template=Good} division={location=2 division_template=Good}}",
        );
        let file = units.history.get_mut("shared").unwrap();
        if stale {
            file.declarations[1].name = Some("stale_name".into());
        } else {
            file.declarations[2].path = file.declarations[1].path.clone();
        }
        let OobResolution::Projected(oob) =
            units.project_country_oob(&countries, "AAA", OobCommand::Oob, "shared")
        else {
            panic!("fixture missing")
        };
        let map = fixture_world_map(&[1, 2]);
        assert_map_parity(&oob, &map);
        let result = oob.project_division_placements_on_map(&map);
        assert!(result.unresolved().iter().any(|row| row.issue
            == if stale {
                PlacementIssue::InvalidSourcePath
            } else {
                PlacementIssue::DuplicateSourcePath
            }));
    }
}

#[test]
#[ignore = "requires original HOI4 installation via HOI4_DIR"]
fn map_membership_matches_all_original_resolved_explicit_oobs() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let countries = CountryDataset::load(&root, Date(1936, 1, 1)).unwrap();
    let units = UnitsDataset::load(&root).unwrap();
    let map = WorldMap::load(&root).unwrap();
    let (mut selected, mut resolved, mut placements, mut unresolved) = (0, 0, 0, 0);
    for (tag, snapshot) in &countries.snapshots {
        for command in OobCommand::ALL {
            let Some(key) = snapshot.explicit.get(command.key()) else {
                continue;
            };
            selected += 1;
            let OobResolution::Projected(oob) =
                units.project_country_oob(&countries, tag, command, key)
            else {
                continue;
            };
            resolved += 1;
            assert_map_parity(&oob, &map);
            let result = oob.project_division_placements_on_map(&map);
            placements += result.placements().len();
            unresolved += result.unresolved().len();
        }
    }
    eprintln!(
        "original map-backed OOB parity: {selected} selected, {resolved} resolved sources, {placements} direct placements, {unresolved} unresolved"
    );
    assert_eq!((selected, resolved, placements), (101, 89, 640));
}
