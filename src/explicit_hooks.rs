//! Read-only, caller-selected one-shot hook source. This narrow selector
//! accepts exactly one ordinary effect block and makes no claim about event
//! dispatch, ROOT/FROM semantics, condition eligibility or repetition.
use crate::script::{self, Entry, Value};
use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

/// Maximum selected source file/text bytes, including comments and other members.
pub const MAX_EXPLICIT_HOOK_SOURCE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookSource {
    /// Exact direct relative .txt file under common/on_actions.
    pub path: PathBuf,
    /// Zero-based index of the ordinary on_actions wrapper in the file AST.
    pub root_index: usize,
    /// Zero-based index of the named member inside that wrapper.
    pub member_index: usize,
    /// Literal expected hook identifier; never search another member by name.
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookReadError {
    InvalidSource,
    InvalidName,
    SourceTooLarge,
    Io(String),
    Parse(String),
    MissingRoot,
    InvalidRoot,
    MissingMember,
    WrongHook {
        expected: String,
        actual: String,
    },
    InvalidHookShape,
    /// The same source selector now identifies a different effect AST.
    StaleSource,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ExplicitHook {
    source: HookSource,
    effect: Vec<Entry>,
}

fn normalize_source(mut source: HookSource) -> Result<HookSource, HookReadError> {
    let mut clean = PathBuf::new();
    for component in source.path.components() {
        if let Component::Normal(name) = component {
            clean.push(name);
        } else {
            return Err(HookReadError::InvalidSource);
        }
    }
    if clean.parent() != Some(Path::new("common/on_actions"))
        || !clean
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
    {
        return Err(HookReadError::InvalidSource);
    }
    if !source.name.starts_with("on_")
        || source.name.len() <= 3
        || !source
            .name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(HookReadError::InvalidName);
    }
    source.path = clean;
    Ok(source)
}

impl ExplicitHook {
    /// Strictly select one complete ordinary effect block from supplied text.
    /// No other hook members are combined, skipped, or interpreted. A hook
    /// with multiple members (even if each looks like an effect) is refused.
    pub fn from_text(source: HookSource, text: &str) -> Result<Self, HookReadError> {
        let source = normalize_source(source)?;
        if text.len() > MAX_EXPLICIT_HOOK_SOURCE_BYTES {
            return Err(HookReadError::SourceTooLarge);
        }
        let root = script::parse(text)
            .map_err(HookReadError::Parse)?
            .into_iter()
            .nth(source.root_index)
            .ok_or(HookReadError::MissingRoot)?;
        let Entry::Assign {
            key,
            op,
            value: Value::Block(members),
        } = root
        else {
            return Err(HookReadError::InvalidRoot);
        };
        if key != "on_actions" || op != "=" {
            return Err(HookReadError::InvalidRoot);
        }
        let member = members
            .into_iter()
            .nth(source.member_index)
            .ok_or(HookReadError::MissingMember)?;
        let Entry::Assign { key, op, value } = member else {
            return Err(HookReadError::InvalidHookShape);
        };
        if key != source.name {
            return Err(HookReadError::WrongHook {
                expected: source.name,
                actual: key,
            });
        }
        let Value::Block(mut effects) = value else {
            return Err(HookReadError::InvalidHookShape);
        };
        if op != "=" || effects.len() != 1 {
            return Err(HookReadError::InvalidHookShape);
        }
        let Some(Entry::Assign {
            key,
            op,
            value: Value::Block(effect),
        }) = effects.pop()
        else {
            return Err(HookReadError::InvalidHookShape);
        };
        if key != "effect" || op != "=" {
            return Err(HookReadError::InvalidHookShape);
        }
        Ok(Self { source, effect })
    }

    /// Load only the selected ordinary local UTF-8 file; never enumerate or
    /// search for a different matching declaration.
    pub fn load(root: &Path, source: HookSource) -> Result<Self, HookReadError> {
        let source = normalize_source(source)?;
        let root = fs::canonicalize(root).map_err(|e| HookReadError::Io(e.to_string()))?;
        let directory = root.join("common/on_actions");
        let canonical_directory =
            fs::canonicalize(directory).map_err(|e| HookReadError::Io(e.to_string()))?;
        if !canonical_directory.starts_with(&root) {
            return Err(HookReadError::InvalidSource);
        }
        let absolute = root.join(&source.path);
        let metadata =
            fs::symlink_metadata(&absolute).map_err(|e| HookReadError::Io(e.to_string()))?;
        if !metadata.file_type().is_file() {
            return Err(HookReadError::InvalidSource);
        }
        let canonical = fs::canonicalize(absolute).map_err(|e| HookReadError::Io(e.to_string()))?;
        if canonical.parent() != Some(canonical_directory.as_path()) {
            return Err(HookReadError::InvalidSource);
        }
        // Reject oversize regular files before allocating and also bound the
        // read itself: a concurrent file growth cannot exceed the cap + one
        // sentinel byte. UTF-8 decoding follows the same limit.
        let file = fs::File::open(canonical).map_err(|e| HookReadError::Io(e.to_string()))?;
        let metadata = file
            .metadata()
            .map_err(|e| HookReadError::Io(e.to_string()))?;
        if !metadata.is_file() {
            return Err(HookReadError::InvalidSource);
        }
        if metadata.len() > MAX_EXPLICIT_HOOK_SOURCE_BYTES as u64 {
            return Err(HookReadError::SourceTooLarge);
        }
        let mut bytes = Vec::new();
        file.take((MAX_EXPLICIT_HOOK_SOURCE_BYTES as u64) + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| HookReadError::Io(e.to_string()))?;
        if bytes.len() > MAX_EXPLICIT_HOOK_SOURCE_BYTES {
            return Err(HookReadError::SourceTooLarge);
        }
        let text = String::from_utf8(bytes).map_err(|e| HookReadError::Io(e.to_string()))?;
        Self::from_text(source, &text)
    }

    pub fn source(&self) -> &HookSource {
        &self.source
    }

    /// Exact immediate member index, fixed to zero by this narrow selector.
    pub fn effect_member(&self) -> usize {
        0
    }

    /// The untouched selected AST. The caller must independently establish
    /// its scope and eligibility before applying existing bounded projections.
    pub fn effect_entries(&self) -> &[Entry] {
        &self.effect
    }

    /// Verify the already selected effect AST, not byte identity. Comments
    /// and formatting are irrelevant, but a different selected body is stale.
    pub fn verify_text(&self, text: &str) -> Result<(), HookReadError> {
        let current = Self::from_text(self.source.clone(), text)?;
        if current.effect == self.effect {
            Ok(())
        } else {
            Err(HookReadError::StaleSource)
        }
    }

    pub fn verify_source(&self, root: &Path) -> Result<(), HookReadError> {
        let current = Self::load(root, self.source.clone())?;
        if current.effect == self.effect {
            Ok(())
        } else {
            Err(HookReadError::StaleSource)
        }
    }
}
