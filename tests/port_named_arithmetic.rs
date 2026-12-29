use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts, execute},
    script::parse,
    triggers::Scope,
};

fn observed(scope: Scope) -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = scope;
    f.variables.insert("x".into(), 1.5);
    f.variables.insert("y".into(), 0.5);
    f
}

#[test]
fn named_arithmetic_reuses_exact_local_fixed_point_operations() {
    for scope in [Scope::Country, Scope::State] {
        let mut f = observed(scope);
        let source = parse("add_to_variable={var=x value=y tooltip=add_tt} subtract_from_variable={value=0.5 tooltip=sub_tt var=x} multiply_variable={var=x value=-2} divide_variable={var=x value=y} add_to_variable={var=x value=x}").unwrap();
        let report = execute(&source, &mut f);
        assert!(report.complete(), "{report:?}");
        assert_eq!(report.applied, 5);
        assert_eq!(f.variables["x"], -12.0);
        assert_eq!(f.variables["y"], 0.5);
        assert!(!f.variables.contains_key("add_tt"));
    }
}

#[test]
fn named_arithmetic_rejects_invalid_fields_without_mutation() {
    for source in [
        "add_to_variable={var=x var=y value=1}",
        "subtract_from_variable={var=x value=1 value=2}",
        "multiply_variable={var=x value=2 tooltip=tt}",
        "divide_variable={var=x value=2 tooltip=tt}",
        "add_to_variable={var=x value=1 tooltip=tt tooltip=tt2}",
        "add_to_variable={var=x value=1 tooltip=ROOT.foo}",
        "add_to_variable={var=x value=1 tooltip={key=tt}}",
        "add_to_variable={var=x value=1 y=2}",
        "add_to_variable={var=x foo=1}",
        "add_to_variable={var=ROOT.x value=1}",
        "add_to_variable={var=x value>1}",
        "add_to_variable={var=x value={foo=1}}",
    ] {
        let mut f = observed(Scope::Country);
        let parsed = parse(source).unwrap();
        let report = execute(&parsed, &mut f);
        assert_eq!(report.applied, 0, "{source}");
        assert_eq!(
            report.halt.unwrap().reason,
            HaltReason::InvalidShape,
            "{source}"
        );
        assert_eq!(f.variables["x"], 1.5);
        assert_eq!(f.variables.len(), 2);
    }
}

#[test]
fn named_arithmetic_preserves_missing_and_inexact_value_halts() {
    for (scope, source, expected) in [
        (
            Scope::Country,
            "add_to_variable={var=x value=ROOT.y}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            "subtract_from_variable={var=x value=var:y}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            "multiply_variable={var=x value=0.1234}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Unknown,
            "add_to_variable={var=x value=1}",
            HaltReason::WrongOrUnknownScope,
        ),
        (
            Scope::Country,
            "add_to_variable={var=missing value=1}",
            HaltReason::MissingVariableValue,
        ),
        (
            Scope::Country,
            "add_to_variable={var=x value=missing}",
            HaltReason::MissingVariableValue,
        ),
        (
            Scope::Country,
            "divide_variable={var=x value=0}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            "divide_variable={var=x value=7}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            "multiply_variable={var=x value=0.001}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            "multiply_variable={var=x value=999999}",
            HaltReason::UnsupportedNumericValue,
        ),
    ] {
        let mut f = observed(scope);
        let parsed = parse(source).unwrap();
        let report = execute(&parsed, &mut f);
        assert_eq!(report.applied, 0, "{source}");
        assert_eq!(report.halt.unwrap().reason, expected, "{source}");
        assert_eq!(f.variables["x"], 1.5);
        assert_eq!(f.variables.len(), 2);
    }
}
