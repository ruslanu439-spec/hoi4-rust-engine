//! Read-only interactive economy fact inspection. Current canonical
//! observations, exact producer buckets, and their source identity are
//! independent of original declared buildings/resources and scenario ledgers.
use crate::{
    effects::RuntimeFacts,
    production::Catalog,
    runtime::RuntimeWorld,
    triggers::Scope,
    units::{DeclaredEquipmentArchetype, EquipmentIdentityError, EquipmentNeedMapper},
};
use std::collections::BTreeSet;

pub const MAX_EQUIPMENT_BUCKET_QUERIES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EquipmentBucketQuery<'a> {
    pub equipment: &'a str,
    pub producer: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EquipmentBucketInspection<'a> {
    pub producer: String,
    /// Exact variant and its independently verified raw archetype relation.
    /// This is source identity, not a claim of inventory or availability.
    pub equipment: DeclaredEquipmentArchetype<'a>,
    /// None is unknown, not an empty bucket.
    pub quantity: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CountryEconomyInspection<'a> {
    pub tag: String,
    pub manpower: Option<u64>,
    pub total_factories: Option<u32>,
    pub civilian_factories: Option<u32>,
    pub military_factories: Option<u32>,
    pub naval_factories: Option<u32>,
    pub research_slots: Option<u32>,
    pub divisions: Option<u32>,
    pub fuel: Option<f64>,
    pub fuel_ratio: Option<f64>,
    /// Only explicitly selected exact type/producer pairs, in caller order.
    pub buckets: Vec<EquipmentBucketInspection<'a>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EconomyInspectionError {
    InvalidCountryTag {
        tag: String,
    },
    MissingOrInvalidCountry {
        tag: String,
    },
    TooManyBuckets {
        requested: usize,
        limit: usize,
    },
    DuplicateBucket {
        equipment: String,
        producer: String,
    },
    UnverifiedEquipment {
        equipment: String,
        error: EquipmentIdentityError,
    },
    InvalidObservedFuel,
    InvalidObservedFuelRatio,
}
impl std::fmt::Display for EconomyInspectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for EconomyInspectionError {}

fn canonical_country<'a>(
    world: &'a RuntimeWorld,
    tag: &str,
) -> Result<&'a RuntimeFacts, EconomyInspectionError> {
    if tag.len() != 3
        || !tag
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        || !tag.bytes().any(|b| b.is_ascii_uppercase())
    {
        return Err(EconomyInspectionError::InvalidCountryTag { tag: tag.into() });
    }
    world
        .countries
        .get(tag)
        .filter(|facts| {
            facts.triggers.scope == Scope::Country
                && facts.triggers.country.tag.as_deref() == Some(tag)
        })
        .ok_or_else(|| EconomyInspectionError::MissingOrInvalidCountry { tag: tag.into() })
}

/// Inspect independent current canonical scalar observations, without needing
/// an equipment catalog. Unknown fields stay None; no sum, ratio, output,
/// working factory count, recruitable pool or deployment is derived.
pub fn inspect_country_economy_facts(
    world: &RuntimeWorld,
    tag: &str,
) -> Result<CountryEconomyInspection<'static>, EconomyInspectionError> {
    let facts = &canonical_country(world, tag)?.triggers.country;
    if facts
        .fuel
        .is_some_and(|value| !value.is_finite() || value < 0.0)
    {
        return Err(EconomyInspectionError::InvalidObservedFuel);
    }
    if facts
        .fuel_ratio
        .is_some_and(|value| !value.is_finite() || !(0.0..=1.0).contains(&value))
    {
        return Err(EconomyInspectionError::InvalidObservedFuelRatio);
    }
    Ok(CountryEconomyInspection {
        tag: tag.into(),
        manpower: facts.manpower,
        total_factories: facts.total_factories,
        civilian_factories: facts.civilian_factories,
        military_factories: facts.military_factories,
        naval_factories: facts.naval_factories,
        research_slots: facts.research_slots,
        divisions: facts.divisions,
        fuel: facts.fuel,
        fuel_ratio: facts.fuel_ratio,
        buckets: Vec::new(),
    })
}

