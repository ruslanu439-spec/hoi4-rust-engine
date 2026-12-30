use hoi4_data_engine::{
    Province, Raster, WorldMap,
    country::{CountryDataset, read_country_snapshot},
    history::Date,
    interactive_units::*,
    units::*,
};
use std::path::PathBuf;

fn map() -> WorldMap {
    WorldMap {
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
    }
}
#[test]
fn bounded_static_rows_keep_every_path_and_unknown_issue() {
    let mut countries = CountryDataset::default();
    countries.snapshots.insert(
        "AAA".into(),
        read_country_snapshot("oob=shared", Date(1936, 1, 1)).unwrap(),
    );
    let mut units = UnitsDataset::default();
    units.history.insert("shared".into(),parse_history_file("shared.txt".into(),"division_template={name=Local} units={division={name=One location=1 division_template=Local owner=BBB} division={name=Two location=1 division_template=Local} division={location=99 division_template=Local}} if={limit={has_dlc=X} units={division={location=1 division_template=Local}}}").unwrap());
    let map = map();
    let p = project_static_oob_markers(
        &units,
        &countries,
        &map,
        "AAA",
        OobCommand::Oob,
        "shared",
        4,
    )
    .unwrap();
    assert_eq!(p.source.selected_country_tag, "AAA");
    assert_eq!(p.source.oob_key, "shared");
    assert_eq!(p.rows.len(), 2);
    assert_eq!(p.rows[0].province, 1);
    assert_eq!(p.rows[1].province, 1);
    assert_ne!(p.rows[0].declaration.path, p.rows[1].declaration.path);
    assert!(std::ptr::eq(p.rows[0].template, p.rows[1].template));
    assert_eq!(p.unresolved.len(), 2);
    assert_eq!(p.unresolved[0].issue, PlacementIssue::UnknownProvince(99));
    assert_eq!(p.unresolved[1].issue, PlacementIssue::ConditionalDivision);
    let file = units.get_oob("shared").unwrap();
    assert!(p.rows.iter().all(|r| {
        file.declarations
            .iter()
            .any(|d| std::ptr::eq(d, r.declaration))
    }));
    assert!(matches!(
        project_static_oob_markers(
            &units,
            &countries,
            &map,
            "AAA",
            OobCommand::Oob,
            "shared",
            3
        ),
        Err(StaticOobMarkerError::RecordLimit {
            actual: 4,
            limit: 3
        })
    ));
    for limit in [0, 4097, usize::MAX] {
        assert!(matches!(
            project_static_oob_markers(
                &units,
                &countries,
                &map,
                "AAA",
                OobCommand::Oob,
                "shared",
                limit
            ),
            Err(StaticOobMarkerError::InvalidLimit)
        ));
    }
    assert!(matches!(
        project_static_oob_markers(&units, &countries, &map, "AAA", OobCommand::Oob, "other", 4),
        Err(StaticOobMarkerError::Oob(OobResolution::KeyMismatch { .. }))
    ));
    assert!(matches!(
        project_static_oob_markers(
            &units,
            &countries,
            &map,
            "BBB",
            OobCommand::Oob,
            "shared",
            4
        ),
        Err(StaticOobMarkerError::Oob(OobResolution::MissingCountry))
    ));
    assert!(matches!(
        project_static_oob_markers(
            &units,
            &countries,
            &map,
            "AAA",
            OobCommand::SetOob,
            "shared",
            4
        ),
        Err(StaticOobMarkerError::Oob(
            OobResolution::NoExplicitFact { .. }
        ))
    ));
}
#[test]
#[ignore = "requires installed original HOI4 via HOI4_DIR"]
fn original_fin_explicit_markers_and_ger_conditional_rejection() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let countries = CountryDataset::load(&root, Date(1936, 1, 1)).unwrap();
    let units = UnitsDataset::load_with_workers(&root, 6).unwrap();
    let map = WorldMap::load(&root).unwrap();
    let p = project_static_oob_markers(
        &units,
        &countries,
        &map,
        "FIN",
        OobCommand::SetOob,
        "FIN_1936",
        128,
    )
    .unwrap();
    let OobResolution::Projected(original) =
        units.project_country_oob(&countries, "FIN", OobCommand::SetOob, "FIN_1936")
    else {
        panic!("expected explicit FIN source")
    };
    let reference = original.project_division_placements_on_map(&map);
    assert_eq!(p.source, reference.source());
    assert_eq!(p.rows.len(), reference.placements().len());
    assert!(!p.rows.is_empty());
    for (a, b) in p.rows.iter().zip(reference.placements()) {
        assert_eq!(a.province, b.province());
        assert!(std::ptr::eq(a.declaration, b.declaration()));
        assert!(std::ptr::eq(a.template, b.template()));
    }
    assert_eq!(p.unresolved, reference.unresolved());
    if let Some(u) = p.unresolved.first() {
        assert!(
            original
                .file
                .declarations
                .iter()
                .any(|d| std::ptr::eq(d, u.declaration))
        );
    }
    for key in ["GER_1936", "GER_1936_nsb"] {
        assert!(units.get_oob(key).is_some());
        assert!(matches!(
            project_static_oob_markers(
                &units,
                &countries,
                &map,
                "GER",
                OobCommand::SetOob,
                key,
                128
            ),
            Err(StaticOobMarkerError::Oob(
                OobResolution::NoExplicitFact { .. }
            ))
        ));
    }
    println!(
        "FIN static source {:?}, verified {}, unresolved {}",
        p.source.file_path,
        p.rows.len(),
        p.unresolved.len()
    );
}
