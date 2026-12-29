use hoi4_data_engine::{
    effects::{ExplicitIntegerVariableDraw, HaltReason, IntegerDrawPreviewError, RuntimeFacts},
    on_actions::{
        IntegerDrawPulsePreviewError, Period, PlanError, PreviewError, PulseCatalog, PulseScope,
    },
    triggers::Scope,
};
#[test]
fn exact_scope_draw_and_all_blocks_are_verified_without_default_rng() {
    let mut p = PulseCatalog::default();
    p.add_text("pulse.txt","on_actions={on_daily_GER={effect={set_variable={x=1}} effect={set_variable_to_random={var=r min=1 max=100 integer=yes} if={limit={check_variable={r=42}} add_to_variable={x=1}}}}}").unwrap();
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("GER".into());
    let scope = PulseScope::Country("GER".into());
    let d = ExplicitIntegerVariableDraw {
        block: 1,
        entry: 0,
        variable: "r".into(),
        min: 1,
        max: 100,
        value: 42,
    };
    let result = p
        .preview_with_explicit_integer_draws(0, &scope, &f, &[d.clone()])
        .unwrap();
    assert_eq!(result.applied, 3);
    assert_eq!(result.projected.variables["x"], 2.);
    assert_eq!(result.draws, vec![d]);
    assert!(f.variables.is_empty());
    assert!(matches!(
        p.preview_with_explicit_integer_draws(0, &PulseScope::Country("FRA".into()), &f, &[]),
        Err(IntegerDrawPulsePreviewError::Plan(PlanError::ScopeMismatch))
    ));
    assert!(matches!(
        p.preview_with_explicit_integer_draws(0, &scope, &f, &[]),
        Err(IntegerDrawPulsePreviewError::Draw {
            member: Some(1),
            error: IntegerDrawPreviewError::MissingDraw { block: 1, entry: 0 }
        })
    ));
    assert!(matches!(
        p.preview(0, &scope, &f),
        Err(PreviewError::Halt {
            reason: HaltReason::UnsupportedEffect,
            ..
        })
    ));
}
#[test]
#[ignore = "requires original installed HOI4_DIR"]
fn exact_original_monthly_ins_draw_preview_uses_caller_witness_only() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let path = root.join("common/on_actions/16_taog_on_actions.txt");
    let mut p = PulseCatalog::default();
    p.add_text(&path, &std::fs::read_to_string(&path).unwrap())
        .unwrap();
    let ids: Vec<_> = p
        .declarations()
        .iter()
        .enumerate()
        .filter(|(_, d)| d.hook.period == Period::Monthly && d.hook.tag.as_deref() == Some("INS"))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(ids.len(), 1);
    let id = ids[0];
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("INS".into());
    f.triggers
        .country
        .completed_focuses
        .insert("INS_the_three_year_plan".into(), true);
    f.triggers
        .country
        .flags
        .insert("INS_three_year_plan_capped".into(), false);
    let v = "INS_the_three_year_plan_modifier_production_speed_buildings_factor";
    f.variables.insert(v.into(), 0.25);
    let draw = ExplicitIntegerVariableDraw {
        block: 0,
        entry: 0,
        variable: "INS_random_seed".into(),
        min: 1,
        max: 100,
        value: 42,
    };
    let scope = PulseScope::Country("INS".into());
    let result = p
        .preview_with_explicit_integer_draws(id, &scope, &f, &[draw.clone()])
        .unwrap();
    assert_eq!(result.applied, 2);
    assert_eq!(result.projected.variables[v], 0.26);
    assert_eq!(result.projected.variables["INS_random_seed"], 42.);
    assert_eq!(result.draws, vec![draw]);
    assert_eq!(f.variables[v], 0.25);
    assert!(!f.variables.contains_key("INS_random_seed"));
    assert!(p.preview(id, &scope, &f).is_err());
}
