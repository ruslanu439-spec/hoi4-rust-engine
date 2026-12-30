use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Province {
    pub id: u32,
    pub rgb: [u8; 3],
    pub kind: String,
    pub coastal: bool,
    pub terrain: String,
    pub continent: u32,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    pub id: u32,
    pub name: String,
    pub provinces: Vec<u32>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Raster {
    pub width: usize,
    pub height: usize,
    pub colors: Vec<[u8; 3]>,
}

pub fn parse_provinces(input: &str) -> Result<Vec<Province>, String> {
    let mut result = Vec::new();
    let mut ids = HashSet::new();
    let mut colors = HashSet::new();
    for (i, line) in input.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<_> = line.split(';').map(str::trim).collect();
        let error = |s: &str| format!("definition.csv:{}: {s}", i + 1);
        if f.len() < 8 {
            return Err(error("expected eight fields"));
        }
        let id = f[0].parse().map_err(|_| error("invalid province ID"))?;
        let rgb = [
            f[1].parse().map_err(|_| error("invalid red"))?,
            f[2].parse().map_err(|_| error("invalid green"))?,
            f[3].parse().map_err(|_| error("invalid blue"))?,
        ];
        let coastal = f[5].parse().map_err(|_| error("invalid coastal field"))?;
        let continent = f[7].parse().map_err(|_| error("invalid continent"))?;
        if !ids.insert(id) {
            return Err(error("duplicate province ID"));
        }
        if !colors.insert(rgb) {
            return Err(error("duplicate province RGB"));
        }
        result.push(Province {
            id,
            rgb,
            kind: f[4].into(),
            coastal,
            terrain: f[6].into(),
            continent,
        });
    }
    if result.is_empty() {
        return Err("no province definitions".into());
    }
    Ok(result)
}

