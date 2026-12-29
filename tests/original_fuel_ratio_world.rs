use hoi4_data_engine::{
    effects::HaltReason,
    history::Date,
    runtime::{RuntimeAction, RuntimeWorld},
    script::{Entry, Value, parse},
    triggers::Truth,
};
use std::{fs, path::PathBuf};
fn exact_setter(entries: &[Entry], expected: &str) -> usize {
    let matches: Vec<_> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e,Entry::Assign{key,..} if key=="set_fuel_ratio"))
        .collect();
    assert_eq!(matches.len(), 1);
    let (index, entry) = matches[0];
    assert!(
        matches!(entry,Entry::Assign{key,op,value:Value::Atom(ratio)} if key=="set_fuel_ratio" && op=="=" && ratio==expected)
    );
    index
}
#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_ger_jap_ratio_setters_project_in_atomic_world_without_capacity_inference() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").unwrap());
    let ger = parse(&fs::read_to_string(root.join("history/countries/GER - Germany.txt")).unwrap())
        .unwrap();
    let jap = parse(&fs::read_to_string(root.join("history/countries/JAP - Japan.txt")).unwrap())
        .unwrap();
    let ger = std::slice::from_ref(&ger[exact_setter(&ger, "0.8")]);
    let jap = std::slice::from_ref(&jap[exact_setter(&jap, "1.0")]);
    let mut w = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    // The loader has not evaluated the original setters automatically.
    for (tag, fuel) in [("GER", 123.5), ("JAP", 789.0)] {
        let country = &mut w.countries.get_mut(tag).unwrap().triggers.country;
        assert_eq!(country.fuel_ratio, None);
        country.fuel = Some(fuel); // explicit caller observations, no capacity inferred
    }
    let guard = parse(
        "if={limit={fuel_ratio>0.79 fuel_ratio<0.81 JAP={fuel_ratio>0.99}} set_global_flag=both_ratio_observations}",
    )
    .unwrap();
    let invalid = parse("set_fuel_ratio=1.1").unwrap();
    // Earlier original assignments invalidate quantities only on commit.
    let e = w
        .execute_literal_scoped_batch(&[
            RuntimeAction::Country("GER", ger),
            RuntimeAction::Country("JAP", jap),
            RuntimeAction::Country("GER", &guard),
            RuntimeAction::Country("GER", &invalid),
        ])
        .unwrap_err();
    assert_eq!(
        (e.block, e.path, e.reason),
        (3, vec![0], HaltReason::UnsupportedNumericValue)
    );
    assert_eq!(w.countries["GER"].triggers.country.fuel, Some(123.5));
    assert_eq!(w.countries["JAP"].triggers.country.fuel, Some(789.0));
    assert_eq!(w.countries["GER"].triggers.country.fuel_ratio, None);
    assert_eq!(w.countries["JAP"].triggers.country.fuel_ratio, None);
    assert!(!w.global_flags.contains_key("both_ratio_observations"));
    let r = w
        .execute_literal_scoped_batch(&[
            RuntimeAction::Country("GER", ger),
            RuntimeAction::Country("JAP", jap),
            RuntimeAction::Country("GER", &guard),
        ])
        .unwrap();
    assert_eq!(
        r.iter().map(|r| r.applied).collect::<Vec<_>>(),
        vec![1, 1, 1]
    );
    assert_eq!(w.countries["GER"].triggers.country.fuel_ratio, Some(0.8));
    assert_eq!(w.countries["JAP"].triggers.country.fuel_ratio, Some(1.0));
    for tag in ["GER", "JAP"] {
        assert_eq!(w.countries[tag].triggers.country.fuel, None);
        assert_eq!(
            w.eval_country(tag, &parse("has_fuel>0").unwrap()),
            Truth::Unknown
        );
    }
    assert_eq!(w.global_flags.get("both_ratio_observations"), Some(&true));
    // Even reapplying the same ratio cannot certify a separately observed
    // amount without explicit capacity information.
    w.countries.get_mut("GER").unwrap().triggers.country.fuel = Some(100.0);
    w.execute_batch(&[RuntimeAction::Country("GER", ger)])
        .unwrap();
    assert_eq!(w.countries["GER"].triggers.country.fuel, None);
}
