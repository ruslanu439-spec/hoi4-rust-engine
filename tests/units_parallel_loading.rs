use hoi4_data_engine::{country::CountryDataset, history::Date, units::*};
use std::{fs, path::PathBuf};

#[test]
fn bounded_workers_preserve_every_sorted_source_and_diagnostic() {
    let root = std::env::temp_dir().join(format!("hoi4-units-workers-{}", std::process::id()));
    let h = root.join("history/units");
    let d = root.join("common/units");
    fs::create_dir_all(&h).unwrap();
    fs::create_dir_all(&d).unwrap();
    fs::write(h.join("z.txt"), "units={division={name=Last location=2}}").unwrap();
    fs::write(h.join("a.TXT"), "division_template={name=First}").unwrap();
    fs::write(h.join("bad.txt"), "units={").unwrap();
    fs::write(h.join("bytes.txt"), [0xff, 0xfe]).unwrap();
    fs::write(h.join("ignore.bin"), "invalid{").unwrap();
    fs::create_dir_all(h.join("nested.txt")).unwrap();
    fs::write(d.join("same.txt"), "sub_units={infantry={need={rifle=1}}}").unwrap();
    fs::write(d.join("bad.txt"), "sub_units={").unwrap();
    let serial = UnitsDataset::load(&root).unwrap();
    assert_eq!(serial.history_attempted, 4);
    assert_eq!(serial.definitions_attempted, 2);
    assert_eq!(serial.diagnostics.len(), 3);
    assert_eq!(serial.diagnostics[0].source, h.join("bad.txt"));
    assert_eq!(serial.diagnostics[1].source, h.join("bytes.txt"));
    assert_eq!(serial.diagnostics[2].source, d.join("bad.txt"));
    for workers in [1, 2, 4, 6, 8] {
        assert_eq!(
            UnitsDataset::load_with_workers(&root, workers).unwrap(),
            serial
        );
    }
    assert!(UnitsDataset::load_with_workers(&root, 0).is_err());
    assert!(UnitsDataset::load_with_workers(&root, usize::MAX).is_err());
    let missing = root.join("absent");
    assert_eq!(
        UnitsDataset::load(&missing).unwrap_err(),
        UnitsDataset::load_with_workers(&missing, 4).unwrap_err()
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
#[ignore = "requires installed original HOI4 via HOI4_DIR"]
fn original_full_dataset_and_explicit_oob_choices() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let serial = UnitsDataset::load(&root).unwrap();
    let countries = CountryDataset::load(&root, Date(1936, 1, 1)).unwrap();
    let candidate = UnitsDataset::load_with_workers(&root, 4).unwrap();
    assert_eq!(serial, candidate);
    let mut choices = 0;
    let mut projected = 0;
    for (tag, snapshot) in &countries.snapshots {
        for command in OobCommand::ALL {
            let Some(key) = snapshot.explicit.get(command.key()) else {
                continue;
            };
            choices += 1;
            let a = serial.project_country_oob(&countries, tag, command, key);
            let b = candidate.project_country_oob(&countries, tag, command, key);
            assert_eq!(a, b);
            if let (OobResolution::Projected(a), OobResolution::Projected(b)) = (a, b) {
                projected += 1;
                assert!(std::ptr::eq(a.file, serial.get_oob(key).unwrap()));
                assert!(std::ptr::eq(b.file, candidate.get_oob(key).unwrap()));
                for d in KINDS {
                    for record in b.explicit_records(d).iter().chain(b.conditional_records(d)) {
                        assert!(
                            b.file
                                .declarations
                                .iter()
                                .any(|exact| std::ptr::eq(exact, *record))
                        );
                    }
                }
            }
        }
    }
    assert_eq!(
        (
            serial.history_attempted,
            serial.definitions_attempted,
            choices,
            projected
        ),
        (609, 45, 101, 89)
    );
}
const KINDS: [DeclarationKind; 10] = [
    DeclarationKind::DivisionTemplate,
    DeclarationKind::ColonialTemplate,
    DeclarationKind::Division,
    DeclarationKind::Fleet,
    DeclarationKind::TaskForce,
    DeclarationKind::Ship,
    DeclarationKind::AirBase,
    DeclarationKind::AirEquipment,
    DeclarationKind::SubUnitDefinition,
    DeclarationKind::InstantEffect,
];