#[derive(Debug, PartialEq, Eq)]
enum Tok {
    Word(String),
    Open,
    Close,
    Eq,
}
fn lex(input: &str) -> Result<Vec<Tok>, String> {
    let mut out = Vec::new();
    let mut chars = input.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {}
            '#' => {
                while chars.peek().is_some_and(|&n| n != '\n') {
                    chars.next();
                }
            }
            '{' => out.push(Tok::Open),
            '}' => out.push(Tok::Close),
            '=' => out.push(Tok::Eq),
            '"' => {
                let mut val = String::new();
                let mut closed = false;
                while let Some(n) = chars.next() {
                    if n == '"' {
                        closed = true;
                        break;
                    }
                    if n == '\\' {
                        match chars.next() {
                            Some('"') => val.push('"'),
                            Some('\\') => val.push('\\'),
                            Some(v) => {
                                val.push('\\');
                                val.push(v)
                            }
                            None => break,
                        }
                    } else {
                        val.push(n)
                    }
                }
                if !closed {
                    return Err("unterminated quoted string".into());
                }
                out.push(Tok::Word(val));
            }
            c => {
                let mut val = String::from(c);
                while chars.peek().is_some_and(|&n| {
                    !n.is_whitespace() && !matches!(n, '#' | '{' | '}' | '=' | '"')
                }) {
                    val.push(chars.next().unwrap());
                }
                out.push(Tok::Word(val));
            }
        }
    }
    Ok(out)
}
fn word(t: Option<&Tok>) -> Result<&str, String> {
    match t {
        Some(Tok::Word(w)) => Ok(w),
        _ => Err("expected scalar value".into()),
    }
}
fn close_group(t: &[Tok], open: usize) -> Result<usize, String> {
    let mut depth = 0usize;
    for (i, token) in t.iter().enumerate().skip(open) {
        match token {
            Tok::Open => depth += 1,
            Tok::Close => {
                depth = depth.checked_sub(1).ok_or("unexpected closing brace")?;
                if depth == 0 {
                    return Ok(i);
                }
            }
            _ => {}
        }
    }
    Err("unterminated group".into())
}
pub fn parse_state(input: &str) -> Result<State, String> {
    let t = lex(input)?;
    if word(t.first())? != "state" || t.get(1) != Some(&Tok::Eq) || t.get(2) != Some(&Tok::Open) {
        return Err("expected state block".into());
    }
    let end = close_group(&t, 2)?;
    let mut pos = 3;
    let mut id = None;
    let mut name = None;
    let mut provinces = None;
    while pos < end {
        let key = word(t.get(pos))?;
        if t.get(pos + 1) != Some(&Tok::Eq) {
            return Err(format!("expected '=' after {key}"));
        }
        let v = pos + 2;
        if v >= end {
            return Err(format!("missing value for {key}"));
        }
        match (key, t.get(v)) {
            ("id", Some(Tok::Word(w))) => {
                id = Some(w.parse().map_err(|_| "invalid state id")?);
                pos = v + 1;
            }
            ("name", Some(Tok::Word(w))) => {
                name = Some(w.clone());
                pos = v + 1;
            }
            ("provinces", Some(Tok::Open)) => {
                let stop = close_group(&t, v)?;
                let vals = t[v + 1..stop]
                    .iter()
                    .map(|x| {
                        word(Some(x))?
                            .parse::<u32>()
                            .map_err(|_| "invalid state province ID".into())
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                provinces = Some(vals);
                pos = stop + 1;
            }
            (_, Some(Tok::Open)) => pos = close_group(&t, v)? + 1,
            (_, Some(Tok::Word(_))) => pos = v + 1,
            _ => return Err(format!("invalid value for {key}")),
        }
    }
    if end + 1 != t.len() {
        return Err("unexpected tokens after state block".into());
    }
    Ok(State {
        id: id.ok_or("missing state id")?,
        name: name.ok_or("missing state name")?,
        provinces: provinces.ok_or("missing state provinces")?,
    })
}

// A nonallocating lexer for a strict ASCII subset of the legacy state's lexer.
// Reject unsupported control characters/quoted escapes; the legacy parser
// remains the authority for everything outside this subset.
#[cfg(feature = "jomini-fast")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GuardToken<'a> {
    Word(&'a str),
    Open,
    Close,
    Eq,
}

#[cfg(feature = "jomini-fast")]
struct GuardLexer<'a> {
    text: &'a str,
    pos: usize,
}

#[cfg(feature = "jomini-fast")]
impl<'a> GuardLexer<'a> {
    fn next(&mut self) -> Option<Option<GuardToken<'a>>> {
        let bytes = self.text.as_bytes();
        let space = |b| matches!(b, b' ' | b'\r' | b'\n' | b'\t' | 0x0b | 0x0c);
        while let Some(&byte) = bytes.get(self.pos) {
            self.pos += 1;
            let token = match byte {
                b if space(b) => continue,
                b'#' => {
                    while bytes.get(self.pos).is_some_and(|b| *b != b'\n') {
                        self.pos += 1;
                    }
                    continue;
                }
                b'{' => GuardToken::Open,
                b'}' => GuardToken::Close,
                b'=' => GuardToken::Eq,
                b'"' => {
                    let start = self.pos;
                    loop {
                        match bytes.get(self.pos)? {
                            b'"' => break,
                            b'\\' => return None,
                            _ => self.pos += 1,
                        }
                    }
                    let word = &self.text[start..self.pos];
                    self.pos += 1;
                    GuardToken::Word(word)
                }
                _ => {
                    let start = self.pos - 1;
                    while bytes.get(self.pos).is_some_and(|b| {
                        !space(*b) && !matches!(*b, b'#' | b'{' | b'}' | b'=' | b'"')
                    }) {
                        self.pos += 1;
                    }
                    GuardToken::Word(&self.text[start..self.pos])
                }
            };
            return Some(Some(token));
        }
        Some(None)
    }

    fn word(&mut self) -> Option<&'a str> {
        match self.next()?? {
            GuardToken::Word(word) => Some(word),
            _ => None,
        }
    }

    // Start after the opening brace. Like the native state parser, ignore the
    // internal semantics of unneeded groups, but validate lexical closure.
    fn skip_group(&mut self) -> Option<()> {
        let mut depth = 1usize;
        while depth != 0 {
            match self.next()?? {
                GuardToken::Open => depth = depth.checked_add(1)?,
                GuardToken::Close => depth -= 1,
                _ => {}
            }
        }
        Some(())
    }
}

