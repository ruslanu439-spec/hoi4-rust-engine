//! Read-only, explicit base/mod file overlay for a caller-selected subtree.
//!
//! Layers are supplied in order; an exact relative file path in a later layer
//! overrides that file from earlier layers. This is a deliberately bounded file
//! resolver, not a reconstruction of the HOI4 launcher or DLC/mod precedence.
//! An explicit subtree-replacement API masks earlier layer entries before
//! merging the selected layer. Descriptors, dependencies, launcher order and
//! game-specific `replace_path` semantics are not inferred.
//! ASCII case variants and file/directory conflicts fail instead of guessing.
//! Root paths are caller-authorized; links/reparse points within them are never
//! followed. Results describe the observed filesystem, not future mutable files.

use crate::script::{self, Entry, Value};
use std::{
    collections::BTreeMap,
    fs,
    io::ErrorKind,
    path::{Component, Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedFile {
    /// Relative to the layer root, not to the selected subtree.
    pub relative: PathBuf,
    /// Canonical source path observed when the index was built.
    pub source: PathBuf,
    /// 0 denotes base data, 1 onward the supplied mod roots in order.
    pub layer: usize,
}

const MAX_DESCRIPTOR_BYTES: usize = 1024 * 1024;

/// Extract ordered, literal top-level `replace_path` declarations only. The
/// structural reader normalizes quoted/unquoted atoms; no variables, paths
/// supplied by other keys, dependency metadata, or game semantics are applied.
/// Repeated entries are retained, and all malformed/unsupported declarations
/// fail instead of partially extracting a descriptor. Only portable relative
/// paths formed from ordinary ASCII filename components are supported.
pub fn parse_descriptor_replace_paths(text: &str) -> Result<Vec<PathBuf>, String> {
    if text.len() > MAX_DESCRIPTOR_BYTES {
        return Err("descriptor exceeds 1 MiB parsing limit".into());
    }
    let mut paths = Vec::new();
    for entry in script::parse(text)? {
        match entry {
            Entry::Assign { key, op, value } if key.eq_ignore_ascii_case("replace_path") => {
                if key != "replace_path" || op != "=" {
                    return Err("unsupported replace_path declaration".into());
                }
                let Value::Atom(value) = value else {
                    return Err("replace_path must be a literal path".into());
                };
                paths.push(portable_descriptor_path(&value)?);
            }
            Entry::Assign { value, .. } => {
                if nested_replace_declaration(&value) {
                    return Err("nested replace_path is unsupported".into());
                }
            }
            Entry::Bare(value) => {
                if matches!(&value, Value::Atom(atom) if atom.eq_ignore_ascii_case("replace_path"))
                    || nested_replace_declaration(&value)
                {
                    return Err("unsupported replace_path declaration".into());
                }
            }
        }
    }
    Ok(paths)
}

fn nested_replace_declaration(value: &Value) -> bool {
    let entries = match value {
        Value::Atom(_) => return false,
        Value::Block(entries) => entries,
        Value::Tagged(tag, entries) => {
            if tag.eq_ignore_ascii_case("replace_path") {
                return true;
            }
            entries
        }
    };
    entries.iter().any(|entry| match entry {
        Entry::Assign { key, value, .. } => {
            key.eq_ignore_ascii_case("replace_path") || nested_replace_declaration(value)
        }
        Entry::Bare(value) => nested_replace_declaration(value),
    })
}

fn portable_descriptor_path(value: &str) -> Result<PathBuf, String> {
    let mut path = PathBuf::new();
    for component in value.split('/') {
        let stem = component
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && matches!(stem.as_bytes()[3], b'1'..=b'9'));
        if component.is_empty()
            || component.trim() != component
            || component.ends_with('.')
            || reserved
            || !component
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b' '))
        {
            return Err(format!("unsupported replace_path literal: {value:?}"));
        }
        path.push(component);
    }
    relative_path(&path)
}

/// Caller-selected layer and directory masks. No launcher metadata is consulted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtreeLayer {
    pub root: PathBuf,
    /// Nonempty root-relative directories; each masks all earlier entries under
    /// it, even when this layer has no corresponding directory.
    pub replace_subtrees: Vec<PathBuf>,
}

#[derive(Debug)]
pub struct LayeredFiles {
    files: Vec<ResolvedFile>,
}

