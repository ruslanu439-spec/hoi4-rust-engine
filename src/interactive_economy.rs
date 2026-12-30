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
