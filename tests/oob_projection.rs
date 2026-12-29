use hoi4_data_engine::{
    country::{CountryDataset, read_country_snapshot},
    history::Date,
    units::{
        DeclarationAtom, DeclarationKind as K, OobCommand, OobResolution, UnitDiagnostic,
        UnitsDataset, parse_history_file,
    },
};

fn add_country(c: &mut CountryDataset, tag: &str, text: &str) {
    c.snapshots.insert(
        tag.to_owned(),
        read_country_snapshot(text, Date(1936, 1, 1)).unwrap(),
    );
}

#[test]
fn projects_caller_selected_scope_without_inventing_active_units() {
    let mut countries = CountryDataset::default();
    add_country(
        &mut countries,
        "AAA",
        "oob=shared set_oob=alternate if={set_air_oob=conditional}",
    );
    add_country(&mut countries, "BBB", "oob=shared");
    let mut units = UnitsDataset::default();
    units.history.insert(
        "shared".into(),
        parse_history_file("shared.txt".into(), "division_template={name=Foo regiments={infantry={x=0 y=0}}} units={division={name=One location=1 location=2 division_template=Foo} fleet={name=Navy naval_base=3 task_force={location=4 ship={name=Boat definition=destroyer}}}} if={limit={has_dlc=x} units={division={name=Conditional location=3}}} air_wings={7={fighter={owner=BBB amount=42}}} instant_effect={create_unit={location=7}}").unwrap(),
    );
    let OobResolution::Projected(p) =
        units.project_country_oob(&countries, "AAA", OobCommand::Oob, "shared")
    else {
        panic!("expected explicit projection");
    };
    assert_eq!(p.country_tag, "AAA");
    assert_eq!(p.key, "shared");
    assert_eq!(p.explicit_records(K::DivisionTemplate).len(), 1);
    assert_eq!(p.explicit_records(K::Division).len(), 1);
    assert_eq!(p.conditional_records(K::Division).len(), 1);
    assert_eq!(p.explicit_records(K::Fleet).len(), 1);
    assert_eq!(p.explicit_records(K::TaskForce).len(), 1);
    assert_eq!(p.explicit_records(K::Ship).len(), 1);
    assert_eq!(
        p.explicit_records(K::AirEquipment)[0].owner.as_deref(),
        Some("BBB")
    );
    assert_eq!(p.explicit_records(K::AirEquipment)[0].amount, Some(42));
    assert_eq!(p.deferred_effects.len(), 1);
    assert!(p.explicit_records(K::InstantEffect).is_empty());
    assert_eq!(p.country_deferred["if"], 1);
    assert_eq!(
        p.file
            .observe_atom(p.explicit_records(K::Division)[0], "location"),
        Some(DeclarationAtom::Ambiguous),
    );
    assert_eq!(
        p.file
            .observe_atom(p.explicit_records(K::Division)[0], "division_template"),
        Some(DeclarationAtom::Literal("Foo")),
    );
    assert_eq!(
        p.file
            .observe_atom(p.explicit_records(K::Division)[0], "owner"),
        Some(DeclarationAtom::Missing),
    );
    for declaration in &p.file.declarations {
        assert!(p.file.entry_at(&declaration.path).is_some());
    }
    // OOB file tokens need not start with the country tag; sharing is explicit.
    assert!(matches!(
        units.project_country_oob(&countries, "BBB", OobCommand::Oob, "shared"),
        OobResolution::Projected(_)
    ));
    assert!(matches!(
        units.project_country_oob(&countries, "AAA", OobCommand::SetOob, "shared"),
        OobResolution::KeyMismatch {
            explicit_key: "alternate"
        }
    ));
    assert!(matches!(
        units.project_country_oob(&countries, "AAA", OobCommand::Oob, "Shared"),
        OobResolution::KeyMismatch {
            explicit_key: "shared"
        }
    ));
    assert!(
        matches!(units.project_country_oob(&countries, "AAA", OobCommand::SetAirOob, "conditional"), OobResolution::NoExplicitFact { deferred } if deferred.get("if") == Some(&1))
    );
}

