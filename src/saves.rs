//! Read-only inspection and selective restoration of Hearts of Iron IV saves.
//!
//! The seven-byte HOI4 signatures and the text player/date fields are documented by
//! https://docs.rs/crate/hoi4save/0.4.0/source/src/; the leading text fields, including
//! version, were also verified against a locally installed game's generated save.
//! Use `restore_save` for plaintext and single-member ZIP files. Restored facts
//! cover explicit observations only and cannot resume an entire campaign.
use crate::{
    runtime::RuntimeWorld,
    script::{self, Entry, Value},
    triggers::Scope,
};
use std::{
    collections::BTreeSet,
    fmt,
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::Path,
};

const TEXT_MAGIC: &[u8] = b"HOI4txt";
const BINARY_MAGIC: &[u8] = b"HOI4bin";
const PROBE_BYTES: usize = TEXT_MAGIC.len() + 1;
const PREVIEW_BYTES: usize = 8 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveFormat {
    Hoi4Text,
    Hoi4Binary,
    /// During preview, only the signature is checked. Restoration validates the member.
    Zip,
    Unknown,
}

/// Top-level scalars as recorded in a plaintext save; no default values are inferred.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SaveMetadata {
    pub player: Option<String>,
    pub date: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveInspection {
    pub format: SaveFormat,
    /// For text only. A preview may omit fields beyond the leading scalar lines.
    pub metadata: Option<SaveMetadata>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveCompatibility {
    /// The recorded numeric release matches; checksum, DLC, mods and game state are unverified.
    VersionMatches,
    VersionDiffers,
    VersionUnavailable,
    BinaryNotDecoded,
    ZipNotInspected,
    UnknownFormat,
}

/// Parsed Clausewitz syntax, not a loaded/runnable HOI4 campaign.
#[derive(Debug)]
pub struct TextSave {
    pub metadata: SaveMetadata,
    pub entries: Vec<Entry>,
}

#[derive(Debug)]
pub enum SaveError {
    Io(io::Error),
    UnsupportedFormat(SaveFormat),
    SizeLimitExceeded { max_bytes: usize },
    InvalidUtf8,
    MalformedText(String),
    RestoreLimit(&'static str),
    InvalidArchive(&'static str),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "save read failed: {error}"),
            Self::UnsupportedFormat(format) => write!(f, "cannot load {format:?} as HOI4 text"),
            Self::SizeLimitExceeded { max_bytes } => {
                write!(f, "save exceeds the {max_bytes}-byte read limit")
            }
            Self::InvalidUtf8 => f.write_str("HOI4 text payload is not valid UTF-8"),
            Self::MalformedText(error) => write!(f, "invalid HOI4 text structure: {error}"),
            Self::RestoreLimit(what) => write!(f, "save restoration limit exceeded: {what}"),
            Self::InvalidArchive(why) => write!(f, "invalid or unsupported ZIP save: {why}"),
        }
    }
}

impl std::error::Error for SaveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for SaveError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Classify the leading bytes without looking for embedded signatures or at the extension.
pub fn detect_save_format(prefix: &[u8]) -> SaveFormat {
    if prefix.starts_with(TEXT_MAGIC)
        && matches!(prefix.get(TEXT_MAGIC.len()), None | Some(b'\r' | b'\n'))
    {
        SaveFormat::Hoi4Text
    } else if prefix.starts_with(BINARY_MAGIC) {
        SaveFormat::Hoi4Binary
    } else if matches!(
        prefix.get(..4),
        Some(b"PK\x03\x04" | b"PK\x05\x06" | b"PK\x07\x08")
    ) {
        SaveFormat::Zip
    } else {
        SaveFormat::Unknown
    }
}

fn probe(mut reader: impl Read, max_bytes: usize) -> io::Result<Vec<u8>> {
    let mut prefix = Vec::with_capacity(max_bytes);
    reader
        .by_ref()
        .take(max_bytes as u64)
        .read_to_end(&mut prefix)?;
    Ok(prefix)
}

pub fn inspect_save(path: &Path) -> Result<SaveInspection, SaveError> {
    inspect_save_reader(File::open(path)?)
}

/// Classify a stream and inspect only its leading scalar metadata lines for text saves.
pub fn inspect_save_reader(mut reader: impl Read) -> Result<SaveInspection, SaveError> {
    let prefix = probe(&mut reader, PROBE_BYTES)?;
    let format = detect_save_format(&prefix);
    let metadata = if format == SaveFormat::Hoi4Text {
        let payload = (&prefix[TEXT_MAGIC.len()..]).chain(reader);
        let mut input = BufReader::with_capacity(512, payload.take(PREVIEW_BYTES as u64));
        let mut metadata = SaveMetadata::default();
        let mut line = Vec::new();
        let mut consumed = 0;
        loop {
            line.clear();
            let count = input.read_until(b'\n', &mut line)?;
            consumed += count;
            if count == 0 || (consumed == PREVIEW_BYTES && !line.ends_with(b"\n")) {
                break;
            }
            let Ok(line) = std::str::from_utf8(&line) else {
                break;
            };
            // Original HOI4 writes each leading scalar on one line. Stop before treating
            // any following block's contents as header metadata.
            let Ok(items) = script::parse(line) else {
                break;
            };
            match items.as_slice() {
                [] => continue,
                [
                    entry @ Entry::Assign {
                        value: Value::Atom(_),
                        ..
                    },
                ] => {
                    metadata.read_entry(entry);
                    if metadata.player.is_some()
                        && metadata.date.is_some()
                        && metadata.version.is_some()
                    {
                        break;
                    }
                }
                _ => break,
            }
        }
        Some(metadata)
    } else {
        None
    };
    Ok(SaveInspection { format, metadata })
}

impl SaveMetadata {
    fn read_entry(&mut self, entry: &Entry) {
        let Entry::Assign {
            key,
            op,
            value: Value::Atom(value),
        } = entry
        else {
            return;
        };
        if let Some(field) = self.missing_field(key, op) {
            *field = Some(value.clone());
        }
    }

    fn missing_field(&mut self, key: &str, op: &str) -> Option<&mut Option<String>> {
        if op != "=" {
            return None;
        }
        let target = match key {
            "player" => &mut self.player,
            "date" => &mut self.date,
            "version" => &mut self.version,
            _ => return None,
        };
        target.is_none().then_some(target)
    }
}

impl SaveInspection {
    pub fn compatibility_for(&self, expected_version: &str) -> SaveCompatibility {
        match self.format {
            SaveFormat::Hoi4Text => {
                let recorded = self
                    .metadata
                    .as_ref()
                    .and_then(|metadata| metadata.version.as_deref())
                    .and_then(release);
                match (recorded, release(expected_version)) {
                    (Some(actual), Some(expected)) if actual == expected => {
                        SaveCompatibility::VersionMatches
                    }
                    (Some(actual), Some(expected))
                        if actual[..actual.len().min(expected.len())]
                            != expected[..actual.len().min(expected.len())] =>
                    {
                        SaveCompatibility::VersionDiffers
                    }
                    _ => SaveCompatibility::VersionUnavailable,
                }
            }
            SaveFormat::Hoi4Binary => SaveCompatibility::BinaryNotDecoded,
            SaveFormat::Zip => SaveCompatibility::ZipNotInspected,
            SaveFormat::Unknown => SaveCompatibility::UnknownFormat,
        }
    }
}

fn release(version: &str) -> Option<Vec<u32>> {
    fn components(token: &str) -> Option<Vec<u32>> {
        let mut parts = token.split('.').peekable();
        let mut values = Vec::with_capacity(4);
        while let Some(part) = parts.next() {
            if part.is_empty() {
                return None;
            }
            if part.bytes().all(|b| b.is_ascii_digit()) {
                if values.len() == 4 {
                    return None;
                }
                values.push(part.parse().ok()?);
            } else if part.as_bytes()[0].is_ascii_alphabetic()
                && part.bytes().all(|b| b.is_ascii_alphanumeric())
                && parts.peek().is_none()
            {
                // Some saves append a build identifier after the dotted numeric release.
                break;
            } else {
                return None;
            }
        }
        (values.len() >= 3).then_some(values)
    }
    version
        .split_ascii_whitespace()
        .filter_map(|token| token.strip_prefix(['v', 'V']))
        .find_map(components)
        .or_else(|| version.split_ascii_whitespace().find_map(components))
}

/// Load a text save's syntax tree under a caller-selected file-byte budget.
pub fn load_text_save(path: &Path, max_bytes: usize) -> Result<TextSave, SaveError> {
    load_text_save_reader(File::open(path)?, max_bytes)
}

/// Read-only. The byte limit includes the signature. Only the resulting tree
/// needs memory proportional to the number of entries.
pub fn load_text_save_reader(reader: impl Read, max_bytes: usize) -> Result<TextSave, SaveError> {
    let (summary, entries) = read_text(reader, max_bytes, true, None)?;
    Ok(TextSave {
        metadata: summary.metadata,
        entries,
    })
}

/// Structural counts for the entire text, including repeated keys and bare values.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TextSaveSummary {
    pub metadata: SaveMetadata,
    /// File bytes including the signature.
    pub bytes: usize,
    pub top_level_entries: usize,
    /// All entries at all depths. Each block counts as one entry in its parent.
    pub entries: usize,
    /// Includes tagged and anonymous blocks.
    pub blocks: usize,
    /// Number of simultaneously open blocks, zero for scalar-only saves.
    pub max_depth: usize,
}

