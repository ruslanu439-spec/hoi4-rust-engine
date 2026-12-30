use hoi4_data_engine::{
    Province, Raster, WorldMap,
    country::{CountryDataset, read_country_snapshot},
    history::Date,
    interactive_template::{StaticOobTemplateError, inspect_static_oob_template_requirements},
    interactive_units::select_static_oob_marker,
    units::*,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

fn map() -> WorldMap {
    WorldMap {
        provinces: BTreeMap::from([(
            1,
            Province {
                id: 1,
                rgb: [1, 1, 1],
                kind: "land".into(),
                coastal: false,
                terrain: "plains".into(),
                continent: 1,
            },
        )]),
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
fn fixture(template: &str, defs: &str) -> (CountryDataset, UnitsDataset) {
    let mut c = CountryDataset::default();
    c.snapshots.insert(
        "AAA".into(),
        read_country_snapshot("oob=chosen", Date(1936, 1, 1)).unwrap(),
    );
    let mut u = UnitsDataset::default();
    u.history.insert(
        "chosen".into(),
        parse_history_file("chosen.txt".into(), template).unwrap(),
    );
    u.definition_files.insert(
        "defs".into(),
        parse_definitions_file("defs.txt".into(), defs).unwrap(),
    );
    u.definitions_attempted = 1;
    (c, u)
}

#[test]
fn exact_row_and_partial_components_never_infer_strength_or_stock() {
    let (c, u) = fixture(
        "division_template={name=A regiments={one={x=0 y=0}}} division_template={name=B regiments={two={x=0 y=0}}} units={division={location=1 division_template=A} division={location=1 division_template=B}}",
        "sub_units={one={manpower=10 need={eq=0}} two={manpower=20}}",
    );
    let m = map();
    let a = select_static_oob_marker(
        &u,
        &c,
        &m,
        "AAA",
        OobCommand::Oob,
        "chosen",
        Path::new("chosen.txt"),
        &[2, 0],
    )
    .unwrap();
    let b = select_static_oob_marker(
        &u,
        &c,
        &m,
        "AAA",
        OobCommand::Oob,
        "chosen",
        Path::new("chosen.txt"),
        &[2, 1],
    )
    .unwrap();
    let ra = inspect_static_oob_template_requirements(&u, &a).unwrap();
    let rb = inspect_static_oob_template_requirements(&u, &b).unwrap();
    assert_eq!(ra, u.project_template_requirements(&a.placement()).unwrap());
    assert_eq!(rb, u.project_template_requirements(&b.placement()).unwrap());
    assert_eq!(ra.declared_manpower, Some(10));
    assert_eq!(ra.declared_need, Some(BTreeMap::from([("eq".into(), 0)])));
    assert_eq!(rb.declared_manpower, Some(20));
    assert_eq!(rb.declared_need, None);
    assert_eq!(
        rb.slots[0].issues,
        [RequirementSlotIssue::Need(PlacementFieldIssue::Missing)]
    );
    assert_ne!(ra.template_path, rb.template_path);
    assert!(matches!(
        inspect_static_oob_template_requirements(&UnitsDataset::default(), &a),
        Err(StaticOobTemplateError::Projection(
            TemplateProjectionError::ForeignPlacement
        ))
    ));
}

#[test]
fn bounded_report_rejects_excess_slots_and_equipment_tokens() {
    let layout = (0..257)
        .map(|i| format!("one={{x=0 y={i}}}"))
        .collect::<Vec<_>>()
        .join(" ");
    let t = format!(
        "division_template={{name=A regiments={{{layout}}}}} units={{division={{location=1 division_template=A}}}}"
    );
    let (c, u) = fixture(&t, "sub_units={one={manpower=1 need={eq=1}}}");
    let m = map();
    let s = select_static_oob_marker(
        &u,
        &c,
        &m,
        "AAA",
        OobCommand::Oob,
        "chosen",
        Path::new("chosen.txt"),
        &[1, 0],
    )
    .unwrap();
    assert!(matches!(
        inspect_static_oob_template_requirements(&u, &s),
        Err(StaticOobTemplateError::ReportLimit)
    ));
    let need = (0..65)
        .map(|i| format!("eq{i}=1"))
        .collect::<Vec<_>>()
        .join(" ");
    let def = format!("sub_units={{one={{manpower=1 need={{{need}}}}}}}");
    let (c, u) = fixture(
        "division_template={name=A regiments={one={x=0 y=0}}} units={division={location=1 division_template=A}}",
        &def,
    );
    let s = select_static_oob_marker(
        &u,
        &c,
        &m,
        "AAA",
        OobCommand::Oob,
        "chosen",
        Path::new("chosen.txt"),
        &[1, 0],
    )
    .unwrap();
    assert!(matches!(
        inspect_static_oob_template_requirements(&u, &s),
        Err(StaticOobTemplateError::ReportLimit)
    ));
}

#[test]
#[ignore = "requires installed original HOI4 via HOI4_DIR"]
fn original_fin_exact_row_matches_full_native_template_requirements() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let c = CountryDataset::load(&root, Date(1936, 1, 1)).unwrap();
    let u = UnitsDataset::load_with_workers(&root, 6).unwrap();
    let map = WorldMap::load(&root).unwrap();
    let OobResolution::Projected(oob) =
        u.project_country_oob(&c, "FIN", OobCommand::SetOob, "FIN_1936")
    else {
        panic!("expected direct original FIN")
    };
    let p = oob.project_division_placements_on_map(&map);
    let original = p
        .placements()
        .iter()
        .find(|p| p.declaration().path == [3, 0])
        .unwrap();
    let selection = select_static_oob_marker(
        &u,
        &c,
        &map,
        "FIN",
        OobCommand::SetOob,
        "FIN_1936",
        original.source().file_path,
        &[3, 0],
    )
    .unwrap();
    let report = inspect_static_oob_template_requirements(&u, &selection).unwrap();
    assert_eq!(report, u.project_template_requirements(original).unwrap());
    assert_eq!(selection.province(), 3137);
    assert_eq!(report.declared_manpower, Some(6300));
    assert_eq!(
        report.declared_need,
        Some(BTreeMap::from([
            ("infantry_equipment".into(), 610),
            ("support_equipment".into(), 30)
        ]))
    );
    assert!(report.issues.is_empty());
    assert!(
        report
            .slots
            .iter()
            .all(|slot| slot.issues.is_empty() && slot.definition.is_some())
    );
}
