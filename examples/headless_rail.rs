use hoi4_data_engine::{
    WorldMap,
    history::{Date, Snapshot},
    logistics::LogisticsIndex,
    navigation::NavigationGraph,
    production::{ProductionBook, ProductionKey},
    runtime::RuntimeWorld,
    topology::Topology,
};
use std::path::PathBuf;

fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(path) = args.next() else {
        eprintln!("Usage: cargo run --release --example headless_rail -- <installation>");
        std::process::exit(2);
    };
    if args.next().is_some() {
        eprintln!("Expected exactly one original installation path.");
        std::process::exit(2);
    }
    let root = PathBuf::from(path);
    let map = WorldMap::load(&root).expect("original map");
    let topology = Topology::load(&root, &map).expect("original topology");
    let nav = NavigationGraph::load(&root, &map, &topology).expect("navigation declarations");
    let snapshot = Snapshot::load(&root, Date(1936, 1, 1)).expect("state history");
    let index = LogisticsIndex::from_original(&map, &nav, &snapshot).expect("logistics index");
    let world = RuntimeWorld::load(&root, Date(1936, 1, 1)).expect("explicit runtime owners");
    let route = [6402, 3380, 362];

    let source = ProductionKey {
        country: "GER".into(),
        equipment: "infantry_equipment_0".into(),
    };
    let dest = ProductionKey {
        country: "POL".into(),
        equipment: "infantry_equipment_0".into(),
    };
    let mut capacity = index
        .project_supply_capacity(&[(6402, 3380, 10), (3380, 362, 10)])
        .expect("caller capacity");
    let mut book = ProductionBook::new(100);
    book.observe_initial_stock(source.clone(), 10)
        .expect("synthetic source count");
    book.observe_initial_stock(dest.clone(), 3)
        .expect("synthetic destination count");
    println!(
        "Read-only original route {:?}, explicit endpoints GER and POL; all stock, capacity and hours are synthetic caller inputs.",
        route
    );

    let mut shipment = capacity
        .dispatch_equipment_transfer(&world, &mut book, &source, &dest, 4, &route, &[3, 2], 100)
        .expect("atomic exact dispatch");
    println!(
        "Hour 100: source {:?}, destination {:?}, in-transit reservations {}.",
        book.stock_count(&source),
        book.stock_count(&dest),
        book.pending_stock_escrow_count()
    );
    assert_eq!(book.stock_count(&source), Some(6));
    assert_eq!(book.stock_count(&dest), Some(3));

    let first = shipment
        .advance_budgeted(&world, &mut book, 105, 1)
        .expect("first hop");
    assert!(first.import.is_none());
    assert_eq!(first.timed.clock, 103);
    assert_eq!(book.stock_count(&dest), Some(3));
    println!(
        "Hour 103: intermediate arrival, destination still {:?}.",
        book.stock_count(&dest)
    );

    let before = book.clone();
    assert!(
        shipment
            .advance_budgeted(&world, &mut book, 105, 1)
            .is_err()
    );
    assert_eq!(book, before);
    assert_eq!(shipment.shipment().clock(), 103);
    book.apply_slice(105, &[])
        .expect("caller advances economy clock explicitly");
    let final_batch = shipment
        .advance_budgeted(&world, &mut book, 105, 1)
        .expect("verified terminal delivery");
    let import = final_batch.import.expect("one final import");
    assert_eq!(import.destination_after, 7);
    assert_eq!(book.pending_stock_escrow_count(), 0);
    assert!(
        shipment
            .advance_budgeted(&world, &mut book, 106, 1)
            .expect("completed shipment")
            .import
            .is_none()
    );
    assert_eq!(book.stock_count(&dest), Some(7));
    println!(
        "Hour 105: final destination {:?}, source {:?}, capacity residuals {:?}/{:?}; replay adds nothing.",
        book.stock_count(&dest),
        book.stock_count(&source),
        capacity.residual_capacity(6402, 3380).unwrap(),
        capacity.residual_capacity(3380, 362).unwrap()
    );
    println!(
        "No original campaign, supply, access, controller, train stock, or throughput is inferred."
    );
}
