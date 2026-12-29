use hoi4_data_engine::production::{
    Catalog, CreditProgress, CreditProgressError, CreditSlice, Kind, ProgressCostBasis,
};

#[test]
fn exact_carry_and_split_vs_combined_observed_credit() {
    let mut split = CreditProgress::from_observed_effective_cost(70_000, 0).unwrap();
    let receipts = split
        .apply_slices(&[
            CreditSlice {
                end_hour: 1,
                credit_milli: 40_000,
            },
            CreditSlice {
                end_hour: 2,
                credit_milli: 100_000,
            },
            CreditSlice {
                end_hour: 3,
                credit_milli: 3_000,
            },
        ])
        .unwrap();
    assert_eq!(receipts[0].completed_in_slice, 0);
    assert_eq!(receipts[0].residual_milli, 40_000);
    assert_eq!(receipts[1].completed_in_slice, 2);
    assert_eq!(receipts[1].residual_milli, 0);
    assert_eq!(receipts[2].completed_in_slice, 0);
    assert_eq!(split.completed_quantity(), 2);
    assert_eq!(split.residual_milli(), 3_000);
    assert_eq!(split.last_hour(), 3);
    assert!(matches!(
        split.cost_basis(),
        ProgressCostBasis::CallerObservedEffective
    ));
    let mut combined = CreditProgress::from_observed_effective_cost(70_000, 0).unwrap();
    combined
        .apply_slice(CreditSlice {
            end_hour: 3,
            credit_milli: 143_000,
        })
        .unwrap();
    assert_eq!(split, combined);
}

#[test]
fn monotonic_and_overflow_rejections_are_atomic() {
    assert_eq!(
        CreditProgress::from_observed_effective_cost(0, 0),
        Err(CreditProgressError::ZeroCost)
    );
    let mut progress = CreditProgress::from_observed_effective_cost(12_345, 10).unwrap();
    let receipt = progress
        .apply_slice(CreditSlice {
            end_hour: 11,
            credit_milli: 0,
        })
        .unwrap();
    assert_eq!(receipt.completed_in_slice, 0);
    assert_eq!(progress.last_hour(), 11);
    let before = progress.clone();
    assert!(matches!(
        progress.apply_slice(CreditSlice {
            end_hour: 10,
            credit_milli: 123
        }),
        Err(CreditProgressError::NonMonotonicHour { .. })
    ));
    assert_eq!(progress, before);
    assert!(matches!(
        progress.apply_slices(&[
            CreditSlice {
                end_hour: 12,
                credit_milli: 12_346
            },
            CreditSlice {
                end_hour: 12,
                credit_milli: 12_346
            },
        ]),
        Err(CreditProgressError::NonMonotonicHour { .. })
    ));
    assert_eq!(progress, before);
    assert!(progress.apply_slices(&[]).unwrap().is_empty());
    assert_eq!(progress, before);

    // Residual + credit can exceed u64 but an exactly representable result
    // should survive a wider intermediate, not silently wrap.
    let mut large = CreditProgress::from_observed_effective_cost(u64::MAX, 0).unwrap();
    large
        .apply_slice(CreditSlice {
            end_hour: 1,
            credit_milli: u64::MAX - 1,
        })
        .unwrap();
    large
        .apply_slice(CreditSlice {
            end_hour: 2,
            credit_milli: u64::MAX,
        })
        .unwrap();
    assert_eq!(large.completed_quantity(), 1);
    assert_eq!(large.residual_milli(), u64::MAX - 1);

    let mut full = CreditProgress::from_observed_effective_cost(1, 0).unwrap();
    full.apply_slice(CreditSlice {
        end_hour: 1,
        credit_milli: u64::MAX,
    })
    .unwrap();
    let before = full.clone();
    assert_eq!(
        full.apply_slice(CreditSlice {
            end_hour: 2,
            credit_milli: 1
        }),
        Err(CreditProgressError::CompletedQuantityOverflow)
    );
    assert_eq!(full, before);
}

#[test]
fn requires_single_positive_direct_catalog_cost_and_preserves_provenance() {
    let catalog = Catalog::from_text(
        Kind::Equipment,
        "fixture.txt",
        "equipments={exact={build_cost_ic=12.345} child={archetype=exact} zero={build_cost_ic=0} duplicate={build_cost_ic=2 build_cost_ic=2}}",
    );
    let progress = CreditProgress::from_catalog_equipment_cost(&catalog, "exact", 5).unwrap();
    assert_eq!(progress.unit_cost_milli(), 12_345);
    assert!(
        matches!(progress.cost_basis(), ProgressCostBasis::CatalogRawEquipment { id, source_path, raw_literal } if id == "exact" && source_path == "fixture.txt" && raw_literal == "12.345")
    );
    assert!(matches!(
        CreditProgress::from_catalog_equipment_cost(&catalog, "child", 0),
        Err(CreditProgressError::UnavailableDeclaredCost)
    ));
    assert!(matches!(
        CreditProgress::from_catalog_equipment_cost(&catalog, "duplicate", 0),
        Err(CreditProgressError::UnavailableDeclaredCost)
    ));
    assert!(matches!(
        CreditProgress::from_catalog_equipment_cost(&catalog, "zero", 0),
        Err(CreditProgressError::ZeroCost)
    ));
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_train_raw_cost_with_explicit_synthetic_credit_slices() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let catalog = Catalog::load(&root).unwrap();
    let mut progress =
        CreditProgress::from_catalog_equipment_cost(&catalog, "train_equipment_1", 0).unwrap();
    assert_eq!(progress.unit_cost_milli(), 70_000);
    assert!(
        matches!(progress.cost_basis(), ProgressCostBasis::CatalogRawEquipment { id, source_path, raw_literal } if id == "train_equipment_1" && source_path.ends_with("trains.txt") && raw_literal == "70")
    );
    progress
        .apply_slices(&[
            CreditSlice {
                end_hour: 24,
                credit_milli: 50_000,
            },
            CreditSlice {
                end_hour: 48,
                credit_milli: 90_000,
            },
            CreditSlice {
                end_hour: 72,
                credit_milli: 1_000,
            },
        ])
        .unwrap();
    assert_eq!(progress.completed_quantity(), 2);
    assert_eq!(progress.residual_milli(), 1_000);
}
