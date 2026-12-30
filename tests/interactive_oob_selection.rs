use hoi4_data_engine::{
    Province, Raster, WorldMap,
    country::{CountryDataset, read_country_snapshot},
    history::Date,
    interactive_units::*,
    units::*,
};
use std::path::{Path, PathBuf};
fn fixture() -> (WorldMap, CountryDataset, UnitsDataset) {
    let map = WorldMap {
        provinces: [(
            1,
            Province {
                id: 1,
                rgb: [1, 1, 1],
                kind: "land".into(),
                coastal: false,
                terrain: "plains".into(),
                continent: 1,
            },
        )]
        .into_iter()
        .collect(),
        states: Default::default(),
        province_to_state: Default::default(),
        raster: Raster {
            width: 1,
            height: 1,
            colors: vec![[1, 1, 1]],
        },
        pixels_by_province: Default::default(),
        unknown_colors: Default::default(),
        warnings: vec![],
    };
    let mut countries = CountryDataset::default();
    for tag in ["AAA", "BBB"] {
        countries.snapshots.insert(
            tag.into(),
            read_country_snapshot("oob=shared", Date(1936, 1, 1)).unwrap(),
        );
    }
    let mut units = UnitsDataset::default();
    units.history.insert("shared".into(),parse_history_file("history/units/shared.txt".into(),"division_template={name=Local} units={division={name=One location=1 division_template=Local} division={name=Two location=1 division_template=Local} division={location=99 division_template=Local}} if={limit={has_dlc=X} units={division={location=1 division_template=Local}}}").unwrap());
    (map, countries, units)
}
#[test]
fn selects_only_exact_verified_paths_and_physical_source() {
    let (map, countries, units) = fixture();
    let report = project_static_oob_markers(
        &units,
        &countries,
        &map,
        "AAA",
        OobCommand::Oob,
        "shared",
        4096,
    )
    .unwrap();
    let a = report.rows[0];
    let b = report.rows[1];
    let source = Path::new("history/units/shared.txt");
    let selected = select_static_oob_marker(
        &units,
        &countries,
        &map,
        "AAA",
        OobCommand::Oob,
        "shared",
        source,
        &a.declaration.path,
    )
    .unwrap();
    assert_eq!(selected.source(), report.source);
    assert_eq!(selected.province(), 1);
    assert!(std::ptr::eq(selected.declaration(), a.declaration));
    assert!(std::ptr::eq(selected.template(), a.template));
    assert_eq!(selected.placement().province(), 1);
    let next = select_static_oob_marker(
        &units,
        &countries,
        &map,
        "AAA",
        OobCommand::Oob,
        "shared",
        source,
        &b.declaration.path,
    )
    .unwrap();
    assert_ne!(selected.declaration().path, next.declaration().path);
    // Shared source may be explicitly selected for another country without
    // asserting ownership. The returned source preserves the actual selector.
    let other = select_static_oob_marker(
        &units,
        &countries,
        &map,
        "BBB",
        OobCommand::Oob,
        "shared",
        source,
        &a.declaration.path,
    )
    .unwrap();
    assert_eq!(other.source().selected_country_tag, "BBB");
    for path in [Vec::new(), vec![0; 65]] {
        assert!(matches!(
            select_static_oob_marker(
                &units,
                &countries,
                &map,
                "AAA",
                OobCommand::Oob,
                "shared",
                source,
                &path
            ),
            Err(StaticOobSelectionError::InvalidPath)
        ));
    }
    assert!(matches!(
        select_static_oob_marker(
            &units,
            &countries,
            &map,
            "AAA",
            OobCommand::Oob,
            "shared",
            Path::new("different/shared.txt"),
            &a.declaration.path
        ),
        Err(StaticOobSelectionError::SourceMismatch)
    ));
    assert!(matches!(
        select_static_oob_marker(
            &units,
            &countries,
            &map,
            "AAA",
            OobCommand::Oob,
            "wrong",
            source,
            &a.declaration.path
        ),
        Err(StaticOobSelectionError::Projection(
            StaticOobMarkerError::Oob(OobResolution::KeyMismatch { .. })
        ))
    ));
    assert!(matches!(
        select_static_oob_marker(
            &units,
            &countries,
            &map,
            "CCC",
            OobCommand::Oob,
            "shared",
            source,
            &a.declaration.path
        ),
        Err(StaticOobSelectionError::Projection(
            StaticOobMarkerError::Oob(OobResolution::MissingCountry)
        ))
    ));
    assert!(matches!(
        select_static_oob_marker(
            &units,
            &countries,
            &map,
            "AAA",
            OobCommand::SetOob,
            "shared",
            source,
            &a.declaration.path
        ),
        Err(StaticOobSelectionError::Projection(
            StaticOobMarkerError::Oob(OobResolution::NoExplicitFact { .. })
        ))
    ));
    assert!(matches!(
        select_static_oob_marker(
            &units,
            &countries,
            &map,
            "AAA",
            OobCommand::Oob,
            "shared",
            source,
            &a.template.path
        ),
        Err(StaticOobSelectionError::MissingPath)
    ));
    for unresolved in report.unresolved {
        assert!(
            matches!(select_static_oob_marker(&units,&countries,&map,"AAA",OobCommand::Oob,"shared",source,&unresolved.declaration.path),Err(StaticOobSelectionError::Unresolved(issue)) if issue==unresolved.issue)
        );
    }
}
#[test]
fn duplicate_path_and_oversized_source_never_select() {
    let (map, countries, mut units) = fixture();
    let f = units.history.get_mut("shared").unwrap();
    let ids = f
        .declarations
        .iter()
        .enumerate()
        .filter(|(_, d)| d.kind == DeclarationKind::Division)
        .map(|(i, _)| i)
        .collect::<Vec<_>>();
    let path = f.declarations[ids[0]].path.clone();
    f.declarations[ids[1]].path = path.clone();
    assert!(matches!(
        select_static_oob_marker(
            &units,
            &countries,
            &map,
            "AAA",
            OobCommand::Oob,
            "shared",
            Path::new("history/units/shared.txt"),
            &path
        ),
        Err(StaticOobSelectionError::AmbiguousPath)
    ));
    let text = format!(
        "division_template={{name=Local}} units={{{}}}",
        "division={location=1 division_template=Local}".repeat(4097)
    );
    units.history.insert(
        "shared".into(),
        parse_history_file("history/units/shared.txt".into(), &text).unwrap(),
    );
    assert!(matches!(
        select_static_oob_marker(
            &units,
            &countries,
            &map,
            "AAA",
            OobCommand::Oob,
            "shared",
            Path::new("history/units/shared.txt"),
            &[1, 0]
        ),
        Err(StaticOobSelectionError::Projection(
            StaticOobMarkerError::RecordLimit {
                actual: 4097,
                limit: 4096
            }
        ))
    ));
}
#[test]
#[ignore = "requires original HOI4_DIR"]
fn original_fin_exact_selection_and_ger_unknown() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let countries = CountryDataset::load(&root, Date(1936, 1, 1)).unwrap();
    let units = UnitsDataset::load_with_workers(&root, 6).unwrap();
    let map = WorldMap::load(&root).unwrap();
    let report = project_static_oob_markers(
        &units,
        &countries,
        &map,
        "FIN",
        OobCommand::SetOob,
        "FIN_1936",
        128,
    )
    .unwrap();
    assert_eq!(report.rows.len(), 18);
    let source = root.join("history/units/FIN_1936.txt");
    assert_eq!(report.source.file_path, source);
    for row in &report.rows {
        let marker = select_static_oob_marker(
            &units,
            &countries,
            &map,
            "FIN",
            OobCommand::SetOob,
            "FIN_1936",
            &source,
            &row.declaration.path,
        )
        .unwrap();
        assert_eq!(marker.province(), row.province);
        assert!(
            std::ptr::eq(marker.declaration(), row.declaration)
                && std::ptr::eq(marker.template(), row.template)
        );
    }
    let marker = select_static_oob_marker(
        &units,
        &countries,
        &map,
        "FIN",
        OobCommand::SetOob,
        "FIN_1936",
        &source,
        &[3, 0],
    )
    .unwrap();
    assert_eq!(marker.province(), 3137);
    for key in ["GER_1936", "GER_1936_nsb"] {
        assert!(matches!(
            select_static_oob_marker(
                &units,
                &countries,
                &map,
                "GER",
                OobCommand::SetOob,
                key,
                &units.get_oob(key).unwrap().source,
                &[3, 0]
            ),
            Err(StaticOobSelectionError::Projection(
                StaticOobMarkerError::Oob(OobResolution::NoExplicitFact { .. })
            ))
        ));
    }
}