#[test]
fn distinguishes_absence_bad_scope_unresolved_and_ambiguous_sources() {
    let mut countries = CountryDataset::default();
    add_country(
        &mut countries,
        "AAA",
        "oob=missing set_air_oob=unreadable set_naval_oob=ambig",
    );
    add_country(&mut countries, "BBB", "oob=ambig");
    add_country(&mut countries, "CCC", "oob=../invalid");
    add_country(&mut countries, "DDD", "oob=shared");
    countries
        .errors
        .push("DDD - duplicate.txt: duplicate tag DDD".into());
    countries
        .errors
        .push("EEE - unreadable.txt: parsing failed".into());
    let mut units = UnitsDataset::default();
    units.history.insert(
        "ambig".into(),
        parse_history_file("ambig.txt".into(), "units={}").unwrap(),
    );
    units.diagnostics.push(UnitDiagnostic {
        source: "unreadable.txt".into(),
        error: "parse failed".into(),
    });
    units.diagnostics.push(UnitDiagnostic {
        source: "ambig.txt".into(),
        error: "duplicate file token ambig".into(),
    });
    assert!(matches!(
        units.project_country_oob(&countries, "AAA", OobCommand::Oob, "missing"),
        OobResolution::MissingFile {
            explicit_key: "missing"
        }
    ));
    assert!(matches!(
        units.project_country_oob(&countries, "AAA", OobCommand::SetAirOob, "unreadable"),
        OobResolution::UnresolvedFile {
            indexed_file: false,
            ..
        }
    ));
    assert!(matches!(
        units.project_country_oob(&countries, "AAA", OobCommand::SetNavalOob, "ambig"),
        OobResolution::UnresolvedFile {
            indexed_file: true,
            ..
        }
    ));
    assert!(matches!(
        units.project_country_oob(&countries, "CCC", OobCommand::Oob, "../invalid"),
        OobResolution::InvalidKey { .. }
    ));
    assert!(matches!(
        units.project_country_oob(&countries, "DDD", OobCommand::Oob, "shared"),
        OobResolution::CountryHistoryUnresolved {
            indexed_snapshot: true,
            ..
        }
    ));
    assert!(matches!(
        units.project_country_oob(&countries, "EEE", OobCommand::Oob, "shared"),
        OobResolution::CountryHistoryUnresolved {
            indexed_snapshot: false,
            ..
        }
    ));
    assert!(matches!(
        units.project_country_oob(&countries, "aaa", OobCommand::Oob, "missing"),
        OobResolution::MissingCountry
    ));
    assert!(matches!(
        units.project_country_oob(&countries, "AA", OobCommand::Oob, "missing"),
        OobResolution::InvalidCountryTag
    ));
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_1936_explicit_and_deferred_oob_records() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let countries = CountryDataset::load(&root, Date(1936, 1, 1)).unwrap();
    let units = UnitsDataset::load(&root).unwrap();
    let OobResolution::Projected(p) =
        units.project_country_oob(&countries, "ARG", OobCommand::Oob, "ARG_1936")
    else {
        panic!("ARG explicit OOB should be indexed");
    };
    assert_eq!(p.explicit_records(K::DivisionTemplate).len(), 3);
    assert_eq!(p.explicit_records(K::Division).len(), 8);
    assert!(p.explicit_records(K::Fleet).is_empty());
    assert!(!p.country_deferred.is_empty());
    assert!(matches!(
        units.project_country_oob(
            &countries,
            "ARG",
            OobCommand::SetNavalOob,
            "ARG_1936_naval_mtg"
        ),
        OobResolution::NoExplicitFact { .. }
    ));
    // Germany's variants exist in the catalog, but the conditional DLC choice is unknown.
    assert!(units.get_oob("GER_1936").is_some());
    assert!(units.get_oob("GER_1936_nsb").is_some());
    assert!(matches!(
        units.project_country_oob(&countries, "GER", OobCommand::SetOob, "GER_1936"),
        OobResolution::NoExplicitFact { .. }
    ));
    // An exact cross-tag token is preserved, even when the referenced source is absent.
    assert!(matches!(
        units.project_country_oob(&countries, "ARM", OobCommand::Oob, "AZR_1936"),
        OobResolution::MissingFile {
            explicit_key: "AZR_1936"
        }
    ));
}