impl LayeredFiles {
    /// Build a sorted index of regular files below `prefix` in all layers.
    /// An empty prefix selects each complete root; a missing subtree is empty.
    /// Missing or invalid roots and unsafe entries are errors, not omissions.
    pub fn build(base: &Path, mods: &[PathBuf], prefix: &Path) -> Result<Self, String> {
        Self::build_ordered(
            base,
            mods.iter().map(|mod_root| (mod_root.as_path(), &[][..])),
            prefix,
        )
    }

    /// Explicit replacement policy, applied in caller-supplied layer order.
    /// For each layer, remove previously resolved files under the supplied
    /// directories and then scan the layer. Later layers may add files again.
    /// Masks disjoint from the selected subtree have no effect; their syntax
    /// is still validated. No files are modified or removed on disk.
    pub fn build_with_subtree_replacements(
        base: &Path,
        layers: &[SubtreeLayer],
        prefix: &Path,
    ) -> Result<Self, String> {
        Self::build_ordered(
            base,
            layers
                .iter()
                .map(|layer| (layer.root.as_path(), layer.replace_subtrees.as_slice())),
            prefix,
        )
    }

    fn build_ordered<'a>(
        base: &'a Path,
        layers: impl IntoIterator<Item = (&'a Path, &'a [PathBuf])>,
        prefix: &Path,
    ) -> Result<Self, String> {
        let prefix = relative_path(prefix)?;
        let mut merged = BTreeMap::new();
        // Store both files and directories so structural and case conflicts
        // across visible layers cannot silently masquerade as an exact override.
        let mut nodes = BTreeMap::new();
        for (layer, (root, replacements)) in
            std::iter::once((base, &[][..])).chain(layers).enumerate()
        {
            let root = directory_root(root)?;
            mask_subtrees(replacements, &prefix, &mut merged, &mut nodes)?;
            scan_layer(&root, &prefix, layer, &mut merged, &mut nodes)?;
        }
        Ok(Self {
            files: merged.into_values().collect(),
        })
    }

    pub fn files(&self) -> &[ResolvedFile] {
        &self.files
    }

    /// An exact indexed-path lookup. Invalid relative paths always fail.
    pub fn get(&self, relative: &Path) -> Result<Option<&ResolvedFile>, String> {
        let relative = relative_path(relative)?;
        Ok(self
            .files
            .binary_search_by(|file| file.relative.cmp(&relative))
            .ok()
            .map(|i| &self.files[i]))
    }
}

fn relative_path(path: &Path) -> Result<PathBuf, String> {
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => {
                if name.to_str().is_none() {
                    return Err(format!("non-UTF-8 relative path: {}", path.display()));
                }
                clean.push(name);
            }
            _ => {
                return Err(format!(
                    "expected a relative path without traversal: {}",
                    path.display()
                ));
            }
        }
    }
    Ok(clean)
}

