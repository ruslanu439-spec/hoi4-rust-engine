use hoi4_data_engine::production::{
    Catalog, CreditProgress, LineCredit, ProductionBook, ProductionBookError, ProductionKey,
};

fn key(country: &str, equipment: &str) -> ProductionKey {
    ProductionKey {
        country: country.into(),
        equipment: equipment.into(),
    }
}

fn setup_book() -> ProductionBook {
    let mut book = ProductionBook::new(0);
    book.observe_initial_stock(key("AAA", "train"), 10).unwrap();
    book.observe_initial_stock(key("BBB", "train"), 0).unwrap();
    for (name, country, cost) in [
        ("a", "AAA", 70_000),
        ("b", "AAA", 70_000),
        ("c", "BBB", 50_000),
    ] {
        book.add_line(
            name,
            key(country, "train"),
            CreditProgress::from_observed_effective_cost(cost, 0).unwrap(),
        )
        .unwrap();
    }
    book
}

#[test]
fn split_and_combined_allocations_match_with_separate_explicit_stock_keys() {
    let mut split = setup_book();
    let first = split
        .apply_slice(
            1,
            &[
                LineCredit {
                    line: "b",
                    credit_milli: 40_000,
                },
                LineCredit {
                    line: "a",
                    credit_milli: 70_000,
                },
                LineCredit {
                    line: "c",
                    credit_milli: 10_000,
                },
            ],
        )
        .unwrap();
    assert_eq!(first.stock[&key("AAA", "train")].added, 1);
    assert_eq!(first.stock[&key("BBB", "train")].added, 0);
    let second = split
        .apply_slice(
            2,
            &[
                LineCredit {
                    line: "c",
                    credit_milli: 90_000,
                },
                LineCredit {
                    line: "a",
                    credit_milli: 1_000,
                },
                LineCredit {
                    line: "b",
                    credit_milli: 100_000,
                },
            ],
        )
        .unwrap();
    assert_eq!(second.stock[&key("AAA", "train")].added, 2);
    assert_eq!(second.stock[&key("BBB", "train")].added, 2);
    assert_eq!(split.stock_count(&key("AAA", "train")), Some(13));
    assert_eq!(split.stock_count(&key("BBB", "train")), Some(2));
    assert_eq!(split.stock_count(&key("CCC", "train")), None);
    assert_eq!(split.line("a").unwrap().residual_milli(), 1_000);
    let mut combined = setup_book();
    combined
        .apply_slice(
            2,
            &[
                LineCredit {
                    line: "a",
                    credit_milli: 71_000,
                },
                LineCredit {
                    line: "b",
                    credit_milli: 140_000,
                },
                LineCredit {
                    line: "c",
                    credit_milli: 100_000,
                },
            ],
        )
        .unwrap();
    assert_eq!(split, combined);
}

#[test]
fn missing_or_duplicate_observations_and_allocations_are_rejected_without_mutation() {
    let mut book = ProductionBook::new(0);
    let a = key("AAA", "train");
    let b = key("BBB", "train");
    book.observe_initial_stock(a.clone(), 0).unwrap();
    book.add_line(
        "a",
        a.clone(),
        CreditProgress::from_observed_effective_cost(1, 0).unwrap(),
    )
    .unwrap();
    book.add_line(
        "b",
        b.clone(),
        CreditProgress::from_observed_effective_cost(1, 0).unwrap(),
    )
    .unwrap();
    let before = book.clone();
    assert!(matches!(
        book.observe_initial_stock(a.clone(), 10),
        Err(ProductionBookError::DuplicateStock { .. })
    ));
    assert!(matches!(
        book.add_line(
            "a",
            b.clone(),
            CreditProgress::from_observed_effective_cost(1, 0).unwrap()
        ),
        Err(ProductionBookError::DuplicateLine { .. })
    ));
    assert_eq!(book, before);
    let both = [
        LineCredit {
            line: "a",
            credit_milli: 1,
        },
        LineCredit {
            line: "b",
            credit_milli: 1,
        },
    ];
    assert!(matches!(
        book.apply_slice(1, &both),
        Err(ProductionBookError::MissingStock { .. })
    ));
    assert_eq!(book, before);
    assert_eq!(book.stock_count(&b), None);

    book.observe_initial_stock(b, 0).unwrap();
    let before = book.clone();
    for credits in [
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
                credit_milli: 1,
            },
        ],
        vec![
            LineCredit {
                line: "a",
                credit_milli: 1,
            },
            LineCredit {
                line: "unknown",
                credit_milli: 1,
            },
        ],
    ] {
        assert!(book.apply_slice(1, &credits).is_err());
        assert_eq!(book, before);
    }
    assert!(matches!(
        book.apply_slice(0, &both),
        Err(ProductionBookError::NonMonotonicHour { .. })
    ));
    assert_eq!(book, before);
}

#[test]
fn aggregate_stock_overflow_rolls_back_all_lines_and_clock() {
    let mut book = ProductionBook::new(0);
    let stock = key("AAA", "train");
    let other = key("BBB", "train");
    book.observe_initial_stock(stock.clone(), u64::MAX - 1)
        .unwrap();
    book.observe_initial_stock(other.clone(), 0).unwrap();
    for (line, k) in [("a", stock.clone()), ("b", stock), ("c", other)] {
        book.add_line(
            line,
            k,
            CreditProgress::from_observed_effective_cost(1, 0).unwrap(),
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
                    credit_milli: 1
                },
                LineCredit {
                    line: "b",
                    credit_milli: 1
                },
                LineCredit {
                    line: "c",
                    credit_milli: 3
                },
            ]
        ),
        Err(ProductionBookError::StockOverflow { .. })
    ));
    assert_eq!(book, before);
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
                LineCredit {
                    line: "c",
                    credit_milli: 0
                },
            ]
        ),
        Err(ProductionBookError::StockOverflow { .. })
    ));
    assert_eq!(book, before);
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_raw_train_lines_add_only_explicit_arithmetic_counts() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let catalog = Catalog::load(&root).unwrap();
    let mut book = ProductionBook::new(0);
    let stock = key("GER", "train_equipment_1");
    book.observe_initial_stock(stock.clone(), 3).unwrap();
    for line in ["train-a", "train-b"] {
        book.add_line(
            line,
            stock.clone(),
            CreditProgress::from_catalog_equipment_cost(&catalog, "train_equipment_1", 0).unwrap(),
        )
        .unwrap();
    }
    assert!(matches!(
        book.add_line(
            "wrong",
            key("GER", "other"),
            CreditProgress::from_catalog_equipment_cost(&catalog, "train_equipment_1", 0).unwrap()
        ),
        Err(ProductionBookError::CostIdentityMismatch { .. })
    ));
    book.apply_slice(
        24,
        &[
            LineCredit {
                line: "train-a",
                credit_milli: 70_000,
            },
            LineCredit {
                line: "train-b",
                credit_milli: 50_000,
            },
        ],
    )
    .unwrap();
    book.apply_slice(
        48,
        &[
            LineCredit {
                line: "train-a",
                credit_milli: 1_000,
            },
            LineCredit {
                line: "train-b",
                credit_milli: 90_000,
            },
        ],
    )
    .unwrap();
    assert_eq!(book.stock_count(&stock), Some(6));
    assert_eq!(book.line("train-a").unwrap().residual_milli(), 1_000);
    assert_eq!(book.line("train-b").unwrap().residual_milli(), 0);
    assert_eq!(book.last_hour(), 48);
}