pub fn scan_text_save(path: &Path, max_bytes: usize) -> Result<TextSaveSummary, SaveError> {
    scan_text_save_reader(File::open(path)?, max_bytes)
}

/// Validate the whole stream without materializing its tree. Memory depends on
/// nesting and candidate metadata values, not the number of entries. The byte
/// budget includes the header. One extra byte may be read to detect overflow.
pub fn scan_text_save_reader(
    reader: impl Read,
    max_bytes: usize,
) -> Result<TextSaveSummary, SaveError> {
    read_text(reader, max_bytes, false, None).map(|(summary, _)| summary)
}

/// None selects all records of that kind. An empty slice selects none.
/// Cores and claims come from selected countries and attach only to selected
/// states actually present in the save, regardless of section order.
#[derive(Debug, Clone, Copy)]
pub struct RestoreOptions<'a> {
    pub max_input_bytes: usize,
    pub max_text_bytes: usize,
    pub max_records: usize,
    /// Maximum UTF-8 bytes per captured scalar or dynamic key.
    pub max_scalar_bytes: usize,
    /// Combined limit for flags, numeric variables and core/claim links.
    pub max_facts: usize,
    /// Sum of UTF-8 key lengths, counting each territory link's country tag.
    pub max_fact_name_bytes: usize,
    pub countries: Option<&'a [&'a str]>,
    pub states: Option<&'a [u32]>,
}

impl Default for RestoreOptions<'_> {
    fn default() -> Self {
        Self {
            max_input_bytes: 512 << 20,
            max_text_bytes: 512 << 20,
            max_records: 8192,
            max_scalar_bytes: 4096,
            max_facts: 65_536,
            max_fact_name_bytes: 8 << 20,
            countries: None,
            states: None,
        }
    }
}

/// A fresh, partial world. Country facts include stability, war support,
/// ruling party, political power and explicitly set flags. State facts
/// include owner, category, cores and claims. Both scopes retain literal
/// numeric variables. Unobserved facts stay unknown.
///
/// Country manpower, fuel stock, fuel ratio, surrender progress and controlled
/// division count remain unknown. The original trigger and dynamic variable
/// documentation describes script queries, not their HOI4txt paths or units.
/// Same-named saved variables stay in `RuntimeFacts::variables`. State manpower,
/// partial unit lists and historical commands cannot establish these totals.
///
/// `world.global_flags` stays empty. The global flag encoding in HOI4txt
/// has not been verified. Neither country flags nor script commands establish
/// a global observation, including an explicit absence.
#[derive(Debug)]
pub struct RestoredSave {
    pub format: SaveFormat,
    pub summary: TextSaveSummary,
    pub world: RuntimeWorld,
}

pub fn restore_text_save_reader(
    reader: impl Read,
    options: &RestoreOptions<'_>,
) -> Result<RestoredSave, SaveError> {
    project(
        reader,
        options,
        SaveFormat::Hoi4Text,
        options.max_input_bytes.min(options.max_text_bytes),
    )
}

fn project(
    reader: impl Read,
    options: &RestoreOptions<'_>,
    format: SaveFormat,
    limit: usize,
) -> Result<RestoredSave, SaveError> {
    let mut projection = Projection {
        options,
        world: RuntimeWorld::default(),
        links: BTreeSet::new(),
        facts_left: options.max_facts,
        name_bytes_left: options.max_fact_name_bytes,
    };
    let (summary, _) = read_text(reader, limit, false, Some(&mut projection))?;
    for (id, kind, tag) in projection.links {
        if let Some(facts) = projection.world.states.get_mut(&id) {
            let state = &mut facts.triggers.state;
            let map = match kind {
                Link::Core => &mut state.cores,
                Link::Claim => &mut state.claims,
            };
            map.insert(tag, true);
        }
    }
    Ok(RestoredSave {
        format,
        summary,
        world: projection.world,
    })
}

struct Projection<'a> {
    options: &'a RestoreOptions<'a>,
    world: RuntimeWorld,
    links: BTreeSet<(u32, Link, String)>,
    facts_left: usize,
    name_bytes_left: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Link {
    Core,
    Claim,
}

