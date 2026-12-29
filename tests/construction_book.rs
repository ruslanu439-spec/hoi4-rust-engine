use hoi4_data_engine::production::{
    Catalog, ConstructionBook, ConstructionCost, ConstructionCostBasis, ConstructionError,
    ConstructionKey, LineCredit,
};

fn key(state: u32, building: &str) -> ConstructionKey {
    ConstructionKey {
        state,
        building: building.into(),
    }
}
fn setup() -> ConstructionBook {
    let mut book = ConstructionBook::new(0, 5_000);
    book.observe_initial_count(key(7, "road"), 1).unwrap();
    book.observe_initial_count(key(7, "warehouse"), 0).unwrap();
    book.add_line(
        "a",
        key(7, "road"),
        3,
        ConstructionCost::from_observed_effective(1_000).unwrap(),
    )
    .unwrap();
    book.add_line(
        "b",
        key(7, "warehouse"),
        1,
        ConstructionCost::from_observed_effective(2_500).unwrap(),
    )
    .unwrap();
    book
}

#[test]
fn bounded_target_carry_and_split_vs_combined_exact_accounting() {
    let mut split = setup();
    let first = split
        .apply_slice(
            1,
            &[
                LineCredit {
                    line: "b",
                    credit_milli: 1_000,
                },
                LineCredit {
                    line: "a",
                    credit_milli: 1_500,
                },
            ],
        )
        .unwrap();
    assert_eq!(first.budget_used_milli, 2_500);
    assert_eq!(first.lines["a"].after_count, 2);
    assert_eq!(first.lines["a"].credit.residual_milli, 500);
    assert_eq!(first.lines["a"].remaining_target_credit_milli, 500);
    assert_eq!(first.lines["b"].after_count, 0);
    assert_eq!(first.lines["b"].remaining_target_credit_milli, 1_500);
    let second = split
        .apply_slice(
            2,
            &[
                LineCredit {
                    line: "a",
                    credit_milli: 500,
                },
                LineCredit {
                    line: "b",
                    credit_milli: 1_500,
                },
            ],
        )
        .unwrap();
    assert_eq!(second.remaining_budget_milli, 500);
    assert_eq!(split.count(&key(7, "road")), Some(3));
    assert_eq!(split.count(&key(7, "warehouse")), Some(1));
    assert_eq!(split.count(&key(8, "road")), None);
    assert_eq!(split.line("a").unwrap().residual_milli(), 0);
    assert_eq!(split.line("b").unwrap().remaining_target_credit_milli(), 0);
    let mut combined = setup();
    combined
        .apply_slice(
            2,
            &[
                LineCredit {
                    line: "a",
                    credit_milli: 2_000,
                },
                LineCredit {
                    line: "b",
                    credit_milli: 2_500,
                },
            ],
        )
        .unwrap();
    assert_eq!(combined, split);
}

#[test]
fn invalid_identity_target_allocation_time_and_overshoot_are_atomic() {
    let mut book = setup();
    let before = book.clone();
    assert!(matches!(
        book.observe_initial_count(key(7, "road"), 2),
        Err(ConstructionError::DuplicateCount { .. })
    ));
    let cost = ConstructionCost::from_observed_effective(1_000).unwrap();
    assert!(matches!(
        book.add_line("other", key(8, "road"), 2, cost.clone()),
        Err(ConstructionError::UnknownCount { .. })
    ));
    assert!(matches!(
        book.add_line("a", key(7, "road"), 2, cost.clone()),
        Err(ConstructionError::DuplicateLine { .. })
    ));
    assert!(matches!(
        book.add_line("other", key(7, "road"), 2, cost.clone()),
        Err(ConstructionError::DuplicateTarget { .. })
    ));
    assert_eq!(book, before);
    for allocations in [
        vec![LineCredit {
            line: "a",
            credit_milli: 1,
        }],
        vec![
            LineCredit {
                line: "a",
                credit_milli: 1,
            },
            LineCredit {
                line: "a",
                credit_milli: 2,
            },
        ],
        vec![
            LineCredit {
                line: "a",
                credit_milli: 1,
            },
            LineCredit {
                line: "unknown",
                credit_milli: 2,
            },
        ],
    ] {
        assert!(book.apply_slice(1, &allocations).is_err());
        assert_eq!(book, before);
    }
    assert!(matches!(
        book.apply_slice(
            1,
            &[
                LineCredit {
                    line: "a",
                    credit_milli: 1
                },
                LineCredit {
                    line: "b",
                    credit_milli: 2_501
                },
            ]
        ),
        Err(ConstructionError::TargetOvershoot { .. })
    ));
    assert!(matches!(
        book.apply_slice(
            0,
            &[
                LineCredit {
                    line: "a",
                    credit_milli: 1
                },
                LineCredit {
                    line: "b",
                    credit_milli: 1
                },
            ]
        ),
        Err(ConstructionError::NonMonotonicHour { .. })
    ));
    assert_eq!(book, before);

    let mut small = ConstructionBook::new(0, 10);
    small.observe_initial_count(key(1, "road"), 2).unwrap();
    assert!(matches!(
        small.add_line("invalid", key(1, "road"), 1, cost.clone()),
        Err(ConstructionError::InvalidTarget { .. })
    ));
    small.add_line("a", key(1, "road"), 3, cost).unwrap();
    let before = small.clone();
    assert!(matches!(
        small.apply_slice(
            1,
            &[LineCredit {
                line: "a",
                credit_milli: 11
            }]
        ),
        Err(ConstructionError::InsufficientBudget { .. })
    ));
    assert_eq!(small, before);
}

