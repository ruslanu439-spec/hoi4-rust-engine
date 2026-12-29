use hoi4_data_engine::{
    history::Date,
    production::{
        Catalog, CreditProgress, FactoryAllocationError, FactoryPoolKey, LineCredit,
        LineFactoryAllocation, ObservedFactoryPool, ProductionBook, ProductionFactoryKind as K,
        ProductionKey,
    },
    runtime::RuntimeWorld,
    triggers::{CountryFacts, Scope, TriggerFacts},
};
fn key(country: &str, equipment: &str) -> ProductionKey {
    ProductionKey {
        country: country.into(),
        equipment: equipment.into(),
    }
}
fn facts(country: &str, military: Option<u32>, naval: Option<u32>) -> TriggerFacts {
    TriggerFacts {
        scope: Scope::Country,
        country: CountryFacts {
            tag: Some(country.into()),
            military_factories: military,
            naval_factories: naval,
            ..Default::default()
        },
        ..Default::default()
    }
}
fn add(book: &mut ProductionBook, name: &str, country: &str, equipment: &str) {
    let k = key(country, equipment);
    book.observe_initial_stock(k.clone(), 0).unwrap();
    book.add_line(
        name,
        k,
        CreditProgress::from_observed_effective_cost(1000, 0).unwrap(),
    )
    .unwrap();
}
fn pool(f: &TriggerFacts, kind: K, usable: u32) -> ObservedFactoryPool {
    ObservedFactoryPool::from_country_facts(f.country.tag.as_deref().unwrap(), f, kind, usable)
        .unwrap()
}

#[test]
fn shared_exact_country_capacity_bounds_assignment_but_never_derives_credit_rate() {
    let f = facts("AAA", Some(5), None);
    let observed = pool(&f, K::Military, 2);
    assert_eq!(observed.observed_count(), 5);
    assert_eq!(observed.usable_count(), 2);
    let mut book = ProductionBook::new(0);
    add(&mut book, "a", "AAA", "item_a");
    add(&mut book, "b", "AAA", "item_b");
    let before = book.clone();
    let credits = [
        LineCredit {
            line: "a",
            credit_milli: 3000,
        },
        LineCredit {
            line: "b",
            credit_milli: 0,
        },
    ];
    assert!(matches!(
        book.apply_observed_factory_credit_slice(
            1,
            &[observed.clone()],
            &[
                LineFactoryAllocation {
                    line: "a",
                    kind: K::Military,
                    assigned: 1
                },
                LineFactoryAllocation {
                    line: "b",
                    kind: K::Military,
                    assigned: 2
                },
            ],
            &credits
        ),
        Err(FactoryAllocationError::AssignedExceedsUsable { .. })
    ));
    assert_eq!(book, before);
    let result = book
        .apply_observed_factory_credit_slice(
            1,
            &[observed],
            &[
                LineFactoryAllocation {
                    line: "b",
                    kind: K::Military,
                    assigned: 1,
                },
                LineFactoryAllocation {
                    line: "a",
                    kind: K::Military,
                    assigned: 1,
                },
            ],
            &credits,
        )
        .unwrap();
    let usage = result.pools[&FactoryPoolKey {
        country: "AAA".into(),
        kind: K::Military,
    }];
    assert_eq!(
        (
            usage.observed_count,
            usage.usable_count,
            usage.assigned_count,
            usage.unassigned_count
        ),
        (5, 2, 2, 0)
    );
    assert_eq!(result.lines["a"].credit_milli, 3000);
    assert_eq!(result.lines["b"].credit_milli, 0);
    assert_eq!(book.stock_count(&key("AAA", "item_a")), Some(3));
    assert_eq!(book.stock_count(&key("AAA", "item_b")), Some(0));
}

