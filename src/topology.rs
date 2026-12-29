//! Static physical geography. Border contact is not proof of game-passable movement.
use crate::{Raster, WorldMap};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::Path,
};
#[derive(Debug, PartialEq, Eq)]
pub struct SpecialLink {
    pub from: u32,
    pub to: u32,
    pub kind: String,
    pub through: Option<u32>,
    pub rule: String,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Railway {
    pub level: u32,
    pub provinces: Vec<u32>,
}
pub fn shared_borders(
    r: &Raster,
    by_rgb: &HashMap<[u8; 3], u32>,
) -> Result<BTreeMap<(u32, u32), u64>, String> {
    let n = r
        .width
        .checked_mul(r.height)
        .ok_or("raster dimensions overflow")?;
    if r.width == 0 || r.height == 0 || n != r.colors.len() {
        return Err("invalid raster dimensions".into());
    }
    // Provinces typically span many consecutive pixels. Resolve a color only
    // once per run and compare adjacent rows by overlap, keeping two run lists
    // instead of a province ID for every pixel of the map.
    let mut previous: Vec<(usize, u32)> = Vec::new();
    let mut current: Vec<(usize, u32)> = Vec::new();
    let mut edges = HashMap::<(u32, u32), u64>::new();
    let mut add = |a: u32, b: u32, length: usize| {
        if a != b {
            *edges.entry((a.min(b), a.max(b))).or_default() += length as u64;
        }
    };
    for row in r.colors.chunks_exact(r.width) {
        current.clear();
        let mut start = 0;
        let mut upper = 0;
        while start < row.len() {
            let rgb = row[start];
            let id = by_rgb
                .get(&rgb)
                .copied()
                .ok_or_else(|| format!("unknown raster color {rgb:?}"))?;
            let mut end = start + 1;
            while end < row.len() && row[end] == rgb {
                end += 1;
            }
            if let Some(&(_, left)) = current.last() {
                add(left, id, 1);
            }
            let mut x = start;
            while x < end && upper < previous.len() {
                let (upper_end, above) = previous[upper];
                let stop = end.min(upper_end);
                add(above, id, stop - x);
                x = stop;
                if x == upper_end {
                    upper += 1;
                }
            }
            current.push((end, id));
            start = end;
        }
        std::mem::swap(&mut previous, &mut current);
    }
    Ok(edges.into_iter().collect())
}
pub fn parse_special_links(s: &str) -> Result<Vec<SpecialLink>, String> {
    let mut out = Vec::new();
    for (i, line) in s.trim_start_matches('\u{feff}').lines().enumerate() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') || l.starts_with("From;") {
            continue;
        }
        let f: Vec<_> = l.split(';').map(str::trim).collect();
        if f.first() == Some(&"-1") {
            continue;
        }
        let err = || format!("adjacencies.csv:{}: invalid record", i + 1);
        if f.len() < 9 {
            return Err(err());
        }
        let through = if f[3] == "-1" || f[3].is_empty() {
            None
        } else {
            Some(f[3].parse().map_err(|_| err())?)
        };
        out.push(SpecialLink {
            from: f[0].parse().map_err(|_| err())?,
            to: f[1].parse().map_err(|_| err())?,
            kind: f[2].into(),
            through,
            rule: f[8].into(),
        });
    }
    Ok(out)
}
fn numbers(line: &str, file: &str, i: usize) -> Result<Vec<u32>, String> {
    line.split('#')
        .next()
        .unwrap_or("")
        .trim_start_matches('\u{feff}')
        .split_whitespace()
        .map(|s| {
            s.parse()
                .map_err(|_| format!("{file}:{}: invalid integer {s}", i + 1))
        })
        .collect()
}
pub fn parse_railways(s: &str) -> Result<Vec<Railway>, String> {
    let mut out = Vec::new();
    for (i, l) in s.lines().enumerate() {
        let n = numbers(l, "railways.txt", i)?;
        if n.is_empty() {
            continue;
        }
        if n.len() < 2 || n[1] as usize != n.len() - 2 {
            return Err(format!(
                "railways.txt:{}: declared province count does not match record",
                i + 1
            ));
        }
        out.push(Railway {
            level: n[0],
            provinces: n[2..].to_vec(),
        });
    }
    Ok(out)
}
pub fn parse_supply_nodes(s: &str) -> Result<Vec<(u32, u32)>, String> {
    let mut out = Vec::new();
    for (i, l) in s.lines().enumerate() {
        let n = numbers(l, "supply_nodes.txt", i)?;
        if n.is_empty() {
            continue;
        }
        if n.len() != 2 {
            return Err(format!(
                "supply_nodes.txt:{}: expected level and province",
                i + 1
            ));
        }
        out.push((n[0], n[1]));
    }
    Ok(out)
}
#[derive(Debug)]
pub struct Topology {
    pub physical_borders: BTreeMap<(u32, u32), u64>,
    pub special_links: Vec<SpecialLink>,
    pub railways: Vec<Railway>,
    pub supply_nodes: Vec<(u32, u32)>,
    pub warnings: Vec<String>,
}
fn read(path: &Path) -> Result<String, String> {
    fs::read(path)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .map_err(|e| format!("{}: {e}", path.display()))
}
impl Topology {
    pub fn load(root: &Path, world: &WorldMap) -> Result<Self, String> {
        let colors = world.provinces.values().map(|p| (p.rgb, p.id)).collect();
        let physical_borders = shared_borders(&world.raster, &colors)?;
        let special_links = parse_special_links(&read(&root.join("map/adjacencies.csv"))?)?;
        let railways = parse_railways(&read(&root.join("map/railways.txt"))?)?;
        let supply_nodes = parse_supply_nodes(&read(&root.join("map/supply_nodes.txt"))?)?;
        let mut warnings = Vec::new();
        let mut check = |p: u32, kind: &str| {
            if !world.provinces.contains_key(&p) {
                warnings.push(format!("{kind} refers to unknown province {p}"));
            }
        };
        for l in &special_links {
            check(l.from, "special link");
            check(l.to, "special link");
            if let Some(p) = l.through {
                check(p, "special link through");
            }
        }
        for r in &railways {
            for &p in &r.provinces {
                check(p, "railway");
            }
        }
        for &(_, p) in &supply_nodes {
            check(p, "supply node");
        }
        Ok(Self {
            physical_borders,
            special_links,
            railways,
            supply_nodes,
            warnings,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn pixel_reference(
        r: &Raster,
        by_rgb: &HashMap<[u8; 3], u32>,
    ) -> Result<BTreeMap<(u32, u32), u64>, String> {
        let n = r
            .width
            .checked_mul(r.height)
            .ok_or("raster dimensions overflow")?;
        if r.width == 0 || r.height == 0 || n != r.colors.len() {
            return Err("invalid raster dimensions".into());
        }
        let ids = r
            .colors
            .iter()
            .map(|rgb| {
                by_rgb
                    .get(rgb)
                    .copied()
                    .ok_or_else(|| format!("unknown raster color {rgb:?}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut edges = HashMap::<(u32, u32), u64>::new();
        let mut add = |a: u32, b: u32| {
            if a != b {
                *edges.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        };
        for y in 0..r.height {
            for x in 0..r.width {
                let i = y * r.width + x;
                if x + 1 < r.width {
                    add(ids[i], ids[i + 1]);
                }
                if y + 1 < r.height {
                    add(ids[i], ids[i + r.width]);
                }
            }
        }
        Ok(edges.into_iter().collect())
    }

    #[test]
    fn run_boundaries_match_pixel_reference_for_small_rasters() {
        let palette = [[1, 0, 0], [2, 0, 0], [3, 0, 0]];
        let lookup = HashMap::from([(palette[0], u32::MAX), (palette[1], 0), (palette[2], 0)]);
        // Exhaustively exercise single rows/columns, unequal runs, aliases,
        // zero/max IDs, corners and all-color-equal rows.
        for (width, height) in [(1_usize, 6_usize), (2, 3), (3, 2), (6, 1)] {
            for mut n in 0..3_usize.pow((width * height) as u32) {
                let colors = (0..width * height)
                    .map(|_| {
                        let rgb = palette[n % 3];
                        n /= 3;
                        rgb
                    })
                    .collect();
                let raster = Raster {
                    width,
                    height,
                    colors,
                };
                assert_eq!(
                    shared_borders(&raster, &lookup),
                    pixel_reference(&raster, &lookup)
                );
            }
        }
    }

    #[test]
    fn malformed_rasters_keep_original_error_and_scan_order() {
        let lookup = HashMap::from([([1, 0, 0], 4)]);
        for raster in [
            Raster {
                width: 0,
                height: 2,
                colors: vec![],
            },
            Raster {
                width: 3,
                height: 0,
                colors: vec![],
            },
            Raster {
                width: 3,
                height: 1,
                colors: vec![[1, 0, 0]],
            },
            Raster {
                width: usize::MAX,
                height: 2,
                colors: vec![],
            },
            Raster {
                width: 2,
                height: 2,
                colors: vec![[1, 0, 0], [2, 0, 0], [3, 0, 0], [1, 0, 0]],
            },
        ] {
            assert_eq!(
                shared_borders(&raster, &lookup),
                pixel_reference(&raster, &lookup)
            );
        }
    }

    #[test]
    #[ignore = "set HOI4_DIR to an installed original; run in release with --nocapture"]
    fn original_border_parity_and_benchmark() {
        use std::{path::PathBuf, time::Instant};
        let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
        let world = WorldMap::load(&root).expect("read original map");
        let palette = world.provinces.values().map(|p| (p.rgb, p.id)).collect();
        let time = |f: fn(
            &Raster,
            &HashMap<[u8; 3], u32>,
        ) -> Result<BTreeMap<(u32, u32), u64>, String>| {
            let t = Instant::now();
            let result = f(&world.raster, &palette).unwrap();
            (t.elapsed().as_micros(), result)
        };
        let mut old_us = Vec::new();
        let mut new_us = Vec::new();
        for i in 0..6 {
            let (old, new) = if i % 2 == 0 {
                (time(pixel_reference), time(shared_borders))
            } else {
                let new = time(shared_borders);
                (time(pixel_reference), new)
            };
            assert_eq!(old.1, new.1, "every pair and contact length must match");
            println!(
                "borders={} pixel_us={} runs_us={}",
                old.1.len(),
                old.0,
                new.0
            );
            if i > 0 {
                old_us.push(old.0);
                new_us.push(new.0);
            }
        }
        old_us.sort_unstable();
        new_us.sort_unstable();
        println!(
            "5-run medians after warm-up: pixel_us={} runs_us={}",
            old_us[2], new_us[2]
        );
    }

    #[test]
    fn counts_only_shared_edges() {
        let r = Raster {
            width: 3,
            height: 2,
            colors: vec![
                [1, 0, 0],
                [1, 0, 0],
                [2, 0, 0],
                [1, 0, 0],
                [3, 0, 0],
                [2, 0, 0],
            ],
        };
        let c = HashMap::from([([1, 0, 0], 1), ([2, 0, 0], 2), ([3, 0, 0], 3)]);
        let b = shared_borders(&r, &c).unwrap();
        assert_eq!(b, BTreeMap::from([((1, 2), 1), ((1, 3), 2), ((2, 3), 1)]));
    }
    #[test]
    fn reads_special_links_and_sentinel() {
        let s=parse_special_links("From;To;Type;Through;start_x;start_y;stop_x;stop_y;adjacency_rule_name;Comment\n1;2;sea;3;-1;-1;-1;-1;CANAL;foo\n1;4;impassable;-1;-1;-1;-1;-1;;bar\n-1;-1;;-1;-1;-1;-1;-1;-1\n# comment").unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].through, Some(3));
        assert_eq!(s[1].through, None);
        assert_eq!(s[0].rule, "CANAL");
    }
    #[test]
    fn checks_railway_count() {
        assert_eq!(
            parse_railways("3 4 2 4 6 8").unwrap()[0],
            Railway {
                level: 3,
                provinces: vec![2, 4, 6, 8]
            }
        );
        assert!(parse_railways("3 4 2 4").is_err());
    }
    #[test]
    fn reads_supply_nodes() {
        assert_eq!(
            parse_supply_nodes("1 123\n2 456 # x").unwrap(),
            vec![(1, 123), (2, 456)]
        );
    }
}