fn unsafe_link(info: &fs::Metadata) -> bool {
    if info.file_type().is_symlink() {
        return true;
    }
    // Windows junctions and other reparse points must not bypass symlink checks.
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

fn directory_root(path: &Path) -> Result<PathBuf, String> {
    let info = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if unsafe_link(&info) || !info.is_dir() {
        return Err(format!(
            "layer root must be an ordinary directory: {}",
            path.display()
        ));
    }
    fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn checked_entry(root: &Path, relative: &Path) -> Result<Option<(PathBuf, fs::Metadata)>, String> {
    let path = root.join(relative);
    let info = match fs::symlink_metadata(&path) {
        Ok(info) => info,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if unsafe_link(&info) {
        return Err(format!("link/reparse point forbidden: {}", path.display()));
    }
    let source = fs::canonicalize(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !source.starts_with(root) {
        return Err(format!("layer path escapes root: {}", path.display()));
    }
    Ok(Some((source, info)))
}

// All paths reaching this function were constructed from valid normal components.
fn register_node(
    nodes: &mut BTreeMap<String, (PathBuf, bool)>,
    relative: &Path,
    directory: bool,
) -> Result<(), String> {
    if relative.as_os_str().is_empty() {
        return Ok(());
    }
    let key = relative
        .to_str()
        .ok_or_else(|| format!("non-UTF-8 relative path: {}", relative.display()))?
        .to_ascii_lowercase();
    if let Some((prior, prior_directory)) = nodes.get(&key) {
        if prior != relative || *prior_directory != directory {
            return Err(format!(
                "ambiguous relative path: {} versus {}",
                prior.display(),
                relative.display()
            ));
        }
    } else {
        nodes.insert(key, (relative.to_owned(), directory));
    }
    Ok(())
}

fn register_directory_path(
    nodes: &mut BTreeMap<String, (PathBuf, bool)>,
    path: &Path,
) -> Result<(), String> {
    let mut ancestor = PathBuf::new();
    for component in path.components() {
        ancestor.push(component.as_os_str());
        register_node(nodes, &ancestor, true)?;
    }
    Ok(())
}

fn folded_path(path: &Path) -> PathBuf {
    // Every caller has already checked UTF-8 with relative_path.
    PathBuf::from(
        path.to_str()
            .expect("validated UTF-8 path")
            .to_ascii_lowercase(),
    )
}

fn mask_subtrees(
    replacements: &[PathBuf],
    prefix: &Path,
    merged: &mut BTreeMap<PathBuf, ResolvedFile>,
    nodes: &mut BTreeMap<String, (PathBuf, bool)>,
) -> Result<(), String> {
    let folded_prefix = folded_path(prefix);
    let mut masks = Vec::new();
    for path in replacements {
        let path = relative_path(path)?;
        if path.as_os_str().is_empty() {
            return Err("replacement subtree must not be empty".into());
        }
        let folded = folded_path(&path);
        if !folded.starts_with(&folded_prefix) && !folded_prefix.starts_with(&folded) {
            continue;
        }
        // In particular, reject mismatched case when the queried subtree is
        // missing from every real layer (no prior node to detect it).
        if !path.starts_with(prefix) && !prefix.starts_with(&path) {
            return Err(format!("ambiguous replacement subtree: {}", path.display()));
        }
        register_directory_path(nodes, &path)?;
        masks.push(path);
    }
    if masks.is_empty() {
        return Ok(());
    }

    merged.retain(|path, _| !masks.iter().any(|mask| path.starts_with(mask)));
    nodes.retain(|_, (path, _)| {
        !masks
            .iter()
            .any(|mask| path.starts_with(mask) && path != mask)
    });
    // Restore all explicit directory masks after removing descendants. This
    // also preserves a nested replacement marker under an enclosing mask.
    for mask in &masks {
        register_directory_path(nodes, mask)?;
    }
    Ok(())
}

fn scan_layer(
    root: &Path,
    prefix: &Path,
    layer: usize,
    merged: &mut BTreeMap<PathBuf, ResolvedFile>,
    nodes: &mut BTreeMap<String, (PathBuf, bool)>,
) -> Result<(), String> {
    // Check every ancestor of the subtree before walking it. Canonicalizing
    // just the final path would miss a junction that points back inside root.
    let mut relative = PathBuf::new();
    for part in prefix.components() {
        relative.push(part.as_os_str());
        let Some((_, info)) = checked_entry(root, &relative)? else {
            return Ok(());
        };
        if !info.is_dir() {
            return Err(format!(
                "subtree component is not a directory: {}",
                relative.display()
            ));
        }
        register_node(nodes, &relative, true)?;
    }
    let mut pending = vec![relative];
    while let Some(dir) = pending.pop() {
        let dir_path = root.join(&dir);
        for entry in fs::read_dir(&dir_path).map_err(|e| format!("{}: {e}", dir_path.display()))? {
            let entry = entry.map_err(|e| format!("{}: {e}", dir_path.display()))?;
            let relative = relative_path(&dir.join(entry.file_name()))?;
            let Some((source, info)) = checked_entry(root, &relative)? else {
                return Err(format!("layer changed during scan: {}", relative.display()));
            };
            register_node(nodes, &relative, info.is_dir())?;
            if info.is_dir() {
                pending.push(relative);
            } else if info.is_file() {
                merged.insert(
                    relative.clone(),
                    ResolvedFile {
                        relative,
                        source,
                        layer,
                    },
                );
            } else {
                return Err(format!(
                    "unsupported non-regular entry: {}",
                    relative.display()
                ));
            }
        }
    }
    Ok(())
}
