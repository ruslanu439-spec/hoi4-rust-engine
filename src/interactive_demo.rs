//! Authored, asset-free demonstration of the same bounded map session.
//! All names, geometry, country/history facts and source declarations here
//! are fictional test data, never read from a game installation.
use crate::{
    Province, Raster, State, WorldMap,
    country::{CountryDataset, read_country_snapshot},
    events::{Catalog, FileKind},
    history::{Date, Snapshot, read_state_snapshot},
    interactive::OriginalMapSession,
    map_preview::{ColorSource, CountryColor, CountryPalette},
    navigation::NavigationGraph,
    runtime::RuntimeWorld,
    scheduler::{CivilCalendar, DateLabel, LeapPolicy},
    topology::{Topology, shared_borders},
    units::{UnitsDataset, parse_history_file},
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub struct DemoFixture {
    pub session: OriginalMapSession,
    pub countries: CountryDataset,
    pub units: UnitsDataset,
    pub focus_catalog: Catalog,
    pub production_catalog: crate::production::Catalog,
}

/// Build the same native session from wholly synthetic data. Route durations
/// are explicitly supplied by the UI/caller, not calculated from geography.
pub fn build_demo() -> Result<DemoFixture, String> {
    const WIDTH: usize = 900;
    const HEIGHT: usize = 480;
    let colors = [[161, 91, 127], [114, 152, 109], [89, 125, 179]];
    let mut raster = Raster {
        width: WIDTH,
        height: HEIGHT,
        colors: Vec::with_capacity(WIDTH * HEIGHT),
    };
    let mut pixels_by_province = HashMap::from([(1, 0), (2, 0), (3, 0)]);
    for y in 0..HEIGHT {
        // Small deterministic stagger makes two distinguishable borders.
        let stagger = match (y / 40) % 4 {
            0 => 0,
            1 => 14,
            2 => 0,
            _ => -14,
        };
        let first = (300isize + stagger) as usize;
        let second = (600isize - stagger) as usize;
        for x in 0..WIDTH {
            let index = if x < first {
                0
            } else if x < second {
                1
            } else {
                2
            };
            raster.colors.push(colors[index]);
            *pixels_by_province
                .get_mut(&(index as u32 + 1))
                .expect("synthetic province") += 1;
        }
    }
    let provinces = (1..=3)
        .map(|id| {
            (
                id,
                Province {
                    id,
                    rgb: colors[id as usize - 1],
                    kind: "land".into(),
                    coastal: false,
                    terrain: "plains".into(),
                    continent: 1,
                },
            )
        })
        .collect();
    let states = BTreeMap::from([
        (
            10,
            State {
                id: 10,
                name: "Demo West".into(),
                provinces: vec![1, 2],
            },
        ),
        (
            20,
            State {
                id: 20,
                name: "Demo East".into(),
                provinces: vec![3],
            },
        ),
    ]);
    let by_rgb = colors
        .into_iter()
        .enumerate()
        .map(|(i, rgb)| (rgb, i as u32 + 1))
        .collect();
    let topology = Topology {
        physical_borders: shared_borders(&raster, &by_rgb)?,
        special_links: vec![],
        railways: vec![],
        supply_nodes: vec![],
        warnings: vec![],
    };
    let navigation = NavigationGraph::from_topology([1, 2, 3], &topology, BTreeMap::new())
        .map_err(|e| format!("{e:?}"))?;
    let map = WorldMap {
        provinces,
        states,
        province_to_state: HashMap::from([(1, 10), (2, 10), (3, 20)]),
        raster,
        pixels_by_province,
        unknown_colors: HashMap::new(),
        warnings: vec![],
    };
    let date = Date(1936, 1, 1);
    let history = Snapshot {
        states: BTreeMap::from([
            (
                10,
                read_state_snapshot(
                    "state={id=10 manpower=120 state_category=town history={owner=AAA}}",
                    date,
                )?,
            ),
            (
                20,
                read_state_snapshot("state={id=20 history={owner=BBB}}", date)?,
            ),
        ]),
        country_tags: BTreeSet::from(["AAA".into(), "BBB".into()]),
        unknown_owners: BTreeSet::new(),
        deferred_commands: 0,
    };
    let mut countries = CountryDataset::default();
    countries
        .snapshots
        .insert("AAA".into(), read_country_snapshot("oob=demo_aaa", date)?);
    countries
        .snapshots
        .insert("BBB".into(), read_country_snapshot("", date)?);
    let mut runtime = RuntimeWorld::default();
    for (tag, facts) in &countries.snapshots {
        runtime.insert_country(tag, facts);
    }
    for state in history.states.values() {
        runtime.insert_state(state);
    }
    let palette = CountryPalette {
        colors: BTreeMap::from([
            (
                "AAA".into(),
                CountryColor {
                    rgb: [90, 132, 107],
                    source: ColorSource::MapPalette,
                },
            ),
            (
                "BBB".into(),
                CountryColor {
                    rgb: [91, 124, 170],
                    source: ColorSource::MapPalette,
                },
            ),
        ]),
        diagnostics: vec![],
    };
    let calendar = CivilCalendar::new(DateLabel::new(1936, 1, 1), LeapPolicy::Gregorian)
        .map_err(|e| format!("{e:?}"))?;
    let session =
        OriginalMapSession::from_parts(map, history, runtime, navigation, palette, calendar)?;
    let mut units = UnitsDataset::default();
    units.history.insert("demo_aaa".into(),parse_history_file("demo_aaa.txt".into(),
        "division_template={name=Demo} units={division={name=Marker_One location=1 division_template=Demo} division={name=Marker_Two location=2 division_template=Demo}}")?);
    let mut focus_catalog = Catalog::default();
    if !focus_catalog.add_text(
        "demo/focus.txt".into(),
        FileKind::Focus,
        "focus_tree={id=demo_aaa focus={id=AAA_demo completion_reward={add_political_power=5}}}",
    ) {
        return Err("cannot parse authored demo focus".into());
    }
    // Authored literal event call, not a scheduled or automatically triggered event.
    if !focus_catalog.add_text(
        "demo/events.txt".into(),
        FileKind::Events,
        "add_namespace=demo country_event={id=demo.1 is_triggered_only=yes option={name=demo.1.a AAA={country_event={id=demo.2 hours=2}}}} country_event={id=demo.2 is_triggered_only=yes option={name=demo.2.a add_political_power=5}}",
    ) {
        return Err("cannot parse authored demo event".into());
    }
    let production_catalog = crate::production::Catalog::from_text(
        crate::production::Kind::Equipment,
        "demo/equipment.txt",
        "equipments={demo_equipment={is_archetype=yes} demo_equipment_1={archetype=demo_equipment build_cost_ic=0.5}}",
    );
    focus_catalog.finish();
    Ok(DemoFixture {
        session,
        countries,
        units,
        focus_catalog,
        production_catalog,
    })
}
