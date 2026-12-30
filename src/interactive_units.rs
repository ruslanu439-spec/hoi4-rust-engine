//! Static markers for one explicitly selected original OOB source. These are
//! source declarations, not spawned units, ownership, strength or live locations.
use crate::{
    WorldMap,
    country::CountryDataset,
    units::{
        Declaration, DeclarationKind, DivisionPlacement, DivisionPlacementIndex, OobCommand,
        OobResolution, PlacementIssue, PlacementSource, UnitsDataset, UnresolvedDivisionPlacement,
    },
};

use std::path::Path;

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
    let placements = bounded_oob_placements(units, countries, map, tag, command, key, max_records)?;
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

fn bounded_oob_placements<'a>(
    units: &'a UnitsDataset,
    countries: &'a CountryDataset,
    map: &WorldMap,
    tag: &str,
    command: OobCommand,
    key: &str,
    max_records: usize,
) -> Result<DivisionPlacementIndex<'a>, StaticOobMarkerError<'a>> {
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
    Ok(oob.project_division_placements_on_map(map))
}

/// A sealed source selection, not an actual deployed unit. The immutable
/// borrowed placement remains linked to its exact source and template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectedStaticOobMarker<'a> {
    placement: DivisionPlacement<'a>,
}
impl<'a> SelectedStaticOobMarker<'a> {
    pub fn source(&self) -> PlacementSource<'a> {
        self.placement.source()
    }
    pub fn declaration(&self) -> &'a Declaration {
        self.placement.declaration()
    }
    pub fn template(&self) -> &'a Declaration {
        self.placement.template()
    }
    pub fn province(&self) -> u32 {
        self.placement.province()
    }
    pub fn placement(&self) -> DivisionPlacement<'a> {
        self.placement
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum StaticOobSelectionError<'a> {
    InvalidPath,
    SourceMismatch,
    Projection(StaticOobMarkerError<'a>),
    MissingPath,
    AmbiguousPath,
    Unresolved(PlacementIssue),
}

/// Resolve one exact verified source row. The expected source path is a
/// comparison witness only: no caller-supplied path is ever opened. The raw
/// declaration coordinate is independently resolved by the native placement
/// index; a conditional, duplicate or unverified declaration never selects.
pub fn select_static_oob_marker<'a>(
    units: &'a UnitsDataset,
    countries: &'a CountryDataset,
    map: &WorldMap,
    tag: &str,
    command: OobCommand,
    key: &str,
    expected_source: &Path,
    entry_path: &[usize],
) -> Result<SelectedStaticOobMarker<'a>, StaticOobSelectionError<'a>> {
    use StaticOobSelectionError::*;
    if !(1..=64).contains(&entry_path.len()) {
        return Err(InvalidPath);
    }
    let placements = bounded_oob_placements(
        units,
        countries,
        map,
        tag,
        command,
        key,
        MAX_STATIC_OOB_RECORDS,
    )
    .map_err(Projection)?;
    if placements.source().file_path != expected_source {
        return Err(SourceMismatch);
    }
    let mut unresolved = placements
        .unresolved()
        .iter()
        .filter(|row| row.declaration.path == entry_path);
    if let Some(first) = unresolved.next() {
        if unresolved.next().is_some() || placements.placement_by_path(entry_path).is_some() {
            return Err(AmbiguousPath);
        }
        return Err(Unresolved(first.issue.clone()));
    }
    let placement = placements
        .placement_by_path(entry_path)
        .copied()
        .ok_or(MissingPath)?;
    Ok(SelectedStaticOobMarker { placement })
}