#[cfg(feature = "jomini-fast")]
struct GuardedState<'a> {
    id: u32,
    name: &'a str,
    provinces: Vec<u32>,
}

#[cfg(feature = "jomini-fast")]
fn guard_state(text: &str) -> Option<GuardedState<'_>> {
    if !text.is_ascii() || text.len() > 4 * 1024 * 1024 {
        return None;
    }
    let mut lexer = GuardLexer { text, pos: 0 };
    if lexer.word()? != "state"
        || lexer.next()?? != GuardToken::Eq
        || lexer.next()?? != GuardToken::Open
    {
        return None;
    }
    let (mut id, mut name, mut provinces) = (None, None, None);
    loop {
        let key = match lexer.next()?? {
            GuardToken::Close => break,
            GuardToken::Word(key) => key,
            _ => return None,
        };
        if lexer.next()?? != GuardToken::Eq {
            return None;
        }
        let value = lexer.next()??;
        match (key, value) {
            ("id", GuardToken::Word(value)) if id.is_none() => id = Some(value.parse().ok()?),
            ("name", GuardToken::Word(value)) if name.is_none() => name = Some(value),
            ("provinces", GuardToken::Open) if provinces.is_none() => {
                let mut values = Vec::new();
                loop {
                    match lexer.next()?? {
                        GuardToken::Close => break,
                        GuardToken::Word(value) => values.push(value.parse().ok()?),
                        _ => return None,
                    }
                }
                provinces = Some(values);
            }
            // The native parser accepts repeated selected keys (last matching
            // form wins); deliberately use the native path for these uncommon cases.
            ("id" | "name" | "provinces", _) => return None,
            (_, GuardToken::Open) => lexer.skip_group()?,
            (_, GuardToken::Word(_)) => {}
            _ => return None,
        }
    }
    if lexer.next()?.is_some() {
        return None;
    }
    Some(GuardedState {
        id: id?,
        name: name?,
        provinces: provinces?,
    })
}

