use hoi4_data_engine::production::ProductionParameters;

#[test]
fn extracts_only_actual_literal_production_entries() {
    let text = r#"
        -- NDefines = { NProduction = { BASE_FACTORY_SPEED=999 } }
        --[=[ NDefines = { NProduction = { BASE_FACTORY_SPEED=777 } } ]=]
        NDefines = {
            NOther = {
                strange = "NProduction = { }",
                other = [[} NProduction = {]],
                nested = { x = (2 * 3), { a = 1 } },
            },
            NProduction = {
                BASE_FACTORY_SPEED = 4,
                BASE_FACTORY_SPEED_MIL = 3.5,
                EXTRA_NUMERIC_FIELD = -2.5e-2,
                OBSERVED_ZERO = 0,
            },
        }
    "#;
    let p = ProductionParameters::from_text(text).unwrap();
    assert_eq!(p.get("BASE_FACTORY_SPEED"), Some(4.0));
    assert_eq!(p.get("BASE_FACTORY_SPEED_MIL"), Some(3.5));
    assert_eq!(p.get("EXTRA_NUMERIC_FIELD"), Some(-0.025));
    assert_eq!(p.get("OBSERVED_ZERO"), Some(0.0));
    assert_eq!(p.get("BASE_FACTORY_SPEED_NAV"), None);
    assert_eq!(p.values().len(), 4);
}

#[test]
fn rejects_ambiguous_or_dynamic_production_configuration() {
    for malformed in [
        "NDefines={NProduction={A=1,A=2}}",
        "NDefines={NProduction={A=1},NProduction={A=2}}",
        "NDefines={NProduction={A=2*3}}",
        "NDefines={NProduction={A=some_variable}}",
        "NDefines={NProduction={A=1e309}}",
        "NDefines={NProduction={A=1 B=2}}",
        "NDefines={NProduction={['A']=2}}",
        "NDefines={NProduction={A=1}} NDefines.NProduction.A=2",
        "NDefines={NProduction={A=1},['NProduction']={A=2}}",
        "NDefines={NProduction={A=1},NOther={ x = (2 } }}",
        "NDefines={NProduction={A=1}} --[=[ unterminated",
        "NDefines={NGame={}}",
        "NDefines={NProduction={A=3.5",
    ] {
        assert!(
            ProductionParameters::from_text(malformed).is_err(),
            "accepted {malformed}"
        );
    }
}

#[test]
fn bounds_input_and_nesting() {
    let oversized = " ".repeat(4 * 1024 * 1024 + 1);
    assert!(ProductionParameters::from_text(&oversized).is_err());
    let too_deep = format!(
        "NDefines={{NOther={}{}{},NProduction={{A=1}}}}",
        "{".repeat(129),
        "1",
        "}".repeat(129)
    );
    assert!(ProductionParameters::from_text(&too_deep).is_err());
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn literal_production_parameters_from_original() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let p = ProductionParameters::load(&root.join("common/defines/00_defines.lua")).unwrap();
    assert_eq!(p.values().len(), 70);
    for (key, expected) in [
        ("BASE_FACTORY_SPEED", 4.0),
        ("BASE_FACTORY_SPEED_MIL", 3.5),
        ("BASE_FACTORY_SPEED_NAV", 2.0),
        ("POWERED_FACTORY_SPEED_MIL", 4.5),
        ("BASE_FACTORY_START_EFFICIENCY_FACTOR", 10.0),
        ("BASE_FACTORY_MAX_EFFICIENCY_FACTOR", 50.0),
        ("MAX_MIL_FACTORIES_PER_LINE", 150.0),
        ("MAX_CIV_FACTORIES_PER_LINE", 15.0),
        ("DEFAULT_MAX_NAV_FACTORIES_PER_LINE", 10.0),
        ("RESOURCE_TO_ENERGY_COEFFICIENT", 9.0),
        ("LICENSE_EQUIPMENT_BASE_SPEED", -0.25),
    ] {
        assert_eq!(p.get(key), Some(expected), "{key}");
    }
    assert_eq!(p.get("UNOBSERVED_PARAMETER"), None);
}