#[test]
fn shared_budget_overflow_and_target_limit_near_u64_max() {
    assert_eq!(
        ConstructionCost::from_observed_effective(0),
        Err(ConstructionError::ZeroCost)
    );
    let mut book = ConstructionBook::new(0, u64::MAX);
    for (line, state) in [("a", 1), ("b", 2)] {
        let k = key(state, "road");
        book.observe_initial_count(k.clone(), 0).unwrap();
        book.add_line(
            line,
            k,
            1,
            ConstructionCost::from_observed_effective(u64::MAX).unwrap(),
        )
        .unwrap();
    }
    let before = book.clone();
    assert!(matches!(
        book.apply_slice(
            1,
            &[
                LineCredit {
                    line: "a",
                    credit_milli: u64::MAX
                },
                LineCredit {
                    line: "b",
                    credit_milli: 1
                },
            ]
        ),
        Err(ConstructionError::BudgetOverflow)
    ));
    assert_eq!(book, before);

    let mut boundary = ConstructionBook::new(0, 2);
    let k = key(7, "road");
    boundary
        .observe_initial_count(k.clone(), u64::MAX - 1)
        .unwrap();
    boundary
        .add_line(
            "a",
            k.clone(),
            u64::MAX,
            ConstructionCost::from_observed_effective(1).unwrap(),
        )
        .unwrap();
    boundary
        .apply_slice(
            1,
            &[LineCredit {
                line: "a",
                credit_milli: 1,
            }],
        )
        .unwrap();
    assert_eq!(boundary.count(&k), Some(u64::MAX));
    let before = boundary.clone();
    assert!(matches!(
        boundary.apply_slice(
            2,
            &[LineCredit {
                line: "a",
                credit_milli: 1
            }]
        ),
        Err(ConstructionError::TargetOvershoot { .. })
    ));
    assert_eq!(boundary, before);
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_infrastructure_direct_cost_and_reject_level_dependent_rail_raw_cost() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let catalog = Catalog::load(&root).unwrap();
    let cost = ConstructionCost::from_catalog_building_base(&catalog, "infrastructure").unwrap();
    assert_eq!(cost.unit_cost_milli(), 6_000_000);
    assert!(
        matches!(cost.basis(),ConstructionCostBasis::CatalogRawBuilding{id,source_path,raw_literal} if id=="infrastructure" && source_path.ends_with("00_buildings.txt") && raw_literal=="6000")
    );
    assert!(matches!(
        ConstructionCost::from_catalog_building_base(&catalog, "rail_way"),
        Err(ConstructionError::RawLevelExtraPresentOrUnresolved)
    ));
    let mut book = ConstructionBook::new(0, 20_000_000);
    let k = key(64, "infrastructure");
    // All counts and credits below are synthetic caller observations.
    book.observe_initial_count(k.clone(), 1).unwrap();
    book.add_line("infra", k.clone(), 3, cost).unwrap();
    book.apply_slice(
        24,
        &[LineCredit {
            line: "infra",
            credit_milli: 5_000_000,
        }],
    )
    .unwrap();
    book.apply_slice(
        48,
        &[LineCredit {
            line: "infra",
            credit_milli: 7_000_000,
        }],
    )
    .unwrap();
    assert_eq!(book.count(&k), Some(3));
    assert_eq!(book.remaining_budget_milli(), 8_000_000);
}