// Only exact, untagged '=' paths observed in local 1.19.1.0 and 1.19.3.0 saves.
// A nested history, variable or unrelated block never inherits its parent's scope.
#[derive(Default)]
enum Section {
    Root,
    Countries,
    States,
    Country(String),
    Politics(String),
    State(u32),
    CountryFlags(String),
    CountryFlag {
        tag: String,
        name: String,
        seen_value: bool,
    },
    CountryVariables(String),
    StateVariables(u32),
    Territories(String, Link),
    #[default]
    Skip,
}

impl Section {
    fn dynamic_keys(&self) -> bool {
        matches!(
            self,
            Self::CountryFlags(_) | Self::CountryVariables(_) | Self::StateVariables(_)
        )
    }

    fn scalar(&self, key: &str) -> bool {
        if matches!(self, Self::CountryVariables(_) | Self::StateVariables(_)) {
            // Keep exact names, including ^0 and ^num. No array semantics.
            return key != "random"
                && !key.is_empty()
                && key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'^'));
        }
        matches!(
            (self, key),
            (Self::Country(_), "stability" | "war_support")
                | (Self::Politics(_), "ruling_party" | "political_power")
                | (Self::State(_), "owner" | "state_category")
                | (Self::CountryFlag { .. }, "value")
        )
    }
}

fn is_tag(s: &str) -> bool {
    s.len() == 3
        && s.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

fn state_id(key: &str) -> Option<u32> {
    // The scanner caps fixed keys at 16 bytes. Never parse a truncated prefix.
    if key.len() > 10 || !key.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    key.parse().ok().filter(|&n| n != 0)
}

impl Projection<'_> {
    fn charge(&mut self, key: &str) -> Result<(), SaveError> {
        self.facts_left = self
            .facts_left
            .checked_sub(1)
            .ok_or(SaveError::RestoreLimit("fact count"))?;
        self.name_bytes_left = self
            .name_bytes_left
            .checked_sub(key.len())
            .ok_or(SaveError::RestoreLimit("fact name bytes"))?;
        Ok(())
    }

    fn add_link(
        &mut self,
        tag: &str,
        kind: Link,
        token: &str,
        line: usize,
    ) -> Result<(), SaveError> {
        let id = state_id(token).ok_or_else(|| malformed(line, "expected positive state ID"))?;
        if self.options.states.is_some_and(|ids| !ids.contains(&id)) {
            return Ok(());
        }
        self.charge(tag)?;
        if !self.links.insert((id, kind, tag.to_owned())) {
            return Err(malformed(line, "duplicate territory link"));
        }
        Ok(())
    }

    fn check_count(&self) -> Result<(), SaveError> {
        if self.world.countries.len() + self.world.states.len() >= self.options.max_records {
            return Err(SaveError::RestoreLimit("record count"));
        }
        Ok(())
    }

    fn open(&mut self, parent: &Section, key: &str, line: usize) -> Result<Section, SaveError> {
        Ok(match (parent, key) {
            (Section::Root, "countries") => Section::Countries,
            (Section::Root, "states") => Section::States,
            (Section::Country(tag), "politics") => Section::Politics(tag.clone()),
            (Section::Country(tag), "flags") => Section::CountryFlags(tag.clone()),
            (Section::CountryFlags(tag), name) if !name.is_empty() => {
                if name.len() > self.options.max_scalar_bytes {
                    return Err(SaveError::RestoreLimit("flag name"));
                }
                Section::CountryFlag {
                    tag: tag.clone(),
                    name: name.to_owned(),
                    seen_value: false,
                }
            }
            (Section::Country(tag), "variables") => Section::CountryVariables(tag.clone()),
            (Section::State(id), "variables") => Section::StateVariables(*id),
            (Section::Country(tag), "cores") => Section::Territories(tag.clone(), Link::Core),
            (Section::Country(tag), "claims") => Section::Territories(tag.clone(), Link::Claim),
            (Section::Countries, tag)
                if is_tag(tag)
                    && self
                        .options
                        .countries
                        .is_none_or(|tags| tags.contains(&tag)) =>
            {
                self.check_count()?;
                if self.world.countries.contains_key(tag) {
                    return Err(malformed(line, "duplicate country"));
                }
                let facts = self.world.countries.entry(tag.into()).or_default();
                facts.triggers.scope = Scope::Country;
                facts.triggers.country.tag = Some(tag.into());
                Section::Country(tag.into())
            }
            (Section::States, key) => {
                let Some(id) = state_id(key) else {
                    return Ok(Section::Skip);
                };
                if self.options.states.is_some_and(|ids| !ids.contains(&id)) {
                    return Ok(Section::Skip);
                }
                self.check_count()?;
                if self.world.states.contains_key(&id) {
                    return Err(malformed(line, "duplicate state"));
                }
                let facts = self.world.states.entry(id).or_default();
                facts.triggers.scope = Scope::State;
                facts.triggers.state.id = Some(id);
                Section::State(id)
            }
            _ => Section::Skip,
        })
    }

    fn record(
        &mut self,
        section: &mut Section,
        key: String,
        value: String,
        line: usize,
    ) -> Result<(), SaveError> {
        fn assign<T>(field: &mut Option<T>, value: T, line: usize) -> Result<(), SaveError> {
            if field.is_some() {
                return Err(malformed(line, "duplicate restored scalar"));
            }
            *field = Some(value);
            Ok(())
        }
        let number = || {
            value
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or_else(|| malformed(line, "invalid number"))
        };
        if matches!(
            section,
            Section::CountryVariables(_) | Section::StateVariables(_)
        ) {
            let Ok(n) = value.parse::<f64>() else {
                // Symbolic or composite values have no supported numeric meaning.
                return Ok(());
            };
            if !n.is_finite() {
                return Err(malformed(line, "non-finite variable"));
            }
            if key.len() > self.options.max_scalar_bytes {
                return Err(SaveError::RestoreLimit("variable name"));
            }
            self.charge(&key)?;
            let facts = match section {
                Section::CountryVariables(tag) => self.world.countries.get_mut(tag).unwrap(),
                Section::StateVariables(id) => self.world.states.get_mut(id).unwrap(),
                _ => unreachable!(),
            };
            if facts.variables.insert(key, n).is_some() {
                return Err(malformed(line, "duplicate numeric variable"));
            }
            return Ok(());
        }
        if value.is_empty() {
            return Err(malformed(line, "empty restored scalar"));
        }
        match section {
            Section::CountryFlag {
                tag,
                name,
                seen_value,
            } => {
                if std::mem::replace(seen_value, true) {
                    return Err(malformed(line, "duplicate flag value"));
                }
                // Only value=1 is attested. Dates and optional days do not
                // establish expiry, and an unfamiliar value is not false.
                if value == "1" {
                    self.charge(name)?;
                    let facts = self.world.countries.get_mut(tag).unwrap();
                    let flags = &mut facts.triggers.country.flags;
                    if flags.insert(std::mem::take(name), true).is_some() {
                        return Err(malformed(line, "duplicate country flag"));
                    }
                }
                Ok(())
            }
            Section::Country(tag) => {
                // Only verified country ratios belong here. A new scalar must
                // never fall through to war support just because it is numeric.
                let country = &mut self.world.countries.get_mut(tag).unwrap().triggers.country;
                let field = match key.as_str() {
                    "stability" => &mut country.stability,
                    "war_support" => &mut country.war_support,
                    _ => return Ok(()),
                };
                let n = number()?;
                if !(0.0..=1.0).contains(&n) {
                    return Err(malformed(line, "ratio outside 0..=1"));
                }
                assign(field, n, line)
            }
            Section::Politics(tag) => {
                let facts = self.world.countries.get_mut(tag).unwrap();
                if key == "political_power" {
                    assign(&mut facts.country_political_power, number()?, line)
                } else {
                    assign(&mut facts.triggers.country.government, value, line)
                }
            }
            Section::State(id) => {
                let state = &mut self.world.states.get_mut(id).unwrap().triggers.state;
                if key == "owner" {
                    if !is_tag(&value) {
                        return Err(malformed(line, "invalid state owner tag"));
                    }
                    assign(&mut state.owner, value, line)
                } else {
                    assign(&mut state.category, value, line)
                }
            }
            _ => unreachable!("only selected scalars reach record"),
        }
    }
}

