//! Static markers for one explicitly selected original OOB source. These are
//! source declarations, not spawned units, ownership, strength or live locations.
use crate::{
    WorldMap,
    country::CountryDataset,
    units::{
        Declaration, DeclarationKind, OobCommand, OobResolution, PlacementSource, UnitsDataset,
        UnresolvedDivisionPlacement,
    },
};

pub const MAX_STATIC_OOB_RECORDS: usize = 4096;

/// One independently verified literal province and same-source template
/// reference. Names and paths remain source evidence; ownership is unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StaticOobMarker<'a> {
    pub province: u32,
    pub declaration: &'a Declaration,
    pub template: &'a Declaration,
}

/// Source order, including distinct declarations at the same province.
/// Unresolved records are retained rather than presented as zero units.
/// The caller may group markers for display without losing raw paths.
#[derive(Debug, PartialEq, Eq)]
pub struct StaticOobMarkers<'a> {
    pub source: PlacementSource<'a>,
    pub rows: Vec<StaticOobMarker<'a>>,
    pub unresolved: Vec<UnresolvedDivisionPlacement<'a>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum StaticOobMarkerError<'a> {
    InvalidLimit,
    RecordLimit { actual: usize, limit: usize },
    Oob(OobResolution<'a>),
}

/// Accept only the exact caller-selected observed command/token. Neither
/// source alternatives, DLC selection nor deferred country history are
/// evaluated. This adapter never truncates: all direct/conditional division
/// records count against one bounded output limit before placement projection.
/// Display coordinates, if needed, must come from that province's map pixels.
pub fn project_static_oob_markers<'a>(
    units: &'a UnitsDataset,
    countries: &'a CountryDataset,
    map: &WorldMap,
    tag: &str,
    command: OobCommand,
    key: &str,
    max_records: usize,
) -> Result<StaticOobMarkers<'a>, StaticOobMarkerError<'a>> {
    if !(1..=MAX_STATIC_OOB_RECORDS).contains(&max_records) {
        return Err(StaticOobMarkerError::InvalidLimit);
    }
    let oob = match units.project_country_oob(countries, tag, command, key) {
        OobResolution::Projected(oob) => oob,
        other => return Err(StaticOobMarkerError::Oob(other)),
    };
    let actual = oob.explicit_records(DeclarationKind::Division).len()
        + oob.conditional_records(DeclarationKind::Division).len();
    if actual > max_records {
        return Err(StaticOobMarkerError::RecordLimit {
            actual,
            limit: max_records,
        });
    }
    let placements = oob.project_division_placements_on_map(map);
    Ok(StaticOobMarkers {
        source: placements.source(),
        rows: placements
            .placements()
            .iter()
            .map(|record| StaticOobMarker {
                province: record.province(),
                declaration: record.declaration(),
                template: record.template(),
            })
            .collect(),
        unresolved: placements
            .unresolved()
            .iter()
            .map(|record| UnresolvedDivisionPlacement {
                declaration: record.declaration,
                issue: record.issue.clone(),
            })
            .collect(),
    })
}
