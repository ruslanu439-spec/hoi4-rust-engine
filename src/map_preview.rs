//! Flat political preview from original map geometry and explicitly scripted owners.
//! It does not evaluate dynamic ownership, cosmetic tags, fog of war, or in-game shaders.
use crate::{
    Raster, WorldMap,
    history::Snapshot,
    script::{Entry, Value, parse},
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    io::Write,
    path::{Component, Path},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColorSource {
    MapPalette,
    CountryDefinition,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CountryColor {
    pub rgb: [u8; 3],
    pub source: ColorSource,
}

#[derive(Debug, Default)]
pub struct CountryPalette {
    pub colors: BTreeMap<String, CountryColor>,
    pub diagnostics: Vec<String>,
}

fn read_script(path: &Path) -> Result<Vec<Entry>, String> {
    let source = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&String::from_utf8_lossy(&source)).map_err(|e| format!("{}: {e}", path.display()))
}

fn assignment<'a>(entries: &'a [Entry], wanted: &str) -> Option<&'a Value> {
    entries.iter().rev().find_map(|entry| match entry {
        Entry::Assign { key, op, value } if key == wanted && op == "=" => Some(value),
        _ => None,
    })
}

fn country_tag(s: &str) -> bool {
    s.len() == 3
        && s.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

fn color(v: &Value) -> Result<[u8; 3], String> {
    let (space, entries) = match v {
        Value::Block(entries) => ("rgb", entries),
        Value::Tagged(name, entries) => (name.as_str(), entries),
        _ => return Err("expected RGB or HSV block".into()),
    };
    let get = |i| match entries.get(i) {
        Some(Entry::Bare(Value::Atom(s))) => Ok(s.as_str()),
        _ => Err("expected numeric color components".to_string()),
    };
    if entries.len() != 3 {
        return Err("expected three color components".into());
    }
    let tokens = [get(0)?, get(1)?, get(2)?];
    let mut result = [0; 3];
    if space.eq_ignore_ascii_case("rgb") {
        for (out, token) in result.iter_mut().zip(tokens) {
            *out = token
                .parse()
                .map_err(|_| "RGB components must be integers in 0..=255")?;
        }
    } else if space.eq_ignore_ascii_case("hsv") {
        let mut hsv = [0.0_f64; 3];
        for (out, token) in hsv.iter_mut().zip(tokens) {
            *out = token.parse().map_err(|_| "invalid HSV number")?;
            if !(0.0..=1.0).contains(out) {
                return Err("normalized HSV components must be in 0..=1".into());
            }
        }
        let [h, s, v] = hsv;
        let sector = (h * 6.0).rem_euclid(6.0);
        let chroma = v * s;
        let second = chroma * (1.0 - (sector.rem_euclid(2.0) - 1.0).abs());
        let base = v - chroma;
        let rgb = match sector as u8 {
            0 => [chroma, second, 0.0],
            1 => [second, chroma, 0.0],
            2 => [0.0, chroma, second],
            3 => [0.0, second, chroma],
            4 => [second, 0.0, chroma],
            _ => [chroma, 0.0, second],
        };
        result = rgb.map(|c| ((c + base) * 255.0).round() as u8);
    } else {
        return Err(format!("unsupported color space {space}"));
    }
    Ok(result)
}

impl CountryPalette {
    fn from_entries(entries: Vec<Entry>) -> Self {
        let mut palette = Self::default();
        for entry in entries {
            if let Entry::Assign {
                key,
                op,
                value: Value::Block(values),
            } = entry
                && op == "="
                && country_tag(&key)
                && let Some(v) = assignment(&values, "color")
            {
                match color(v) {
                    Ok(rgb) => {
                        if palette
                            .colors
                            .insert(
                                key.clone(),
                                CountryColor {
                                    rgb,
                                    source: ColorSource::MapPalette,
                                },
                            )
                            .is_some()
                        {
                            palette.diagnostics.push(format!(
                                "{key}: duplicate map color; using last valid declaration"
                            ));
                        }
                    }
                    Err(e) => palette
                        .diagnostics
                        .push(format!("{key}: invalid map color: {e}")),
                }
            }
        }
        palette
    }

    /// Parse only the map colors (never the separate country UI palette).
    pub fn from_text(source: &str) -> Result<Self, String> {
        Ok(Self::from_entries(parse(source)?))
    }

    /// Read the original map palette. For explicit owners it does not cover, look
    /// up each original tag's country definition and its top-level color.
    pub fn load(game_root: &Path, snapshot: &Snapshot) -> Result<Self, String> {
        let common = game_root.join("common");
        let countries = common.join("countries");
        let mut palette = Self::from_entries(read_script(&countries.join("colors.txt"))?);
        let missing: BTreeSet<_> = snapshot
            .states
            .values()
            .filter_map(|s| s.owner.as_deref())
            .filter(|&tag| !palette.colors.contains_key(tag))
            .collect();
        if missing.is_empty() {
            return Ok(palette);
        }
        let tags_dir = common.join("country_tags");
        let mut files = fs::read_dir(&tags_dir)
            .map_err(|e| format!("{}: {e}", tags_dir.display()))?
            .map(|e| {
                e.map(|dir| dir.path())
                    .map_err(|e| format!("{}: {e}", tags_dir.display()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        files.retain(|p| {
            p.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
        });
        files.sort();
        let mut definitions = BTreeMap::new();
        for file in files {
            match read_script(&file) {
                Ok(entries) => {
                    for entry in entries {
                        if let Entry::Assign {
                            key,
                            op,
                            value: Value::Atom(path),
                        } = entry
                            && op == "="
                            && missing.contains(key.as_str())
                            && definitions.insert(key.clone(), path).is_some()
                        {
                            palette
                                .diagnostics
                                .push(format!("{key}: duplicate tag path; using last declaration"));
                        }
                    }
                }
                Err(e) => palette.diagnostics.push(e),
            }
        }
        let country_dir = countries
            .canonicalize()
            .map_err(|e| format!("{}: {e}", countries.display()))?;
        for tag in missing {
            let result = (|| {
                let relative = definitions
                    .get(tag)
                    .ok_or("no original country tag path")?
                    .replace('\\', "/");
                let path = Path::new(&relative);
                let mut components = path.components();
                if components.next() != Some(Component::Normal("countries".as_ref()))
                    || !components.all(|c| matches!(c, Component::Normal(_)))
                {
                    return Err("country tag path is outside common/countries".into());
                }
                let candidate = common
                    .join(path)
                    .canonicalize()
                    .map_err(|e| format!("{relative}: {e}"))?;
                if !candidate.starts_with(&country_dir) {
                    return Err("country definition resolves outside common/countries".into());
                }
                let definition = read_script(&candidate)?;
                color(assignment(&definition, "color").ok_or("no explicit original country color")?)
            })();
            match result {
                Ok(rgb) => {
                    palette.colors.insert(
                        tag.to_string(),
                        CountryColor {
                            rgb,
                            source: ColorSource::CountryDefinition,
                        },
                    );
                }
                Err(e) => palette.diagnostics.push(format!("{tag}: {e}")),
            }
        }
        Ok(palette)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum PixelKind {
    Owned,
    Sea,
    Lake,
    NoExplicitOwner,
    NoStateLink,
    MissingOwnerColor,
    NoStateHistory,
    UnknownProvince,
    UnknownProvinceKind,
}

const LAYERS: [(PixelKind, [u8; 3]); 8] = [
    (PixelKind::Sea, [21, 42, 63]),
    (PixelKind::Lake, [41, 79, 106]),
    (PixelKind::NoExplicitOwner, [176, 176, 176]),
    (PixelKind::NoStateLink, [98, 97, 91]),
    (PixelKind::MissingOwnerColor, [245, 180, 51]),
    (PixelKind::NoStateHistory, [154, 64, 190]),
    (PixelKind::UnknownProvince, [248, 38, 193]),
    (PixelKind::UnknownProvinceKind, [143, 111, 86]),
];

impl PixelKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Owned => "Known owner and color",
            Self::Sea => "Sea",
            Self::Lake => "Lake",
            Self::NoExplicitOwner => "Land without explicit owner",
            Self::NoStateLink => "Land without state link",
            Self::MissingOwnerColor => "Land owner without color",
            Self::NoStateHistory => "Land without linked state history",
            Self::UnknownProvince => "Unknown province raster color",
            Self::UnknownProvinceKind => "Unsupported province kind",
        }
    }
}

#[derive(Debug)]
pub struct RenderStats {
    pub width: usize,
    pub height: usize,
    /// All pixel classes, including empty classes.
    pub pixel_counts: BTreeMap<PixelKind, usize>,
    /// Pixel counts per resolved owner.
    pub owner_pixels: BTreeMap<String, usize>,
    pub missing_owner_colors: BTreeSet<String>,
    /// The non-owner colors, assigned distinctly from each other and the country palette.
    pub legend: BTreeMap<PixelKind, [u8; 3]>,
}

fn legend(palette: &CountryPalette) -> BTreeMap<PixelKind, [u8; 3]> {
    let mut used: HashSet<_> = palette.colors.values().map(|c| c.rgb).collect();
    LAYERS
        .into_iter()
        .map(|(kind, preferred)| {
            let [r, g, b] = preferred;
            let mut id = u32::from_be_bytes([0, r, g, b]);
            // Advance only if a source country already uses the preferred marker color.
            let rgb = loop {
                let [_, r, g, b] = id.to_be_bytes();
                if used.insert([r, g, b]) {
                    break [r, g, b];
                }
                id = (id + 1) & 0x00ff_ffff;
            };
            (kind, rgb)
        })
        .collect()
}

fn label_province<'a>(
    id: u32,
    kind: &str,
    world: &WorldMap,
    history: &'a Snapshot,
    palette: &CountryPalette,
) -> (PixelKind, Option<&'a str>, Option<[u8; 3]>) {
    let province_kind = match kind {
        "sea" => PixelKind::Sea,
        "lake" => PixelKind::Lake,
        "land" => {
            return match world.province_to_state.get(&id) {
                None => (PixelKind::NoStateLink, None, None),
                Some(state_id) => match history.states.get(state_id) {
                    None => (PixelKind::NoStateHistory, None, None),
                    Some(state) => match state.owner.as_deref() {
                        None => (PixelKind::NoExplicitOwner, None, None),
                        Some(tag) => match palette.colors.get(tag) {
                            None => (PixelKind::MissingOwnerColor, Some(tag), None),
                            Some(c) => (PixelKind::Owned, Some(tag), Some(c.rgb)),
                        },
                    },
                },
            };
        }
        _ => PixelKind::UnknownProvinceKind,
    };
    (province_kind, None, None)
}

fn bmp_header(width: usize, height: usize, rgb_pixels: usize) -> Result<([u8; 54], usize), String> {
    if width == 0 || height == 0 || width.checked_mul(height) != Some(rgb_pixels) {
        return Err("invalid raster dimensions for preview BMP".into());
    }
    let w = i32::try_from(width).map_err(|_| "BMP width exceeds i32")?;
    let h = i32::try_from(height).map_err(|_| "BMP height exceeds i32")?;
    let row_len = width
        .checked_mul(3)
        .and_then(|n| n.checked_add(3))
        .ok_or("BMP row too wide")?
        & !3;
    let data_size = row_len
        .checked_mul(height)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or("BMP payload exceeds u32")?;
    let file_size = data_size
        .checked_add(54)
        .ok_or("BMP file size exceeds u32")?;
    let mut header = [0; 54];
    header[0..2].copy_from_slice(b"BM");
    header[2..6].copy_from_slice(&file_size.to_le_bytes());
    header[10..14].copy_from_slice(&54_u32.to_le_bytes());
    header[14..18].copy_from_slice(&40_u32.to_le_bytes());
    header[18..22].copy_from_slice(&w.to_le_bytes());
    header[22..26].copy_from_slice(&(-h).to_le_bytes()); // top-down raster
    header[26..28].copy_from_slice(&1_u16.to_le_bytes());
    header[28..30].copy_from_slice(&24_u16.to_le_bytes());
    header[34..38].copy_from_slice(&data_size.to_le_bytes());
    Ok((header, row_len))
}

struct Paint<'a> {
    bgr: [u8; 3],
    kind: PixelKind,
    owner: Option<&'a str>,
    count: usize,
}

/// Write a full-resolution, top-down 24-bit BMP. Each preview pixel is the
/// same coordinate as its original province pixel. No proprietary UI or art
/// is copied into it. Pass a buffered writer when rendering into a file.
pub fn render_bmp(
    world: &WorldMap,
    snapshot: &Snapshot,
    palette: &CountryPalette,
    mut out: impl Write,
) -> Result<RenderStats, String> {
    let Raster {
        width,
        height,
        colors,
    } = &world.raster;
    let (header, row_len) = bmp_header(*width, *height, colors.len())?;
    let legend = legend(palette);
    let mut paints = Vec::with_capacity(world.provinces.len() + 1);
    let unknown = PixelKind::UnknownProvince;
    let to_bgr = |[r, g, b]: [u8; 3]| [b, g, r];
    paints.push(Paint {
        bgr: to_bgr(legend[&unknown]),
        kind: unknown,
        owner: None,
        count: 0,
    });
    let mut lookup = HashMap::with_capacity(world.provinces.len());
    for province in world.provinces.values() {
        let (kind, owner, rgb) =
            label_province(province.id, &province.kind, world, snapshot, palette);
        if lookup.insert(province.rgb, paints.len()).is_some() {
            return Err(format!("duplicate raster RGB for province {}", province.id));
        }
        let rgb = rgb.unwrap_or_else(|| legend[&kind]);
        paints.push(Paint {
            bgr: to_bgr(rgb),
            kind,
            owner,
            count: 0,
        });
    }

    let io_err = |e| format!("write preview BMP: {e}");
    out.write_all(&header).map_err(io_err)?;
    let mut row = vec![0_u8; row_len];
    for pixels in colors.chunks_exact(*width) {
        for (triplet, source) in row.chunks_exact_mut(3).zip(pixels) {
            let paint = &mut paints[lookup.get(source).copied().unwrap_or(0)];
            triplet.copy_from_slice(&paint.bgr);
            paint.count += 1;
        }
        out.write_all(&row).map_err(io_err)?;
    }
    out.flush().map_err(io_err)?;

    let mut stats = RenderStats {
        width: *width,
        height: *height,
        pixel_counts: LAYERS.into_iter().map(|(k, _)| (k, 0)).collect(),
        owner_pixels: BTreeMap::new(),
        missing_owner_colors: BTreeSet::new(),
        legend,
    };
    stats.pixel_counts.insert(PixelKind::Owned, 0);
    for paint in paints.into_iter().filter(|p| p.count > 0) {
        *stats.pixel_counts.entry(paint.kind).or_default() += paint.count;
        if let Some(tag) = paint.owner {
            if paint.kind == PixelKind::Owned {
                *stats.owner_pixels.entry(tag.to_string()).or_default() += paint.count;
            } else {
                stats.missing_owner_colors.insert(tag.to_string());
            }
        }
    }
    Ok(stats)
}
