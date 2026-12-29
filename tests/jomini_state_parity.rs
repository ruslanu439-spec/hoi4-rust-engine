#![cfg(feature = "jomini-fast")]

use hoi4_data_engine::{WorldMap, parse_state, parse_state_jomini, try_parse_state_jomini};

#[test]
fn guarded_valid_and_malformed_inputs_have_exact_native_results() {
    let cases = [
        "state={id=7 name=STATE_7 provinces={15 23 105}}",
        "\u{feff}state={id=7 history={id=99 provinces={6}} name=\"STATE#7\" # ignore }\n provinces={15 23 105}}",
        "state={id=7 name=x provinces={}}",
        "state={id=7 name=\"name with spaces\" provinces={\"99\" 23 +4}} # trailing comment",
        "state={id=7 name=\"日本語\" provinces={3}}",
        "state={id=7 name=\"escaped \\\"quote\\\"\" provinces={1}}",
        "state={id=7 name=\"escaped \\\\ slash\" provinces={1}}",
        "state={id=7 id=8 name=x name=y provinces={1} provinces={2}}",
        "state={id={ignored=1} id=7 name=x provinces={1}}",
        "state={id=7 name=x ignored={bare { weird = }} provinces={1}}",
        "state={id=7 name=x provinces={1 1 0 4294967295}}",
        "state={id=bad id=7 name=x provinces={1}}",
        "state={id=4294967296 name=x provinces={1}}",
        "state={id=7 name=x provinces={-1}}",
        "state={id=7 name=x provinces={4294967296}}",
        "state={id=7 name=x provinces={list={1}}}",
        "state={id=7 name=x provinces={1} invalid}",
        "state={id=7 name=x provinces={1} foo=}",
        "state={id=7 name=x provinces={1}",
        "state={id=7 name=\"x provinces={1}}",
        "state={id=7 name=x provinces={1}} extra=1",
        "state={id=7 name=x provinces={1}} }",
        "state={id=7 name=x provinces=1}",
        "state={id=7 provinces={1}}",
        "state={name=x provinces={1}}",
        "state={id=7 name=x}",
        "not_state={id=7 name=x provinces={1}}",
        "state={id=7 name=x provinces={1}} state={id=8 name=y provinces={2}}",
    ];
    for text in cases {
        assert_eq!(
            parse_state_jomini(text),
            parse_state(text),
            "input: {text:?}"
        );
    }
    assert!(try_parse_state_jomini(cases[0]).is_some());
    assert!(try_parse_state_jomini(cases[1]).is_some());
    assert!(
        try_parse_state_jomini(cases[7]).is_none(),
        "repeated selected fields should fall back"
    );
    for text in &cases[11..] {
        assert!(
            try_parse_state_jomini(text).is_none(),
            "unsupported/malformed fast candidate: {text}"
        );
    }
}

#[test]
fn deterministic_state_syntax_mutations_match_native_results() {
    let base = b"state={id=71 name=\"STATE 71 # not comment\" history={owner=GER weird={a 2}} provinces={12 23 34}} # end\n";
    let alphabet = b"{}=\"#\\012abc <>!?+-\t\r\n";
    let mut random = 0x0bada55u32;
    let mut next = || {
        random = random.wrapping_mul(1664525).wrapping_add(1013904223);
        random as usize
    };
    let mut fast_count = 0;
    for _ in 0..5000 {
        let mut bytes = base.to_vec();
        let count = 1 + next() % 3;
        for _ in 0..count {
            let offset = next() % bytes.len();
            match next() % 3 {
                0 => {
                    bytes.remove(offset);
                }
                1 => bytes.insert(offset, alphabet[next() % alphabet.len()]),
                _ => bytes[offset] = alphabet[next() % alphabet.len()],
            }
        }
        let text = String::from_utf8(bytes).unwrap();
        let expected = parse_state(&text);
        assert_eq!(parse_state_jomini(&text), expected, "mutation: {text:?}");
        if let Some(fast) = try_parse_state_jomini(&text) {
            assert_eq!(Ok(fast), expected, "accepted invalid mutation: {text:?}");
            fast_count += 1;
        }
    }
    assert!(
        fast_count > 100,
        "mutation corpus should exercise successful fast path"
    );
}

#[test]
#[ignore = "requires local original installation through HOI4_DIR"]
fn original_all_states_and_release_benchmark() {
    use std::{fs, hint::black_box, path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let mut paths: Vec<_> = fs::read_dir(root.join("history/states"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("txt")))
        .collect();
    paths.sort();
    assert_eq!(paths.len(), 1081);
    let texts: Vec<_> = paths
        .iter()
        .map(|p| String::from_utf8_lossy(&fs::read(p).unwrap()).into_owned())
        .collect();
    let originals: Vec<_> = texts
        .iter()
        .map(|text| parse_state(text).unwrap())
        .collect();
    let mut fast_count = 0;
    for (i, text) in texts.iter().enumerate() {
        assert_eq!(
            parse_state_jomini(text).unwrap(),
            originals[i],
            "state file {i}"
        );
        if let Some(fast) = try_parse_state_jomini(text) {
            assert_eq!(fast, originals[i], "fast state file {i}");
            fast_count += 1;
        }
    }
    assert!(fast_count > 0);
    let world = WorldMap::load(&root).unwrap();
    assert_eq!(world.states.len(), originals.len());
    for original in &originals {
        assert_eq!(world.states.get(&original.id), Some(original));
    }
    drop(world);
    let mut old = Vec::new();
    let mut new = Vec::new();
    let rounds = 5;
    let repeats = 10;
    for round in 0..rounds {
        let measure = |parser: fn(&str) -> Result<hoi4_data_engine::State, String>| {
            let now = Instant::now();
            for _ in 0..repeats {
                for text in &texts {
                    black_box(parser(black_box(text)).unwrap());
                }
            }
            now.elapsed().as_secs_f64() * 1000.0
        };
        if round % 2 == 0 {
            old.push(measure(parse_state));
            new.push(measure(parse_state_jomini));
        } else {
            new.push(measure(parse_state_jomini));
            old.push(measure(parse_state));
        }
    }
    old.sort_by(f64::total_cmp);
    new.sort_by(f64::total_cmp);
    eprintln!(
        "original 1081/1081 exact map equality, fast candidates={fast_count}, fallback={}; median {} x 1081 parses: native {:.3} ms vs guarded jomini {:.3} ms ({:.3}x), over {rounds} rounds",
        texts.len() - fast_count,
        repeats,
        old[rounds / 2],
        new[rounds / 2],
        old[rounds / 2] / new[rounds / 2]
    );
}
