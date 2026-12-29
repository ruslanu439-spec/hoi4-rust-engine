use hoi4_data_engine::{
    effects::{
        ExplicitIntegerVariableDraw, HaltReason, IntegerDrawPreviewError, RuntimeFacts, execute,
        preview_effect_blocks_with_explicit_integer_draws,
    },
    on_actions::{Period, PulseCatalog},
    script::parse,
    triggers::Scope,
};
fn facts() -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f
}
fn draw(
    block: usize,
    entry: usize,
    variable: &str,
    min: i64,
    max: i64,
    value: i64,
) -> ExplicitIntegerVariableDraw {
    ExplicitIntegerVariableDraw {
        block,
        entry,
        variable: variable.into(),
        min,
        max,
        value,
    }
}

#[test]
fn explicit_draw_preserves_source_order_and_witness_and_default_execute_is_unsupported() {
    let a=parse("set_variable={x=1} set_variable_to_random={var=r min=-3 max=5 integer=yes} if={limit={check_variable={r=-3}} add_to_variable={x=2}} else={add_to_variable={x=10}}").unwrap();
    let b = parse("set_variable_to_random={max=10 integer=yes min=1 var=s} add_to_variable={x=s}")
        .unwrap();
    let mut f = facts();
    let selected = [draw(0, 1, "r", -3, 5, -3), draw(1, 0, "s", 1, 10, 9)];
    let report = execute(&a, &mut f);
    assert_eq!(report.applied, 1);
    assert_eq!(report.halt.unwrap().reason, HaltReason::UnsupportedEffect);
    let base = facts();
    let result =
        preview_effect_blocks_with_explicit_integer_draws(&[&a, &b], &base, &selected).unwrap();
    assert_eq!(result.applied, 5);
    assert_eq!(result.selected_branches, 1);
    assert_eq!(result.draws, selected);
    assert_eq!(result.projected.variables["x"], 12.0);
    assert_eq!(result.projected.variables["r"], -3.0);
    assert_eq!(result.projected.variables["s"], 9.0);
    assert!(base.variables.is_empty());
    assert!(
        matches!(&a[1],hoi4_data_engine::script::Entry::Assign{key,..} if key=="set_variable_to_random")
    );
}

#[test]
fn missing_extra_duplicate_stale_and_out_of_range_draws_are_rejected() {
    let a = parse("set_variable={x=1} set_variable_to_random={var=r min=1 max=100 integer=yes}")
        .unwrap();
    let base = facts();
    let good = draw(0, 1, "r", 1, 100, 42);
    for (draws, expected) in [
        (
            vec![],
            IntegerDrawPreviewError::MissingDraw { block: 0, entry: 1 },
        ),
        (
            vec![good.clone(), good.clone()],
            IntegerDrawPreviewError::DuplicateDraw { block: 0, entry: 1 },
        ),
        (
            vec![good.clone(), draw(0, 0, "x", 1, 100, 42)],
            IntegerDrawPreviewError::UnexpectedDraw { block: 0, entry: 0 },
        ),
        (
            vec![good.clone(), draw(1, 0, "x", 1, 100, 42)],
            IntegerDrawPreviewError::UnexpectedDraw { block: 1, entry: 0 },
        ),
        (
            vec![draw(0, 1, "stale", 1, 100, 42)],
            IntegerDrawPreviewError::WitnessMismatch { block: 0, entry: 1 },
        ),
        (
            vec![draw(0, 1, "r", 1, 99, 42)],
            IntegerDrawPreviewError::WitnessMismatch { block: 0, entry: 1 },
        ),
        (
            vec![draw(0, 1, "r", 1, 100, 100)],
            IntegerDrawPreviewError::OutOfRange { block: 0, entry: 1 },
        ),
        (
            vec![draw(0, 1, "r", 1, 100, 0)],
            IntegerDrawPreviewError::OutOfRange { block: 0, entry: 1 },
        ),
    ] {
        assert_eq!(
            preview_effect_blocks_with_explicit_integer_draws(&[&a], &base, &draws).unwrap_err(),
            expected
        );
        assert!(base.variables.is_empty());
    }
}