fn read_text(
    mut reader: impl Read,
    max_bytes: usize,
    build_tree: bool,
    projection: Option<&mut Projection<'_>>,
) -> Result<(TextSaveSummary, Vec<Entry>), SaveError> {
    let prefix = probe(&mut reader, PROBE_BYTES.min(max_bytes.saturating_add(1)))?;
    if prefix.len() > max_bytes {
        return Err(SaveError::SizeLimitExceeded { max_bytes });
    }
    let format = detect_save_format(&prefix);
    if format != SaveFormat::Hoi4Text {
        return Err(SaveError::UnsupportedFormat(format));
    }
    if prefix.len() == TEXT_MAGIC.len() {
        return Err(SaveError::MalformedText("empty payload".into()));
    }

    let mut limited = reader.by_ref().take((max_bytes - prefix.len()) as u64);
    let payload = (&prefix[TEXT_MAGIC.len()..]).chain(&mut limited);
    let result = TextInput::new(payload).and_then(|input| input.parse(build_tree, projection));
    // A truncated token or character at the budget boundary is a size error.
    let remaining = limited.limit() as usize;
    if remaining == 0 && !probe(reader, 1)?.is_empty() {
        return Err(SaveError::SizeLimitExceeded { max_bytes });
    }
    let (mut summary, entries) = result?;
    summary.bytes = max_bytes - remaining;
    Ok((summary, entries))
}

fn malformed(line: usize, message: &str) -> SaveError {
    SaveError::MalformedText(format!("line {line}: {message}"))
}

// The script parser takes a complete &str and allocates a token vector. Keep
// just two characters of lookahead here, enough to distinguish '-' from '-='
// even if an operator or a UTF-8 character crosses a buffer boundary.
struct TextInput<R> {
    bytes: std::iter::Fuse<io::Bytes<BufReader<R>>>,
    current: Option<char>,
    next: Option<char>,
    line: usize,
}

fn read_char(bytes: &mut impl Iterator<Item = io::Result<u8>>) -> Result<Option<char>, SaveError> {
    let Some(first) = bytes.next().transpose()? else {
        return Ok(None);
    };
    let width = match first {
        0..=127 => return Ok(Some(first as char)),
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return Err(SaveError::InvalidUtf8),
    };
    let mut buf = [first; 4];
    for byte in &mut buf[1..width] {
        *byte = bytes.next().transpose()?.ok_or(SaveError::InvalidUtf8)?;
    }
    Ok(std::str::from_utf8(&buf[..width])
        .map_err(|_| SaveError::InvalidUtf8)?
        .chars()
        .next())
}

struct Frame {
    section: Section,
    line: usize,
    parent: Vec<Entry>,
    assignment: Option<(String, &'static str)>,
    tag: Option<String>,
}

impl<R: Read> TextInput<R> {
    fn new(reader: R) -> Result<Self, SaveError> {
        let mut bytes = BufReader::new(reader).bytes().fuse();
        Ok(Self {
            current: read_char(&mut bytes)?,
            next: read_char(&mut bytes)?,
            bytes,
            line: 1,
        })
    }

    fn advance(&mut self) -> Result<(), SaveError> {
        if self.current == Some('\n') || (self.current == Some('\r') && self.next != Some('\n')) {
            self.line += 1;
        }
        self.current = self.next;
        self.next = read_char(&mut self.bytes)?;
        Ok(())
    }

    fn skip_trivia(&mut self) -> Result<(), SaveError> {
        while let Some(c) = self.current {
            if c == '#' {
                while !matches!(self.current, None | Some('\r' | '\n')) {
                    self.advance()?;
                }
            } else if c.is_whitespace() {
                self.advance()?;
            } else {
                break;
            }
        }
        Ok(())
    }

    fn operator(&self) -> Option<&'static str> {
        Some(match (self.current?, self.next) {
            ('=', Some('=')) => "==",
            ('<', Some('=')) => "<=",
            ('>', Some('=')) => ">=",
            ('!', Some('=')) => "!=",
            ('?', Some('=')) => "?=",
            ('+', Some('=')) => "+=",
            ('-', Some('=')) => "-=",
            ('=', _) => "=",
            ('<', _) => "<",
            ('>', _) => ">",
            _ => return None,
        })
    }

    // A scan discards nested atoms as it goes. For a potential metadata key
    // keep at most one character beyond the longest matching name.
    fn atom(&mut self, keep: usize) -> Result<Option<String>, SaveError> {
        if matches!(self.current, None | Some('{' | '}')) || self.operator().is_some() {
            return Ok(None);
        }
        let mut text = String::new();
        if self.current == Some('"') {
            let start = self.line;
            self.advance()?;
            loop {
                let c = match (self.current, self.next) {
                    (None, _) => return Err(malformed(start, "unterminated quoted string")),
                    (Some('"'), _) => {
                        self.advance()?;
                        break;
                    }
                    (Some('\\'), Some(escaped @ ('"' | '\\'))) => {
                        self.advance()?;
                        escaped
                    }
                    (Some(c), _) => c,
                };
                if text.len() < keep {
                    text.push(c);
                }
                self.advance()?;
            }
        } else {
            while let Some(c) = self.current {
                if c.is_whitespace()
                    || matches!(c, '#' | '{' | '}' | '"')
                    || self.operator().is_some()
                {
                    break;
                }
                if text.len() < keep {
                    text.push(c);
                }
                self.advance()?;
            }
        }
        self.skip_trivia()?;
        Ok(Some(text))
    }

