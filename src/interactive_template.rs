//! Bounded inspection of one explicitly selected static OOB template.
//! All quantities are raw declared requirements, not actual strength, issued
//! equipment, stock, spawned units or inferred equipment variants.
use crate::{
    interactive_units::SelectedStaticOobMarker,
    units::{
        DivisionTemplateRequirements, RequirementSlotIssue, TemplateProjectionError,
        TemplateRequirementIssue, UnitsDataset,
    },
};
use std::{collections::BTreeMap, path::Path};

pub const MAX_TEMPLATE_SLOTS: usize = 256;
pub const MAX_TEMPLATE_NEED_TOKENS: usize = 256;
pub const MAX_SLOT_NEED_TOKENS: usize = 64;
const MAX_PATH_DEPTH: usize = 16;
const MAX_TOKEN_BYTES: usize = 128;
const MAX_SOURCE_PATH_BYTES: usize = 1024;
const MAX_SLOT_ISSUES: usize = 64;
const MAX_TEMPLATE_ISSUES: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaticOobTemplateError {
    Projection(TemplateProjectionError),
    ReportLimit,
}

fn path_ok(path: &[usize]) -> bool {
    (1..=MAX_PATH_DEPTH).contains(&path.len())
}
fn source_ok(path: &Path) -> bool {
    path.to_str()
        .is_some_and(|s| !s.is_empty() && s.len() <= MAX_SOURCE_PATH_BYTES)
}
fn token_ok(token: &str) -> bool {
    token.len() <= MAX_TOKEN_BYTES
}
fn needs_ok(needs: &Option<BTreeMap<String, u64>>, limit: usize) -> bool {
    needs
        .as_ref()
        .is_none_or(|m| m.len() <= limit && m.keys().all(|token| token_ok(token)))
}
fn slot_issue_ok(issue: &RequirementSlotIssue) -> bool {
    match issue {
        RequirementSlotIssue::InvalidEquipmentToken(token)
        | RequirementSlotIssue::DuplicateEquipmentToken(token)
        | RequirementSlotIssue::InvalidEquipmentQuantity(token) => token_ok(token),
        _ => true,
    }
}
fn template_issue_ok(issue: &TemplateRequirementIssue) -> bool {
    match issue {
        TemplateRequirementIssue::UnsupportedLayout { path } => path_ok(path),
        TemplateRequirementIssue::NeedOverflow { token } => token_ok(token),
        _ => true,
    }
}

/// The sealed marker originated in an independently resolved literal OOB row.
/// The native projector revalidates physical membership in this very dataset,
/// including the direct template source. No caller path is opened. Missing or
/// malformed components stay Unknown (`None`), while explicit zero/empty
/// values are preserved. Bounds cap the resulting inspection report, not the
/// size of local source input read by the native definition projector; an
/// oversized report is rejected whole rather than silently truncated.
pub fn inspect_static_oob_template_requirements<'a>(
    units: &'a UnitsDataset,
    selection: &SelectedStaticOobMarker<'a>,
) -> Result<DivisionTemplateRequirements<'a>, StaticOobTemplateError> {
    use StaticOobTemplateError::*;
    if !path_ok(&selection.declaration().path)
        || !source_ok(selection.source().file_path)
        || !token_ok(selection.source().selected_country_tag)
        || !token_ok(selection.source().oob_key)
    {
        return Err(ReportLimit);
    }
    let report = units
        .project_template_requirements(&selection.placement())
        .map_err(Projection)?;
    if !path_ok(report.template_path)
        || report.slots.len() > MAX_TEMPLATE_SLOTS
        || report.issues.len() > MAX_TEMPLATE_ISSUES
        || !report.issues.iter().all(template_issue_ok)
        || !needs_ok(&report.declared_need, MAX_TEMPLATE_NEED_TOKENS)
        || !report.slots.iter().all(|slot| {
            path_ok(&slot.path)
                && slot.token.is_none_or(token_ok)
                && slot.definition.is_none_or(|source| {
                    source_ok(source.file_path) && path_ok(source.declaration_path)
                })
                && slot.issues.len() <= MAX_SLOT_ISSUES
                && slot.issues.iter().all(slot_issue_ok)
                && needs_ok(&slot.declared_need, MAX_SLOT_NEED_TOKENS)
        })
    {
        return Err(ReportLimit);
    }
    Ok(report)
}