/// Inspect bounded caller-selected exact producer buckets in addition to the
/// scalar facts. Canonical recipient and producer identities and concrete
/// equipment type are verified. No wildcard producer, category fallback,
/// aggregation, budget, or production ledger synchronization is implied.
/// Both supplied inputs remain immutable; failures return no partial report.
pub fn inspect_country_economy<'a>(
    world: &RuntimeWorld,
    catalog: &'a Catalog,
    tag: &str,
    queries: &[EquipmentBucketQuery<'_>],
) -> Result<CountryEconomyInspection<'a>, EconomyInspectionError> {
    use EconomyInspectionError::*;
    if queries.len() > MAX_EQUIPMENT_BUCKET_QUERIES {
        return Err(TooManyBuckets {
            requested: queries.len(),
            limit: MAX_EQUIPMENT_BUCKET_QUERIES,
        });
    }
    let mut report: CountryEconomyInspection<'a> = inspect_country_economy_facts(world, tag)?;
    if queries.is_empty() {
        return Ok(report);
    }
    let recipient = canonical_country(world, tag)?;
    let mut seen = BTreeSet::new();
    let mut mapper = EquipmentNeedMapper::new(catalog);
    report.buckets.reserve(queries.len());
    for query in queries {
        canonical_country(world, query.producer)?;
        if !seen.insert((query.equipment, query.producer)) {
            return Err(DuplicateBucket {
                equipment: query.equipment.into(),
                producer: query.producer.into(),
            });
        }
        let equipment = mapper
            .declared_archetype(query.equipment)
            .map_err(|error| UnverifiedEquipment {
                equipment: query.equipment.into(),
                error,
            })?;
        report.buckets.push(EquipmentBucketInspection {
            producer: query.producer.into(),
            equipment,
            quantity: recipient.equipment_stock_bucket(query.equipment, query.producer),
        });
    }
    Ok(report)
}
/// An independent caller-confirmed arithmetic scenario, not the current
/// original/runtime stockpile. One exact concrete equipment line, fixed raw
/// cost, independent explicit starting count, credit budget and clock. No map
/// movement, producer bucket or factory observation is consumed or modified.
#[derive(Debug)]
pub struct InteractiveProductionScenario {
    key: crate::production::ProductionKey,
    archetype: String,
    start_hour: u64,
    initial_stock: u64,
    initial_budget_milli: u64,
    economy: crate::production::ObservedEconomyBook,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteractiveProductionStatus {
    pub country: String,
    pub equipment: String,
    pub archetype: String,
    pub cost_basis: crate::production::ProgressCostBasis,
    pub unit_cost_milli: u64,
    pub start_hour: u64,
    pub hour: u64,
    pub initial_stock: u64,
    pub stock: u64,
    pub initial_budget_milli: u64,
    pub remaining_budget_milli: u64,
    pub completed: u64,
    pub residual_milli: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteractiveProductionReceipt {
    pub credit: crate::production::CreditReceipt,
    pub stock: crate::production::CountReceipt,
    pub remaining_budget_milli: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InteractiveProductionError {
    Unconfirmed,
    Identity(EconomyInspectionError),
    UnverifiedEquipment(EquipmentIdentityError),
    Cost(crate::production::CreditProgressError),
    Book(crate::production::ProductionBookError),
    Economy(crate::production::ObservedEconomyError),
}

impl std::fmt::Display for InteractiveProductionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for InteractiveProductionError {}

impl InteractiveProductionScenario {
    const LINE: &'static str = "selected-equipment";

    /// The caller explicitly confirms that these independent *scenario*
    /// starting counts, budget and hour are intentional. Existing canonical
    /// observations are not copied, even when known. The selected country and
    /// concrete equipment identity are immutable for this scenario.
    pub fn start(
        world: &RuntimeWorld,
        catalog: &Catalog,
        country: &str,
        equipment: &str,
        start_hour: u64,
        initial_stock: u64,
        observed_budget_milli: u64,
        confirmed: bool,
    ) -> Result<Self, InteractiveProductionError> {
        use crate::production::{
            ConstructionBook, CreditProgress, ObservedEconomyBook, ObservedManpowerBook,
            ProductionBook, ProductionKey,
        };
        use InteractiveProductionError::*;
        if !confirmed {
            return Err(Unconfirmed);
        }
        canonical_country(world, country).map_err(Identity)?;
        let relation = crate::units::declared_equipment_archetype(catalog, equipment)
            .map_err(UnverifiedEquipment)?;
        let progress = CreditProgress::from_catalog_equipment_cost(catalog, equipment, start_hour)
            .map_err(Cost)?;
        let key = ProductionKey {
            country: country.into(),
            equipment: equipment.into(),
        };
        let mut production = ProductionBook::new(start_hour);
        production
            .observe_initial_stock(key.clone(), initial_stock)
            .map_err(Book)?;
        production
            .add_line(Self::LINE, key.clone(), progress)
            .map_err(Book)?;
        let economy = ObservedEconomyBook::new(
            production,
            ConstructionBook::new(start_hour, 0),
            ObservedManpowerBook::default(),
            observed_budget_milli,
        )
        .map_err(Economy)?;
        Ok(Self {
            key,
            archetype: relation.archetype.id.into(),
            start_hour,
            initial_stock,
            initial_budget_milli: observed_budget_milli,
            economy,
        })
    }

    /// The caller confirms the supplied credit amount for this strictly later
    /// scenario hour. Zero is an explicit choice, never inferred from elapsed
    /// time. All failures leave stock, line progress, budget and clock unchanged.
    pub fn advance(
        &mut self,
        end_hour: u64,
        explicit_credit_milli: u64,
        confirmed: bool,
    ) -> Result<InteractiveProductionReceipt, InteractiveProductionError> {
        use InteractiveProductionError::*;
        if !confirmed {
            return Err(Unconfirmed);
        }
        let receipt = self
            .economy
            .apply_credit_slice(
                end_hour,
                &[crate::production::LineCredit {
                    line: Self::LINE,
                    credit_milli: explicit_credit_milli,
                }],
                &[],
            )
            .map_err(Economy)?;
        Ok(InteractiveProductionReceipt {
            credit: receipt.production.lines[Self::LINE],
            stock: receipt.production.stock[&self.key],
            remaining_budget_milli: receipt.remaining_equipment_budget_milli,
        })
    }

    pub fn status(&self) -> InteractiveProductionStatus {
        let line = self
            .economy
            .production()
            .line(Self::LINE)
            .expect("scenario line invariant");
        InteractiveProductionStatus {
            country: self.key.country.clone(),
            equipment: self.key.equipment.clone(),
            archetype: self.archetype.clone(),
            cost_basis: line.cost_basis().clone(),
            unit_cost_milli: line.unit_cost_milli(),
            start_hour: self.start_hour,
            hour: self.economy.last_hour(),
            initial_stock: self.initial_stock,
            stock: self
                .economy
                .production()
                .stock_count(&self.key)
                .expect("scenario known stock invariant"),
            initial_budget_milli: self.initial_budget_milli,
            remaining_budget_milli: self.economy.remaining_equipment_budget_milli(),
            completed: line.completed_quantity(),
            residual_milli: line.residual_milli(),
        }
    }
}