    fn parse(
        mut self,
        build_tree: bool,
        mut projection: Option<&mut Projection<'_>>,
    ) -> Result<(TextSaveSummary, Vec<Entry>), SaveError> {
        let mut summary = TextSaveSummary::default();
        let mut stack: Vec<Frame> = Vec::new();
        let mut root = Section::Root;
        let mut entries = Vec::new();
        self.skip_trivia()?;
        while let Some(c) = self.current {
            if c == '}' {
                let Some(frame) = stack.pop() else {
                    return Err(malformed(self.line, "unexpected closing brace"));
                };
                if build_tree {
                    let value = match frame.tag {
                        Some(tag) => Value::Tagged(tag, entries),
                        None => Value::Block(entries),
                    };
                    entries = frame.parent;
                    entries.push(make_entry(frame.assignment, value));
                }
                self.advance()?;
                self.skip_trivia()?;
                continue;
            }
            let top = stack.is_empty();
            summary.entries += 1;
            summary.top_level_entries += usize::from(top);

            let parent = stack
                .last_mut()
                .map_or(&mut root, |frame| &mut frame.section);
            let track = projection.is_some() && !matches!(parent, Section::Skip);
            let limit = projection
                .as_ref()
                .map_or(usize::MAX, |p| p.options.max_scalar_bytes);
            let keep = if build_tree {
                usize::MAX
            } else if parent.dynamic_keys() {
                // Even below the normal key limit, distinguish the reserved
                // random block from a longer name sharing that prefix.
                limit.saturating_add(1).max("random".len() + 1)
            } else if track {
                16 // longer than every supported key, tag and decimal u32
            } else if top {
                "version".len() + 1
            } else {
                0
            };
            let start = self.line;
            let mut atom = self.atom(keep)?;
            if let Section::Territories(tag, kind) = parent {
                if self.operator().is_some() || self.current == Some('{') || atom.is_none() {
                    return Err(malformed(start, "expected a list of state IDs"));
                }
                if let (Some(p), Some(token)) = (projection.as_deref_mut(), atom) {
                    p.add_link(tag, *kind, &token, start)?;
                }
                continue;
            }
            let mut assignment = None;
            let mut field = None;
            let mut section = Section::Skip;
            let mut selected = None;
            if let Some(op) = self.operator() {
                let Some(key) = atom.take() else {
                    return Err(malformed(self.line, "operator without left operand"));
                };
                let line = self.line;
                for _ in 0..op.len() {
                    self.advance()?;
                }
                self.skip_trivia()?;
                if self.current.is_none() {
                    return Err(malformed(line, "expected scalar or block"));
                }
                if top {
                    field = summary.metadata.missing_field(&key, op);
                }
                let scalar = track && op == "=" && parent.scalar(&key);
                atom = self.atom(if build_tree || field.is_some() || scalar {
                    limit.saturating_add(1)
                } else {
                    0
                })?;
                if atom.as_ref().is_some_and(|value| value.len() > limit) {
                    return Err(SaveError::RestoreLimit("scalar bytes"));
                }
                if build_tree {
                    assignment = Some((key, op));
                } else if scalar {
                    selected = Some(key);
                } else if track
                    && op == "="
                    && atom.is_none()
                    && self.current == Some('{')
                    && let Some(p) = projection.as_deref_mut()
                {
                    section = p.open(parent, &key, start)?;
                }
            }
            if self.current == Some('{') {
                // Match script::parse's inclusive depth limit for AST consumers.
                if stack.len() >= 256 {
                    return Err(malformed(self.line, "nested block depth exceeds limit"));
                }
                stack.push(Frame {
                    section,
                    line: self.line,
                    parent: std::mem::take(&mut entries),
                    assignment,
                    tag: if build_tree { atom } else { None },
                });
                summary.blocks += 1;
                summary.max_depth = summary.max_depth.max(stack.len());
                self.advance()?;
                self.skip_trivia()?;
            } else {
                let Some(atom) = atom else {
                    return Err(malformed(self.line, "expected scalar or block"));
                };
                if build_tree {
                    if let Some(field) = field {
                        *field = Some(atom.clone());
                    }
                    entries.push(make_entry(assignment, Value::Atom(atom)));
                } else if let Some(field) = field {
                    *field = Some(atom);
                } else if let (Some(key), Some(p)) = (selected, projection.as_deref_mut()) {
                    p.record(parent, key, atom, start)?;
                }
            }
        }
        if let Some(frame) = stack.last() {
            return Err(malformed(frame.line, "unterminated block"));
        }
        if summary.entries == 0 {
            return Err(SaveError::MalformedText("empty payload".into()));
        }
        Ok((summary, entries))
    }
}