#[test]
fn independent_countries_categories_and_errors_are_atomic() {
    let aaa = facts("AAA", Some(1), Some(2));
    let bbb = facts("BBB", Some(1), None);
    let pools = [
        pool(&aaa, K::Military, 1),
        pool(&aaa, K::Naval, 2),
        pool(&bbb, K::Military, 1),
    ];
    let mut book = ProductionBook::new(0);
    add(&mut book, "a", "AAA", "item_a");
    add(&mut book, "b", "AAA", "item_b");
    add(&mut book, "c", "BBB", "item_c");
    let allocations = [
        LineFactoryAllocation {
            line: "a",
            kind: K::Military,
            assigned: 0,
        },
        LineFactoryAllocation {
            line: "b",
            kind: K::Naval,
            assigned: 1,
        },
        LineFactoryAllocation {
            line: "c",
            kind: K::Military,
            assigned: 1,
        },
    ];
    let credits = [
        LineCredit {
            line: "a",
            credit_milli: 0,
        },
        LineCredit {
            line: "b",
            credit_milli: 1000,
        },
        LineCredit {
            line: "c",
            credit_milli: 2000,
        },
    ];
    let before = book.clone();
    // Missing even for explicit zero means no observed usable count.
    assert!(matches!(
        book.apply_observed_factory_credit_slice(1, &pools[1..], &allocations, &credits),
        Err(FactoryAllocationError::MissingPool { .. })
    ));
    let duplicate = [
        pools[0].clone(),
        pools[0].clone(),
        pools[1].clone(),
        pools[2].clone(),
    ];
    assert!(matches!(
        book.apply_observed_factory_credit_slice(1, &duplicate, &allocations, &credits),
        Err(FactoryAllocationError::DuplicatePool { .. })
    ));
    assert!(matches!(
        book.apply_observed_factory_credit_slice(1, &pools, &allocations[..2], &credits),
        Err(FactoryAllocationError::MissingAllocation { .. })
    ));
    assert!(matches!(
        book.apply_observed_factory_credit_slice(
            1,
            &pools,
            &[allocations[0], allocations[0], allocations[2]],
            &credits
        ),
        Err(FactoryAllocationError::DuplicateAllocation { .. })
    ));
    assert!(matches!(
        book.apply_observed_factory_credit_slice(
            1,
            &pools,
            &[
                allocations[0],
                allocations[1],
                LineFactoryAllocation {
                    line: "unknown",
                    kind: K::Military,
                    assigned: 1
                }
            ],
            &credits
        ),
        Err(FactoryAllocationError::UnknownLine { .. })
    ));
    let positive_zero = [
        LineCredit {
            line: "a",
            credit_milli: 1,
        },
        credits[1],
        credits[2],
    ];
    assert!(matches!(
        book.apply_observed_factory_credit_slice(1, &pools, &allocations, &positive_zero),
        Err(FactoryAllocationError::PositiveCreditWithoutFactories { .. })
    ));
    assert!(matches!(
        book.apply_observed_factory_credit_slice(1, &pools, &allocations, &credits[..2]),
        Err(FactoryAllocationError::Production(_))
    ));
    assert_eq!(book, before);
    let result = book
        .apply_observed_factory_credit_slice(1, &pools, &allocations, &credits)
        .unwrap();
    assert_eq!(
        result.pools[&FactoryPoolKey {
            country: "AAA".into(),
            kind: K::Military
        }]
            .unassigned_count,
        1
    );
    assert_eq!(
        result.pools[&FactoryPoolKey {
            country: "AAA".into(),
            kind: K::Naval
        }]
            .unassigned_count,
        1
    );
    assert_eq!(
        result.pools[&FactoryPoolKey {
            country: "BBB".into(),
            kind: K::Military
        }]
            .unassigned_count,
        0
    );
    assert_eq!(book.stock_count(&key("AAA", "item_a")), Some(0));
    assert_eq!(book.stock_count(&key("AAA", "item_b")), Some(1));
    assert_eq!(book.stock_count(&key("BBB", "item_c")), Some(2));
}

#[test]
fn pool_requires_independent_known_count_exact_scope_and_usable_observation() {
    let mut f = facts("AAA", Some(0), None);
    let zero = ObservedFactoryPool::from_country_facts("AAA", &f, K::Military, 0).unwrap();
    assert_eq!(zero.usable_count(), 0);
    assert!(matches!(
        ObservedFactoryPool::from_country_facts("AAA", &f, K::Military, 1),
        Err(FactoryAllocationError::UsableExceedsObserved { .. })
    ));
    assert!(matches!(
        ObservedFactoryPool::from_country_facts("AAA", &f, K::Naval, 0),
        Err(FactoryAllocationError::UnknownObservedCount { .. })
    ));
    assert!(matches!(
        ObservedFactoryPool::from_country_facts("BBB", &f, K::Military, 0),
        Err(FactoryAllocationError::CountryScopeMismatch { .. })
    ));
    assert!(matches!(
        ObservedFactoryPool::from_country_facts("aaa", &f, K::Military, 0),
        Err(FactoryAllocationError::InvalidCountry { .. })
    ));
    f.scope = Scope::State;
    assert!(matches!(
        ObservedFactoryPool::from_country_facts("AAA", &f, K::Military, 0),
        Err(FactoryAllocationError::CountryScopeMismatch { .. })
    ));
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_train_raw_cost_with_independent_synthetic_factory_observations_and_credit() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let catalog = Catalog::load(&root).unwrap();
    let runtime = RuntimeWorld::load(&root, Date(1936, 1, 1)).unwrap();
    let mut f = runtime.countries["GER"].triggers.clone();
    // Original state building declarations do not establish working factories.
    assert_eq!(f.country.military_factories, None);
    assert!(matches!(
        ObservedFactoryPool::from_country_facts("GER", &f, K::Military, 0),
        Err(FactoryAllocationError::UnknownObservedCount { .. })
    ));
    f.country.military_factories = Some(5); // explicit synthetic observed counter
    let observed = ObservedFactoryPool::from_country_facts("GER", &f, K::Military, 2).unwrap();
    let k = key("GER", "train_equipment_1");
    let mut book = ProductionBook::new(0);
    book.observe_initial_stock(k.clone(), 0).unwrap();
    book.add_line(
        "train",
        k.clone(),
        CreditProgress::from_catalog_equipment_cost(&catalog, "train_equipment_1", 0).unwrap(),
    )
    .unwrap();
    assert_eq!(book.line("train").unwrap().unit_cost_milli(), 70_000);
    let receipt = book
        .apply_observed_factory_credit_slice(
            24,
            &[observed],
            &[LineFactoryAllocation {
                line: "train",
                kind: K::Military,
                assigned: 2,
            }],
            &[LineCredit {
                line: "train",
                credit_milli: 140_000,
            }],
        )
        .unwrap();
    assert_eq!(receipt.lines["train"].credit_milli, 140_000);
    assert_eq!(book.stock_count(&k), Some(2));
    assert_eq!(book.line("train").unwrap().residual_milli(), 0);
    assert_eq!(f.country.military_factories, Some(5));
}