/// Attempt a Jomini-backed state extraction on a conservative lexical subset.
/// Every selected field is checked against the guarded native lexical reading;
/// malformed envelopes, repeated selected keys, unsupported shapes, escaped or
/// non-ASCII input, and parser disputes return None. No disk access.
#[cfg(feature = "jomini-fast")]
pub fn try_parse_state_jomini(input: &str) -> Option<State> {
    use jomini::text::{TextTape, TextToken};

    let text = input.trim_start_matches('\u{feff}');
    let expected = guard_state(text)?;
    let tape = TextTape::from_slice(text.as_bytes()).ok()?;
    let mut root = tape.utf8_reader().fields();
    let (key, op, state) = root.next()?;
    if key.read_str() != "state" || op.is_some_and(|op| op.symbol() != "=") || root.next().is_some()
    {
        return None;
    }
    if !matches!(state.token(), TextToken::Object { mixed: false, .. }) {
        return None;
    }
    let (mut id, mut name, mut provinces) = (None, None, None);
    for (key, op, value) in state.read_object().ok()?.fields() {
        if op.is_some_and(|op| op.symbol() != "=") {
            return None;
        }
        match key.read_str().as_ref() {
            "id" if id.is_none() => {
                if !matches!(value.token(), TextToken::Quoted(_) | TextToken::Unquoted(_)) {
                    return None;
                }
                id = Some(value.read_str().ok()?.parse().ok()?);
            }
            "name" if name.is_none() => {
                if !matches!(value.token(), TextToken::Quoted(_) | TextToken::Unquoted(_)) {
                    return None;
                }
                name = Some(value.read_string().ok()?);
            }
            "provinces" if provinces.is_none() => {
                if !matches!(
                    value.token(),
                    TextToken::Array { mixed: false, .. } | TextToken::Object { mixed: false, .. }
                ) {
                    return None;
                }
                let values = value
                    .read_array()
                    .ok()?
                    .values()
                    .map(|item| match item.token() {
                        TextToken::Unquoted(_) | TextToken::Quoted(_) => {
                            item.read_str().ok()?.parse::<u32>().ok()
                        }
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>()?;
                provinces = Some(values);
            }
            "id" | "name" | "provinces" => return None,
            _ => {}
        }
    }
    let actual = State {
        id: id?,
        name: name?,
        provinces: provinces?,
    };
    (actual.id == expected.id
        && actual.name == expected.name
        && actual.provinces == expected.provinces)
        .then_some(actual)
}

/// Opt-in state parser: a validated Jomini extraction when supported, otherwise
/// the unchanged native parser with its exact output and error behavior.
#[cfg(feature = "jomini-fast")]
pub fn parse_state_jomini(input: &str) -> Result<State, String> {
    match try_parse_state_jomini(input) {
        Some(state) => Ok(state),
        None => parse_state(input),
    }
}

pub fn parse_bmp(input: &[u8]) -> Result<Raster, String> {
    if input.len() < 54 || &input[0..2] != b"BM" {
        return Err("not a supported BMP header".into());
    }
    let u16at = |i: usize| u16::from_le_bytes(input[i..i + 2].try_into().unwrap());
    let u32at = |i: usize| u32::from_le_bytes(input[i..i + 4].try_into().unwrap());
    let i32at = |i: usize| i32::from_le_bytes(input[i..i + 4].try_into().unwrap());
    let offset = u32at(10) as usize;
    let dib = u32at(14) as usize;
    let w = i32at(18);
    let h = i32at(22);
    if dib < 40
        || offset < 14usize.saturating_add(dib)
        || w <= 0
        || h == 0
        || h == i32::MIN
        || u16at(26) != 1
        || u16at(28) != 24
        || u32at(30) != 0
    {
        return Err("expected uncompressed 24-bit RGB BMP".into());
    }
    let width = w as usize;
    let height = h.unsigned_abs() as usize;
    let stride = width
        .checked_mul(3)
        .and_then(|n| n.checked_add(3))
        .map(|n| n & !3)
        .ok_or("BMP dimensions overflow")?;
    let end = height
        .checked_mul(stride)
        .and_then(|n| n.checked_add(offset))
        .ok_or("BMP dimensions overflow")?;
    if end > input.len() {
        return Err("truncated BMP pixel array".into());
    }
    let count = width
        .checked_mul(height)
        .ok_or("BMP pixel count overflow")?;
    let mut colors = Vec::with_capacity(count);
    for y in 0..height {
        let source = if h > 0 { height - 1 - y } else { y };
        let row = offset + source * stride;
        for p in input[row..row + width * 3].chunks_exact(3) {
            colors.push([p[2], p[1], p[0]]);
        }
    }
    Ok(Raster {
        width,
        height,
        colors,
    })
}

// A province raster normally contains long runs of identical colors. Accumulate
// each contiguous run before looking up its color, including runs spanning rows.
// Scattered or previously unknown colors retain exactly the same counts.
fn count_raster_colors(colors: &[[u8; 3]]) -> HashMap<[u8; 3], usize> {
    let mut counts = HashMap::new();
    let Some((&first, rest)) = colors.split_first() else {
        return counts;
    };
    let mut current = first;
    let mut run = 1usize;
    for &rgb in rest {
        if rgb == current {
            run += 1;
        } else {
            *counts.entry(current).or_default() += run;
            current = rgb;
            run = 1;
        }
    }
    *counts.entry(current).or_default() += run;
    counts
}

#[derive(Debug)]
pub struct WorldMap {
    pub provinces: BTreeMap<u32, Province>,
    pub states: BTreeMap<u32, State>,
    pub province_to_state: HashMap<u32, u32>,
    pub raster: Raster,
    pub pixels_by_province: HashMap<u32, usize>,
    pub unknown_colors: HashMap<[u8; 3], usize>,
    pub warnings: Vec<String>,
}
fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}
impl WorldMap {
    pub fn load(root: &Path) -> Result<Self, String> {
        let def = root.join("map/definition.csv");
        let provinces: BTreeMap<_, _> = parse_provinces(&String::from_utf8_lossy(&read(&def)?))?
            .into_iter()
            .map(|p| (p.id, p))
            .collect();
        let mut states = BTreeMap::new();
        let mut province_to_state = HashMap::new();
        let mut warnings = Vec::new();
        let state_dir = root.join("history/states");
        let mut paths = Vec::new();
        for entry in
            fs::read_dir(&state_dir).map_err(|e| format!("{}: {e}", state_dir.display()))?
        {
            let p = entry.map_err(|e| e.to_string())?.path();
            if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt")) {
                paths.push(p);
            }
        }
        paths.sort();
        for path in paths {
            let bytes = read(&path)?;
            let text = String::from_utf8_lossy(&bytes);
            #[cfg(feature = "jomini-fast")]
            let parsed = parse_state_jomini(&text);
            #[cfg(not(feature = "jomini-fast"))]
            let parsed = parse_state(&text);
            let s = parsed.map_err(|e| format!("{}: {e}", path.display()))?;
            if states.contains_key(&s.id) {
                return Err(format!("duplicate state id {}", s.id));
            }
            for &p in &s.provinces {
                if !provinces.contains_key(&p) {
                    warnings.push(format!("state {} references unknown province {}", s.id, p));
                }
                if let Some(other) = province_to_state.insert(p, s.id) {
                    warnings.push(format!(
                        "province {p} listed in states {other} and {}",
                        s.id
                    ));
                }
            }
            states.insert(s.id, s);
        }
        if states.is_empty() {
            return Err("no states found".into());
        }
        let raster = parse_bmp(&read(&root.join("map/provinces.bmp"))?)?;
        let by_color: HashMap<_, _> = provinces.values().map(|p| (p.rgb, p.id)).collect();
        let pixel_colors = count_raster_colors(&raster.colors);
        let (mut pixels_by_province, mut unknown_colors) = (HashMap::new(), HashMap::new());
        for (rgb, n) in pixel_colors {
            if let Some(&id) = by_color.get(&rgb) {
                pixels_by_province.insert(id, n);
            } else {
                unknown_colors.insert(rgb, n);
            }
        }
        Ok(Self {
            provinces,
            states,
            province_to_state,
            raster,
            pixels_by_province,
            unknown_colors,
            warnings,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn province_records_preserve_fields() {
        let p = parse_provinces(
            "\u{feff}2;10;20;30;land;true;forest;1\r\n3;0;1;2;sea;false;ocean;0\r\n",
        )
        .unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!(
            p[0],
            Province {
                id: 2,
                rgb: [10, 20, 30],
                kind: "land".into(),
                coastal: true,
                terrain: "forest".into(),
                continent: 1
            }
        );
    }
    #[test]
    fn duplicate_province_colors_are_rejected() {
        assert!(
            parse_provinces("2;10;20;30;land;true;forest;1\n3;10;20;30;sea;false;ocean;0").is_err()
        );
    }
    #[test]
    fn duplicate_province_ids_are_rejected() {
        assert!(
            parse_provinces("2;10;20;30;land;true;forest;1\n2;1;2;3;sea;false;ocean;0").is_err()
        );
    }
    #[test]
    fn state_ignores_nested_ids_and_comments() {
        let s = parse_state("\u{feff}state={ id=7 history={ id=99 provinces={ 6 } } name=\"STATE#7\" # ignore }\n provinces={ 15 23 105 } }").unwrap();
        assert_eq!(
            s,
            State {
                id: 7,
                name: "STATE#7".into(),
                provinces: vec![15, 23, 105]
            }
        );
    }
    #[test]
    fn invalid_state_is_rejected() {
        assert!(parse_state("state={id=7 name=x provinces={5}").is_err());
    }
    #[test]
    fn bmp_decodes_bgr_and_bottom_up_rows() {
        let mut b = vec![0u8; 62];
        b[0..2].copy_from_slice(b"BM");
        b[2..6].copy_from_slice(&62u32.to_le_bytes());
        b[10..14].copy_from_slice(&54u32.to_le_bytes());
        b[14..18].copy_from_slice(&40u32.to_le_bytes());
        b[18..22].copy_from_slice(&1i32.to_le_bytes());
        b[22..26].copy_from_slice(&2i32.to_le_bytes());
        b[26..28].copy_from_slice(&1u16.to_le_bytes());
        b[28..30].copy_from_slice(&24u16.to_le_bytes());
        b[54..62].copy_from_slice(&[30, 20, 10, 0, 60, 50, 40, 0]);
        let r = parse_bmp(&b).unwrap();
        assert_eq!((r.width, r.height), (1, 2));
        assert_eq!(r.colors, vec![[40, 50, 60], [10, 20, 30]]);
    }
    #[test]
    fn raster_color_runs_preserve_discontinuous_counts() {
        let (a, b, c) = ([0, 0, 0], [1, 2, 3], [255, 255, 255]);
        assert!(count_raster_colors(&[]).is_empty());
        assert_eq!(count_raster_colors(&[a]), HashMap::from([(a, 1)]));
        assert_eq!(
            count_raster_colors(&[a, a, b, a, c, c, b]),
            HashMap::from([(a, 3), (b, 2), (c, 2)])
        );
    }
    #[test]
    #[ignore = "requires local original installation and HOI4_DIR"]
    fn installed_raster_color_counts_match_reference() {
        use std::time::Instant;
        let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
        let raster = parse_bmp(&std::fs::read(root.join("map/provinces.bmp")).unwrap()).unwrap();
        let mut old_times = Vec::new();
        let mut new_times = Vec::new();
        for _ in 0..3 {
            let start = Instant::now();
            let mut reference = HashMap::new();
            for &rgb in &raster.colors {
                *reference.entry(rgb).or_insert(0usize) += 1;
            }
            old_times.push(start.elapsed().as_secs_f64() * 1000.0);
            let start = Instant::now();
            let result = count_raster_colors(&raster.colors);
            new_times.push(start.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(result, reference);
            assert_eq!(result.values().sum::<usize>(), raster.colors.len());
        }
        println!(
            "raster pixels={} reference_ms={old_times:?} run_count_ms={new_times:?}",
            raster.colors.len()
        );
    }
    #[test]
    fn truncated_bmp_reports_error() {
        assert!(parse_bmp(b"BM").is_err());
    }
}

pub mod script;
pub mod topology;

pub mod history;

pub mod country;
pub mod registry;

pub mod characters;

pub mod triggers;

pub mod facts;

pub mod units;

pub mod navigation;

pub mod events;

pub mod production;

pub mod ui_resources;

pub mod effects;

pub mod scheduler;

pub mod focus_rules;

pub mod saves;

pub mod runtime;

pub mod map_preview;

pub mod event_runtime;

pub mod tech_rules;

pub mod decisions;

pub mod diplomacy;

pub mod logistics;

pub mod modifiers;

pub mod economy;

pub mod ai_index;
pub mod ai_runtime;
pub mod timeline;

pub mod mod_overlay;

pub mod on_actions;

pub mod scripted_effects;

pub mod scripted_triggers;

pub mod explicit_hooks;


pub mod interactive;
pub mod interactive_demo;
pub mod interactive_economy;
pub mod interactive_template;
pub mod interactive_units;