fn make_entry(assignment: Option<(String, &'static str)>, value: Value) -> Entry {
    match assignment {
        Some((key, op)) => Entry::Assign {
            key,
            op: op.into(),
            value,
        },
        None => Entry::Bare(value),
    }
}

/// Open a plaintext save or a single-file ZIP containing a complete HOI4txt
/// stream. Nothing is extracted to disk. The summary counts decoded bytes.
pub fn restore_save(path: &Path, options: &RestoreOptions<'_>) -> Result<RestoredSave, SaveError> {
    restore_save_reader(File::open(path)?, options)
}

/// Read from the start of a seekable file. The ZIP directory and local header
/// must agree before decoding. No partially validated world escapes on error.
pub fn restore_save_reader(
    mut reader: impl Read + Seek,
    options: &RestoreOptions<'_>,
) -> Result<RestoredSave, SaveError> {
    let size = reader.seek(SeekFrom::End(0))?;
    if size > options.max_input_bytes as u64 {
        return Err(SaveError::SizeLimitExceeded {
            max_bytes: options.max_input_bytes,
        });
    }
    reader.rewind()?;
    let format = detect_save_format(&probe(&mut reader, PROBE_BYTES)?);
    reader.rewind()?;
    match format {
        SaveFormat::Hoi4Text => restore_text_save_reader(reader, options),
        SaveFormat::Zip => zip::restore(reader, size, options),
        _ => Err(SaveError::UnsupportedFormat(format)),
    }
}

// ZIP32 subset per PKWARE APPNOTE sections 4.3 and 4.4. One ordinary member,
// no spanning, encryption, ZIP64, path lookup or nested container detection.
mod zip {
    use super::*;
    use SaveError::InvalidArchive as Bad;

    fn short(data: &[u8], i: usize) -> u16 {
        u16::from_le_bytes([data[i], data[i + 1]])
    }
    fn long(data: &[u8], i: usize) -> u32 {
        u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]])
    }
    fn block<const N: usize>(r: &mut impl Read) -> Result<[u8; N], SaveError> {
        let mut buf = [0; N];
        r.read_exact(&mut buf)?;
        Ok(buf)
    }

    fn extra(reader: &mut (impl Read + Seek), mut n: u16) -> Result<(), SaveError> {
        while n != 0 {
            if n < 4 {
                return Err(Bad("truncated extra field"));
            }
            let header = block::<4>(reader)?;
            let len = short(&header, 2);
            if short(&header, 0) == 1 || len > n - 4 {
                return Err(Bad("ZIP64 or invalid extra field"));
            }
            reader.seek(SeekFrom::Current(i64::from(len)))?;
            n -= len + 4;
        }
        Ok(())
    }

    struct Member {
        method: u16,
        packed: u32,
        size: u32,
        crc: u32,
    }

    fn directory(r: &mut (impl Read + Seek), size: u64) -> Result<Member, SaveError> {
        let tail_len = size.min(22 + 65535);
        r.seek(SeekFrom::Start(size - tail_len))?;
        let mut tail = vec![0; tail_len as usize];
        r.read_exact(&mut tail)?;
        let mut ends = tail.windows(22).enumerate().filter(|(pos, b)| {
            b.starts_with(b"PK\x05\x06") && pos + 22 + usize::from(short(b, 20)) == tail.len()
        });
        let (pos, end) = ends.next().ok_or(Bad("missing end record"))?;
        if ends.next().is_some() || long(end, 4) != 0 || short(end, 8) != 1 || short(end, 10) != 1 {
            return Err(Bad("expected one entry on one disk"));
        }
        let start = u64::from(long(end, 16));
        let length = u64::from(long(end, 12));
        if start + length != size - tail_len + pos as u64 || length < 46 {
            return Err(Bad("central directory bounds"));
        }
        r.seek(SeekFrom::Start(start))?;
        let c = block::<46>(r)?;
        let flags = short(&c, 8);
        let member = Member {
            method: short(&c, 10),
            packed: long(&c, 20),
            size: long(&c, 24),
            crc: long(&c, 16),
        };
        let name_len = usize::from(short(&c, 28));
        let extra_len = short(&c, 30);
        // DOS directory/volume flags, or a Unix file type other than regular.
        let attributes = long(&c, 38);
        if attributes & 0x18 != 0 || (c[5] == 3 && !matches!(attributes >> 28, 0 | 8)) {
            return Err(Bad("expected a regular file"));
        }
        if !c.starts_with(b"PK\x01\x02")
            || long(&c, 42) != 0
            || short(&c, 34) != 0
            || 46 + name_len as u64 + u64::from(extra_len) + u64::from(short(&c, 32)) != length
            || name_len > 255
            || member.packed == u32::MAX
            || member.size == u32::MAX
        {
            return Err(Bad("invalid central directory entry"));
        }
        if !(10..=20).contains(&short(&c, 6))
            || flags & !0x080e != 0
            || !matches!(member.method, 0 | 8)
            || (member.method == 0 && (flags & 6 != 0 || member.size != member.packed))
        {
            return Err(Bad("unsupported method, flags or size"));
        }
        let mut name = vec![0; name_len];
        r.read_exact(&mut name)?;
        if flags & 0x800 != 0 && std::str::from_utf8(&name).is_err() {
            return Err(Bad("invalid UTF-8 member name"));
        }
        if !(name == b"gamestate"
            || (name.len() > 5
                && name.ends_with(b".hoi4")
                && !name.iter().any(|b| matches!(b, b'/' | b'\\' | b':' | 0))))
        {
            return Err(Bad("expected gamestate or a root .hoi4 file"));
        }
        extra(r, extra_len)?;
        r.rewind()?;
        let local = block::<30>(r)?;
        if !local.starts_with(b"PK\x03\x04")
            || local[4..14] != c[6..16]
            || local[26..28] != c[28..30]
        {
            return Err(Bad("inconsistent local header"));
        }
        let mut local_name = vec![0; name_len];
        r.read_exact(&mut local_name)?;
        if name != local_name {
            return Err(Bad("inconsistent file name"));
        }
        extra(r, short(&local, 28))?;
        let data = r.stream_position()?;
        let after = data + u64::from(member.packed);
        if flags & 8 == 0 {
            if local[14..26] != c[16..28] || after != start {
                return Err(Bad("inconsistent local checksum, size or offset"));
            }
        } else {
            if local[14..26] != [0; 12] || !(after + 12 == start || after + 16 == start) {
                return Err(Bad("inconsistent descriptor bounds"));
            }
            r.seek(SeekFrom::Start(after))?;
            if (after + 16 == start && block::<4>(r)? != *b"PK\x07\x08")
                || block::<12>(r)? != c[16..28]
            {
                return Err(Bad("invalid data descriptor"));
            }
            r.seek(SeekFrom::Start(data))?;
        }
        Ok(member)
    }

    // Raw DEFLATE (RFC 1951). No allocation is sized by an archive header.
    // Consume bytes only when needed so a final block cannot hide trailing data.
    mod deflate {
        use std::io::{self, BufReader, Read, Result};

        fn invalid(reason: &'static str) -> io::Error {
            io::Error::new(io::ErrorKind::InvalidData, reason)
        }

        struct Bits<R> {
            bytes: io::Bytes<BufReader<R>>,
            word: u32,
            available: u8,
        }
        impl<R: Read> Bits<R> {
            fn take(&mut self, n: u8) -> Result<usize> {
                while self.available < n {
                    let b = self
                        .bytes
                        .next()
                        .transpose()?
                        .ok_or_else(|| invalid("truncated DEFLATE stream"))?;
                    self.word |= u32::from(b) << self.available;
                    self.available += 8;
                }
                let value = self.word & ((1 << n) - 1);
                self.word >>= n;
                self.available -= n;
                Ok(value as usize)
            }
        }

        // Canonical codes grouped by length, then by symbol. Reject oversubscribed
        // and incomplete trees except the single-symbol and no-distance cases.
        struct Codes {
            counts: [usize; 16],
            symbols: Vec<usize>,
        }

        impl Codes {
            fn new(lengths: &[u8], allow_single: bool) -> Result<Self> {
                let mut counts = [0; 16];
                for &len in lengths {
                    counts[len as usize] += 1;
                }
                let mut symbols = Vec::with_capacity(lengths.len());
                let mut free = 1;
                for (width, &count) in counts.iter().enumerate().skip(1) {
                    free *= 2;
                    if count > free {
                        return Err(invalid("oversubscribed DEFLATE tree"));
                    }
                    free -= count;
                    if count > 0 {
                        symbols
                            .extend((0..lengths.len()).filter(|&i| lengths[i] as usize == width));
                    }
                }
                if free != 0 && !(allow_single && symbols.len() == counts[1] && counts[1] <= 1) {
                    return Err(invalid("incomplete DEFLATE tree"));
                }
                Ok(Self { counts, symbols })
            }

            fn decode(&self, bits: &mut Bits<impl Read>) -> Result<usize> {
                let mut offset = 0;
                let mut code = 0;
                for &count in &self.counts[1..] {
                    code = code * 2 + bits.take(1)?;
                    if code < count {
                        return Ok(self.symbols[offset + code]);
                    }
                    code -= count;
                    offset += count;
                }
                Err(invalid("invalid DEFLATE code"))
            }
        }

        fn dynamic(bits: &mut Bits<impl Read>) -> Result<(Codes, Codes)> {
            let literals = 257 + bits.take(5)?;
            let distances = 1 + bits.take(5)?;
            let n = 4 + bits.take(4)?;
            if literals > 286 {
                return Err(invalid("reserved DEFLATE literal count"));
            }
            let mut alphabet = [0u8; 19];
            for &i in &[
                16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
            ][..n]
            {
                alphabet[i] = bits.take(3)? as u8;
            }
            let codes = Codes::new(&alphabet, false)?;
            let mut lengths = Vec::with_capacity(literals + distances);
            while lengths.len() < literals + distances {
                let (len, count) = match codes.decode(bits)? {
                    16 => (
                        *lengths
                            .last()
                            .ok_or_else(|| invalid("missing previous code length"))?,
                        3 + bits.take(2)?,
                    ),
                    17 => (0, 3 + bits.take(3)?),
                    18 => (0, 11 + bits.take(7)?),
                    len => (len as u8, 1),
                };
                if lengths.len() + count > literals + distances {
                    return Err(invalid("excess code lengths"));
                }
                lengths.resize(lengths.len() + count, len);
            }
            if lengths[256] == 0 {
                return Err(invalid("missing end-of-block code"));
            }
            Ok((
                Codes::new(&lengths[..literals], true)?,
                Codes::new(&lengths[literals..], true)?,
            ))
        }

        pub(super) struct Decoder<R> {
            bits: Bits<R>,
            window: Vec<u8>,
            written: usize,
            last: bool,
            stored: usize,
            codes: Option<(Codes, Codes)>,
            distance: usize,
            remaining: usize,
        }

        impl<R: Read> Decoder<R> {
            pub(super) fn new(reader: R) -> Self {
                Self {
                    bits: Bits {
                        bytes: BufReader::new(reader).bytes(),
                        word: 0,
                        available: 0,
                    },
                    window: vec![0; 32768],
                    written: 0,
                    last: false,
                    stored: 0,
                    codes: None,
                    distance: 0,
                    remaining: 0,
                }
            }

            fn header(&mut self) -> Result<()> {
                let bits = &mut self.bits;
                self.last = bits.take(1)? != 0;
                match bits.take(2)? {
                    0 => {
                        bits.available = 0;
                        bits.word = 0;
                        self.stored = bits.take(16)?;
                        if self.stored ^ bits.take(16)? != 0xffff {
                            return Err(invalid("bad stored block length"));
                        }
                    }
                    1 => {
                        let mut lengths = [8; 288];
                        lengths[144..256].fill(9);
                        lengths[256..280].fill(7);
                        self.codes =
                            Some((Codes::new(&lengths, false)?, Codes::new(&[5; 32], false)?));
                    }
                    2 => self.codes = Some(dynamic(bits)?),
                    _ => return Err(invalid("reserved DEFLATE block type")),
                }
                Ok(())
            }

            fn next(&mut self) -> Result<Option<u8>> {
                loop {
                    if self.remaining > 0 {
                        self.remaining -= 1;
                        return Ok(Some(self.window[(self.written - self.distance) & 32767]));
                    }
                    if self.stored > 0 {
                        self.stored -= 1;
                        return Ok(Some(self.bits.take(8)? as u8));
                    }
                    let Some((lit, dist)) = &self.codes else {
                        if self.last {
                            if self.bits.bytes.next().transpose()?.is_some() {
                                return Err(invalid("trailing compressed bytes"));
                            }
                            return Ok(None);
                        }
                        self.header()?;
                        continue;
                    };
                    match lit.decode(&mut self.bits)? {
                        b @ 0..=255 => return Ok(Some(b as u8)),
                        256 => self.codes = None,
                        symbol @ 257..=285 => {
                            const BASE: [usize; 29] = [
                                3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43,
                                51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258,
                            ];
                            let i = symbol - 257;
                            let extra = if i == 28 {
                                0
                            } else {
                                (i / 4).saturating_sub(1)
                            };
                            self.remaining = BASE[i] + self.bits.take(extra as u8)?;
                            let d = dist.decode(&mut self.bits)?;
                            if d >= 30 {
                                return Err(invalid("reserved DEFLATE distance"));
                            }
                            self.distance = if d < 4 {
                                d + 1
                            } else {
                                let shift = d / 2 - 1;
                                1 + ((2 + (d & 1)) << shift) + self.bits.take(shift as u8)?
                            };
                            if self.distance > self.written {
                                return Err(invalid("distance precedes DEFLATE history"));
                            }
                        }
                        _ => return Err(invalid("reserved DEFLATE length")),
                    }
                }
            }
        }

        impl<R: Read> Read for Decoder<R> {
            fn read(&mut self, out: &mut [u8]) -> Result<usize> {
                let mut n = 0;
                for byte in out {
                    let Some(b) = self.next()? else { break };
                    *byte = b;
                    self.window[self.written & 32767] = b;
                    self.written += 1;
                    n += 1;
                }
                Ok(n)
            }
        }
    }

    const CRC_TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut i = 0;
        while i < 256 {
            let mut n = i as u32;
            let mut j = 0;
            while j < 8 {
                n = (n >> 1) ^ if n & 1 != 0 { 0xedb88320 } else { 0 };
                j += 1;
            }
            table[i] = n;
            i += 1;
        }
        table
    };
    struct Checked<R> {
        reader: R,
        crc: u32,
    }
    impl<R: Read> Read for Checked<R> {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            let n = self.reader.read(out)?;
            for b in &out[..n] {
                self.crc = (self.crc >> 8) ^ CRC_TABLE[usize::from(self.crc as u8 ^ b)];
            }
            Ok(n)
        }
    }

    pub(super) fn restore(
        mut reader: impl Read + Seek,
        size: u64,
        options: &RestoreOptions<'_>,
    ) -> Result<RestoredSave, SaveError> {
        let member = directory(&mut reader, size)?;
        if member.size as usize > options.max_text_bytes {
            return Err(SaveError::SizeLimitExceeded {
                max_bytes: options.max_text_bytes,
            });
        }
        let packed = reader.take(u64::from(member.packed));
        let source: Box<dyn Read + '_> = match member.method {
            0 => Box::new(packed),
            8 => Box::new(deflate::Decoder::new(packed)),
            _ => return Err(Bad("unsupported compression")),
        };
        let mut checked = Checked {
            reader: source,
            crc: !0,
        };
        let result = project(&mut checked, options, SaveFormat::Zip, member.size as usize)?;
        if result.summary.bytes != member.size as usize || !checked.crc != member.crc {
            return Err(Bad("decoded size or CRC32 mismatch"));
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const TEXT: &[u8] = b"HOI4txt\r\nplayer=\"FIN\"\r\nideology=\"democratic\"\r\ndate=\"1936.1.1.12\"\r\nversion=\"Synthetic release v1.20.2.1.a012 (1234)\"\r\ncountries={FIN={stability=0.5}}\r\n";

    #[test]
    fn text_and_binary_magic_are_distinct() {
        assert_eq!(detect_save_format(TEXT), SaveFormat::Hoi4Text);
        assert_eq!(
            detect_save_format(b"HOI4bin\x35\x00"),
            SaveFormat::Hoi4Binary
        );
        assert_eq!(detect_save_format(b"xHOI4txt\n"), SaveFormat::Unknown);
        assert_eq!(detect_save_format(b"HOI4txttypo"), SaveFormat::Unknown);
        assert_eq!(detect_save_format(b"HOI4bi"), SaveFormat::Unknown);
    }

    #[test]
    fn zip_magic_reports_a_container_without_inferring_hoi4() {
        for signature in [b"PK\x03\x04", b"PK\x05\x06", b"PK\x07\x08"] {
            let inspection = inspect_save_reader(signature.as_slice()).unwrap();
            assert_eq!(inspection.format, SaveFormat::Zip);
            assert!(inspection.metadata.is_none());
            assert_eq!(
                inspection.compatibility_for("1.20.2.1"),
                SaveCompatibility::ZipNotInspected
            );
        }
        assert_eq!(detect_save_format(b"PK\x03\x10"), SaveFormat::Unknown);
    }

    #[test]
    fn binary_does_not_get_parsed_as_text() {
        let bytes = b"HOI4bin\xffversion=1.20.2.1".as_slice();
        let inspection = inspect_save_reader(bytes).unwrap();
        assert_eq!(inspection.format, SaveFormat::Hoi4Binary);
        assert!(inspection.metadata.is_none());
        assert_eq!(
            inspection.compatibility_for("1.20.2.1"),
            SaveCompatibility::BinaryNotDecoded
        );
        assert!(matches!(
            load_text_save_reader(bytes, 4096),
            Err(SaveError::UnsupportedFormat(SaveFormat::Hoi4Binary))
        ));
    }

    #[test]
    fn previews_documented_fields_even_when_reader_returns_one_byte() {
        struct ByteAtATime<'a>(&'a [u8]);
        impl Read for ByteAtATime<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let size = buf.len().min(1);
                self.0.read(&mut buf[..size])
            }
        }
        let inspection = inspect_save_reader(ByteAtATime(TEXT)).unwrap();
        let result = inspection.metadata.unwrap();
        assert_eq!(result.player.as_deref(), Some("FIN"));
        assert_eq!(result.date.as_deref(), Some("1936.1.1.12"));
        assert_eq!(
            result.version.as_deref(),
            Some("Synthetic release v1.20.2.1.a012 (1234)")
        );
    }

    #[test]
    fn preview_is_bounded_and_never_uses_nested_fields() {
        let mut bytes =
            b"HOI4txt\nplayer=\"FIN\"\ncountries={\nplayer=\"WRONG\"\nversion=\"9.9.9\"\n}\n"
                .to_vec();
        bytes.extend(std::iter::repeat_n(b' ', 100_000));
        let mut reader = Cursor::new(bytes);
        let result = inspect_save_reader(&mut reader).unwrap().metadata.unwrap();
        assert_eq!(result.player.as_deref(), Some("FIN"));
        assert!(result.version.is_none());
        assert!(reader.position() < 2048);
    }

    #[test]
    fn preview_bounds_an_unterminated_metadata_line() {
        let mut bytes = b"HOI4txt\nversion=\"".to_vec();
        bytes.extend(std::iter::repeat_n(b'A', 100_000));
        let mut reader = Cursor::new(bytes);
        let result = inspect_save_reader(&mut reader).unwrap().metadata.unwrap();
        assert!(result.version.is_none());
        assert!(reader.position() <= 9_000);
    }

    #[test]
    fn compatibility_compares_the_recorded_release_not_label_or_checksum() {
        let inspection = inspect_save_reader(TEXT).unwrap();
        assert_eq!(
            inspection.compatibility_for("1.20.2.1"),
            SaveCompatibility::VersionMatches
        );
        assert_eq!(
            inspection.compatibility_for("1.20.2.2"),
            SaveCompatibility::VersionDiffers
        );
        assert_eq!(
            inspection.compatibility_for("1.20.2"),
            SaveCompatibility::VersionUnavailable
        );
        assert_eq!(
            inspection.compatibility_for("1.21.1"),
            SaveCompatibility::VersionDiffers
        );
        assert_eq!(
            inspection.compatibility_for("no build"),
            SaveCompatibility::VersionUnavailable
        );
    }

    #[test]
    fn loader_uses_the_existing_structural_parser_and_retains_blocks() {
        let save = load_text_save_reader(TEXT, TEXT.len()).unwrap();
        assert_eq!(save.metadata.player.as_deref(), Some("FIN"));
        assert!(
            matches!(save.entries.last(), Some(Entry::Assign { key, value: crate::script::Value::Block(_), .. }) if key == "countries")
        );
    }

    #[test]
    fn loader_enforces_file_budget_including_the_signature() {
        assert!(
            matches!(load_text_save_reader(TEXT, TEXT.len() - 1), Err(SaveError::SizeLimitExceeded { max_bytes }) if max_bytes == TEXT.len() - 1)
        );
    }

    #[test]
    fn loader_rejects_bad_utf8_and_truncated_structures() {
        assert!(matches!(
            load_text_save_reader(b"HOI4txt\nplayer=\"\xff\"".as_slice(), 1024),
            Err(SaveError::InvalidUtf8)
        ));
        assert!(matches!(
            load_text_save_reader(b"HOI4txt\ncountries={FIN={".as_slice(), 1024),
            Err(SaveError::MalformedText(_))
        ));
        assert!(matches!(
            load_text_save_reader(b"HOI4txt\n".as_slice(), 1024),
            Err(SaveError::MalformedText(_))
        ));
    }
}