#[test]
fn malformed_dynamic_nested_and_later_unsupported_commands_fail_closed() {
    let base = facts();
    for text in [
        "set_variable_to_random={var=r min=1 max=100 integer=no}",
        "set_variable_to_random={var=r min=1 max=100}",
        "set_variable_to_random={var=r min=1 max=1 integer=yes}",
        "set_variable_to_random={var=r min=1 max=100 integer=yes extra=1}",
        "set_variable_to_random={var=r min=1 max=100 integer=yes min=2}",
        "set_variable_to_random={var=ROOT.r min=1 max=100 integer=yes}",
        "set_variable_to_random={var=r min=1.25 max=100 integer=yes}",
        "set_variable_to_random={var=r min=1 max=100 integer=yes tooltip=tt}",
        "set_variable_to_random={var=r min=1 max=1000000 integer=yes}",
        "set_variable_to_random=r",
    ] {
        let source = parse(text).unwrap();
        assert_eq!(
            preview_effect_blocks_with_explicit_integer_draws(
                &[&source],
                &base,
                &[draw(0, 0, "r", 1, 100, 42)]
            )
            .unwrap_err(),
            IntegerDrawPreviewError::InvalidShape { block: 0, entry: 0 },
            "{text}"
        );
    }
    let nested =
        parse("if={limit={always=yes} set_variable_to_random={var=r min=1 max=100 integer=yes}}")
            .unwrap();
    assert!(
        matches!(preview_effect_blocks_with_explicit_integer_draws(&[&nested],&base,&[]),Err(IntegerDrawPreviewError::Halt{block:0,reason:HaltReason::UnsupportedEffect,path}) if path==vec![0,0] || path==vec![0,1])
    );
    let later=parse("set_variable_to_random={var=r min=1 max=100 integer=yes} set_variable={x=2} unsupported=yes").unwrap();
    assert!(
        matches!(preview_effect_blocks_with_explicit_integer_draws(&[&later],&base,&[draw(0,0,"r",1,100,42)]),Err(IntegerDrawPreviewError::Halt{block:0,reason:HaltReason::UnsupportedEffect,path}) if path==vec![2])
    );
    assert!(base.variables.is_empty());
}

#[test]
#[ignore = "requires original HOI4_DIR"]
fn full_original_monthly_ins_uses_explicit_integer_draw_and_increment() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let source = root.join("common/on_actions/16_taog_on_actions.txt");
    let mut catalog = PulseCatalog::default();
    catalog
        .add_text(&source, &std::fs::read_to_string(&source).unwrap())
        .unwrap();
    let (ordinal, d) = catalog
        .declarations()
        .iter()
        .enumerate()
        .find(|(_, d)| d.hook.period == Period::Monthly && d.hook.tag.as_deref() == Some("INS"))
        .unwrap();
    assert!(d.verified_shape());
    assert_eq!(d.effect_members.len(), 2);
    let blocks: Vec<_> = (0..d.effect_members.len())
        .map(|i| catalog.effect_entries(ordinal, i).unwrap())
        .collect();
    let mut f = facts();
    f.triggers.country.tag = Some("INS".into());
    f.triggers
        .country
        .completed_focuses
        .insert("INS_the_three_year_plan".into(), true);
    f.triggers
        .country
        .flags
        .insert("INS_three_year_plan_capped".into(), false);
    let variable = "INS_the_three_year_plan_modifier_production_speed_buildings_factor";
    f.variables.insert(variable.into(), 0.25);
    let draw = draw(0, 0, "INS_random_seed", 1, 100, 42);
    let result =
        preview_effect_blocks_with_explicit_integer_draws(&blocks, &f, &[draw.clone()]).unwrap();
    assert_eq!(result.applied, 2);
    assert_eq!(result.selected_branches, 1);
    assert_eq!(result.draws, vec![draw]);
    assert_eq!(result.projected.variables["INS_random_seed"], 42.0);
    assert_eq!(result.projected.variables[variable], 0.26);
    assert!(!f.variables.contains_key("INS_random_seed"));
    assert_eq!(f.variables[variable], 0.25);
}
