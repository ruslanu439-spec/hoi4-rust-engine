use hoi4_data_engine::{
    saves::{
        RestoreOptions, SaveError, SaveFormat, load_text_save_reader, restore_save_reader,
        restore_text_save_reader, scan_text_save_reader,
    },
    script,
    triggers::Truth,
};
use std::io::{self, Cursor, Read};

#[test]
fn scan_finds_late_metadata_and_counts_a_large_single_block() {
    let head = b"HOI4txt\r\nroot={ player=BAD child=rgb { 1 2 3 } ";
    let tail = b"} player?=NO player=FIN player=DUP date=1 version=2";
    let count = 200_000;
    let input = head
        .as_slice()
        .chain(Cursor::new(b"x=0 ".repeat(count)))
        .chain(tail.as_slice());
    let len = head.len() + 4 * count + tail.len();
    let summary = scan_text_save_reader(input, len).unwrap();
    assert_eq!(summary.bytes, len);
    assert_eq!(summary.top_level_entries, 6);
    assert_eq!(summary.entries, count + 11);
    assert_eq!(summary.blocks, 2);
    assert_eq!(summary.max_depth, 2);
    assert_eq!(summary.metadata.player.as_deref(), Some("FIN"));
    assert_eq!(summary.metadata.date.as_deref(), Some("1"));
    assert_eq!(summary.metadata.version.as_deref(), Some("2"));
}

struct ShortReads<R>(R, usize);

impl<R: Read> Read for ShortReads<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let len = self.1.min(buf.len());
        self.0.read(&mut buf[..len])
    }
}

#[test]
fn streamed_tree_matches_script_syntax_across_read_boundaries() {
    let body = concat!(
        "\r\n# } \"\rplayer?=BAD player=\"ФИН🌲\" player=duplicate\n",
        "x=rgb # comment\n{ 1 2 3 {} } bare { key=\"a\\\"#}\\\\b\r\nc\\z\" }\n",
        "a!=1 b+=2 c-=3 d>=4 e<=5 f==6 g>7 h<8 z=abc-xy + - ! ?\n",
        "\"\"=\"\" a\u{2003}=\u{a0}b date=1936.1.1.12"
    );
    let input = format!("HOI4txt{body}");
    let expected = script::parse(body).unwrap();
    for size in [1, 2, 3, 7, 19, 1024] {
        let save = load_text_save_reader(ShortReads(input.as_bytes(), size), input.len()).unwrap();
        assert_eq!(save.entries, expected);
        assert_eq!(save.metadata.player.as_deref(), Some("ФИН🌲"));
        assert_eq!(save.metadata.date.as_deref(), Some("1936.1.1.12"));
        let scan = scan_text_save_reader(ShortReads(input.as_bytes(), size), usize::MAX).unwrap();
        assert_eq!(scan.metadata, save.metadata);
        assert_eq!(scan.bytes, input.len());
        assert_eq!(scan.top_level_entries, expected.len());
    }
}

#[test]
fn malformed_tokens_report_the_same_lines_as_the_script_parser() {
    for body in [
        "\rx=\r\n}",
        "\nx={\r# }\ny=tag {",
        "\nx=\r\n",
        "\na=b=c",
        "\n>=3",
        "\n\"one\r\ntwo\"\r}",
        "\nx=\"bad\\\"",
        "\na= >3",
        "\n\"abc",
    ] {
        let input = format!("HOI4txt{body}");
        let expected = script::parse(body).unwrap_err();
        let result = load_text_save_reader(ShortReads(input.as_bytes(), 1), input.len());
        assert!(
            matches!(result, Err(SaveError::MalformedText(ref msg)) if msg == &expected),
            "{body:?}: {result:?}, expected {expected}"
        );
    }
}

#[test]
fn loader_rejects_bad_structure_without_reading_a_large_tail() {
    let mut input = b"HOI4txt\n}"
        .as_slice()
        .chain(io::repeat(b' ').take(4 << 20));
    assert!(matches!(
        load_text_save_reader(&mut input, 5 << 20),
        Err(SaveError::MalformedText(_))
    ));
    assert!(input.get_ref().1.limit() > 3 << 20);
}

#[test]
fn even_a_short_budget_allows_only_one_extra_byte_to_detect_overflow() {
    let bytes = b"HOI4txt\nplayer=FIN";
    for budget in 0..bytes.len() {
        let mut input = Cursor::new(bytes);
        assert!(matches!(
            load_text_save_reader(&mut input, budget),
            Err(SaveError::SizeLimitExceeded { max_bytes }) if max_bytes == budget
        ));
        assert_eq!(input.position(), budget as u64 + 1);
    }
}

#[test]
fn scan_rejects_other_containers_after_only_the_probe() {
    for (prefix, format) in [
        (b"HOI4bin\n", SaveFormat::Hoi4Binary),
        (b"PK\x03\x04junk", SaveFormat::Zip),
        (b"HOI4txtX", SaveFormat::Unknown),
    ] {
        let mut input = prefix.as_slice().chain(Cursor::new([0; 512]));
        assert!(matches!(
            scan_text_save_reader(&mut input, 1024),
            Err(SaveError::UnsupportedFormat(found)) if found == format
        ));
        assert_eq!(input.get_ref().1.position(), 0);
    }
}

#[test]
fn scan_validates_discarded_text_and_distinguishes_truncation_from_size_limit() {
    for bytes in [
        b"HOI4txt\nx={ y=\"\xed\xa0\x80\" }".as_slice(),
        b"HOI4txt\nx=1 #\xf0\x9f",
        b"HOI4txt\nx=1 #\xff",
    ] {
        assert!(matches!(
            scan_text_save_reader(ShortReads(bytes, 1), bytes.len()),
            Err(SaveError::InvalidUtf8)
        ));
    }
    let valid = "HOI4txt\nplayer=🌲".as_bytes();
    assert!(matches!(
        scan_text_save_reader(valid, valid.len() - 1),
        Err(SaveError::SizeLimitExceeded { .. })
    ));
    for bytes in [
        b"HOI4txt\n# only trivia".as_slice(),
        b"HOI4txt\nx={ a=1",
        b"HOI4txt\nx=\"",
    ] {
        assert!(matches!(
            scan_text_save_reader(bytes, bytes.len()),
            Err(SaveError::MalformedText(_))
        ));
    }
}

#[test]
fn scan_counts_anonymous_blocks_and_enforces_the_script_depth_limit() {
    let input = format!("HOI4txt\n{}{}", "{".repeat(256), "}".repeat(256));
    let scan = scan_text_save_reader(input.as_bytes(), input.len()).unwrap();
    assert_eq!(
        (scan.top_level_entries, scan.blocks, scan.max_depth),
        (1, 256, 256)
    );
    let nested = format!("HOI4txt\n{}{}", "x=tag {".repeat(257), "}".repeat(257));
    assert!(matches!(
        scan_text_save_reader(nested.as_bytes(), nested.len()),
        Err(SaveError::MalformedText(_))
    ));
}

#[test]
fn scan_stops_at_first_eof_and_propagates_read_errors_before_it() {
    struct End(bool);
    impl Read for End {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            if std::mem::take(&mut self.0) {
                Ok(0)
            } else {
                Err(io::Error::other("read failed"))
            }
        }
    }
    let bytes = b"HOI4txt\nx=1".as_slice();
    assert!(matches!(
        scan_text_save_reader(bytes.chain(End(false)), 1024),
        Err(SaveError::Io(_))
    ));
    assert_eq!(
        scan_text_save_reader(bytes.chain(End(true)), 1024)
            .unwrap()
            .entries,
        1
    );
}

#[test]
fn selected_scopes_only_restore_direct_explicit_facts() {
    let input = br#"HOI4txt
    countries={ ENG={stability=2} GER={
        stability=0.65 war_support=0.6 politics={political_power=2.14 ruling_party=democratic}
        history={stability=0.1} political_power=999
    } }
    states={1={owner="MAD" state_category=large_city extra={owner=WRONG}} 2={owner=GER}}
    x={countries={FRA={}}} player=GER date="1936.1.1.12"
    "#;
    let options = RestoreOptions {
        countries: Some(&["GER", "FRA"]),
        states: Some(&[1]),
        ..Default::default()
    };
    let restored = restore_text_save_reader(ShortReads(input.as_slice(), 1), &options).unwrap();
    let world = restored.world;
    assert_eq!(restored.summary.metadata.player.as_deref(), Some("GER"));
    assert_eq!((world.countries.len(), world.states.len()), (1, 1));
    assert_eq!(world.countries["GER"].country_political_power, Some(2.14));
    assert_eq!(
        world.eval_country(
            "GER",
            &script::parse(
                "tag=GER has_stability>0.6 has_war_support>0.5 has_government=democratic"
            )
            .unwrap()
        ),
        Truth::True
    );
    assert_eq!(
        world.eval_state(
            1,
            &script::parse("is_owned_by=MAD has_state_category=large_city").unwrap()
        ),
        Truth::True
    );
    assert_eq!(world.countries["GER"].triggers.country.has_war, None);
    assert!(
        world.countries["GER"]
            .triggers
            .country
            .controlled_states
            .is_empty()
    );
}

#[test]
fn restore_rejects_ambiguous_or_invalid_selected_facts_and_bounds_output() {
    for body in [
        "countries={GER={stability=NaN}}",
        "countries={GER={war_support=1.01}}",
        "states={1={owner=AUS owner=GER}}",
        "states={1={} 1={}}",
        "countries={GER={} GER={}}",
        "countries={GER={politics={political_power=inf}}}",
        "states={1={owner=GER}} x={",
    ] {
        let input = format!("HOI4txt\n{body}");
        assert!(
            matches!(
                restore_text_save_reader(input.as_bytes(), &Default::default()),
                Err(SaveError::MalformedText(_))
            ),
            "{body}"
        );
    }
    let options = RestoreOptions {
        max_records: 1,
        max_scalar_bytes: 4,
        ..Default::default()
    };
    for body in [
        "countries={GER={}} states={1={}}",
        "version=12345",
        "states={1={state_category=large_city}}",
    ] {
        let input = format!("HOI4txt\n{body}");
        assert!(matches!(
            restore_text_save_reader(input.as_bytes(), &options),
            Err(SaveError::RestoreLimit(_))
        ));
    }
    let input = format!(
        "HOI4txt\nignored=\"{}\" states={{1={{owner?=GER}}}}",
        "a".repeat(200_000)
    );
    let save = restore_text_save_reader(input.as_bytes(), &options).unwrap();
    assert_eq!(save.world.states[&1].triggers.state.owner, None);
}

const TEXT: &[u8] = b"HOI4txt\nstates={1={owner=GER}}";
const CRC: u32 = 0xfe85ea90;

fn archive(name: &[u8], payload: &[u8], method: u16, size: u32, crc: u32) -> Vec<u8> {
    let mut common = vec![20, 0, 0, 0];
    common.extend(method.to_le_bytes());
    common.extend([0; 4]);
    common.extend(crc.to_le_bytes());
    common.extend((payload.len() as u32).to_le_bytes());
    common.extend(size.to_le_bytes());
    common.extend((name.len() as u16).to_le_bytes());
    common.extend([0; 2]);
    let mut bytes = b"PK\x03\x04".to_vec();
    bytes.extend(&common);
    bytes.extend(name);
    bytes.extend(payload);
    let start = bytes.len() as u32;
    bytes.extend(b"PK\x01\x02\x14\x00");
    bytes.extend(&common);
    bytes.extend([0; 14]);
    bytes.extend(name);
    let length = bytes.len() as u32 - start;
    bytes.extend(b"PK\x05\x06\x00\x00\x00\x00\x01\x00\x01\x00");
    bytes.extend(length.to_le_bytes());
    bytes.extend(start.to_le_bytes());
    bytes.extend([0; 2]);
    bytes
}

#[test]
fn stored_zip_and_plain_text_produce_the_same_selected_world() {
    let options = RestoreOptions::default();
    let plain = restore_save_reader(Cursor::new(TEXT), &options).unwrap();
    let zip = archive(b"gamestate", TEXT, 0, 30, CRC);
    let decoded = restore_save_reader(Cursor::new(zip), &options).unwrap();
    assert_eq!(decoded.format, SaveFormat::Zip);
    assert_eq!(decoded.summary, plain.summary);
    assert_eq!(
        decoded.world.states[&1].triggers.state.owner.as_deref(),
        Some("GER")
    );
}

#[test]
fn archive_validation_checks_both_headers_crc_lengths_and_eof() {
    let zip = archive(b"gamestate", TEXT, 0, 30, CRC);
    let parse = |bytes: &[u8]| restore_save_reader(Cursor::new(bytes), &Default::default());
    for end in 0..zip.len() {
        assert!(parse(&zip[..end]).is_err(), "cut {end}");
    }
    for index in [
        4,
        6,
        8,
        14,
        18,
        22,
        26,
        28,
        30,
        39 + 25,
        69,
        69 + 42,
        zip.len() - 12,
        zip.len() - 6,
    ] {
        let mut bad = zip.clone();
        bad[index] ^= 1;
        assert!(parse(&bad).is_err(), "byte {index}");
    }
    for bad in [
        archive(b"../gamestate", TEXT, 0, 30, CRC),
        archive(b"gamestate", TEXT, 0, 30, 0),
        archive(b"gamestate", TEXT, 0, 31, CRC),
        archive(b"gamestate", TEXT, 99, 30, CRC),
        archive(b"gamestate", b"HOI4bin\x00", 0, 8, 0),
    ] {
        assert!(parse(&bad).is_err());
    }
    for opts in [
        RestoreOptions {
            max_input_bytes: zip.len() - 1,
            ..Default::default()
        },
        RestoreOptions {
            max_text_bytes: 29,
            ..Default::default()
        },
    ] {
        assert!(matches!(
            restore_save_reader(Cursor::new(&zip), &opts),
            Err(SaveError::SizeLimitExceeded { .. })
        ));
    }
}

// Independent raw DEFLATE streams from Python zlib, wbits=-15.
const FIXED: &[u8] = &[
    243, 240, 247, 52, 41, 169, 40, 225, 42, 46, 73, 44, 73, 45, 182, 173, 54, 180, 173, 206, 47,
    207, 75, 45, 178, 117, 119, 13, 170, 173, 5, 0,
];
const DYNAMIC: &[u8] = &[
    237, 194, 177, 9, 131, 80, 20, 0, 192, 222, 41, 4, 123, 73, 161, 229, 47, 37, 177, 10, 100, 3,
    19, 44, 62, 72, 4, 125, 1, 69, 220, 61, 123, 200, 113, 247, 120, 246, 77, 108, 81, 124, 230,
    223, 55, 150, 60, 174, 233, 184, 119, 175, 116, 172, 49, 188, 243, 148, 99, 79, 183, 186, 61,
    207, 162, 218, 74, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 174, 224, 15,
];

#[test]
fn deflate_handles_stored_fixed_and_dynamic_blocks() {
    let mut raw = vec![1, 30, 0, 225, 255];
    raw.extend(TEXT);
    for payload in [raw.as_slice(), FIXED] {
        let zip = archive(b"gamestate", payload, 8, 30, CRC);
        let save = restore_save_reader(Cursor::new(zip), &Default::default()).unwrap();
        assert_eq!(
            save.world.states[&1].triggers.state.owner.as_deref(),
            Some("GER")
        );
    }
    let zip = archive(b"campaign.hoi4", DYNAMIC, 8, 18041, 0x03fd12c1);
    let save = restore_save_reader(Cursor::new(zip), &Default::default()).unwrap();
    assert_eq!(
        save.world.countries["GER"].triggers.country.stability,
        Some(0.5)
    );
    assert_eq!(save.summary.bytes, 18041);
}

#[test]
fn deflate_requires_exact_sizes_valid_stream_and_complete_checksum() {
    let mut trailing = FIXED.to_vec();
    trailing.push(0);
    for data in [
        &[7][..],
        &[1, 30, 0, 0, 0],
        &[3, 2, 0],
        &[5, 0, 0, 0, 0],
        &FIXED[..31],
        &trailing,
    ] {
        let zip = archive(b"gamestate", data, 8, 30, CRC);
        assert!(
            restore_save_reader(Cursor::new(zip), &Default::default()).is_err(),
            "{data:?}"
        );
    }
    for (size, crc) in [
        (18040, 0x03fd12c1),
        (18042, 0x03fd12c1),
        (18041, 0),
        (50, 0),
    ] {
        let zip = archive(b"gamestate", DYNAMIC, 8, size, crc);
        assert!(restore_save_reader(Cursor::new(zip), &Default::default()).is_err());
    }
    let opts = RestoreOptions {
        max_text_bytes: 1024,
        ..Default::default()
    };
    let zip = archive(b"gamestate", DYNAMIC, 8, 18041, 0x03fd12c1);
    assert!(matches!(
        restore_save_reader(Cursor::new(zip), &opts),
        Err(SaveError::SizeLimitExceeded { .. })
    ));
}

#[test]
fn very_long_state_keys_do_not_alias_short_ids() {
    let input = b"HOI4txt\nstates={0000000000000001XYZ={owner=GER} 1={owner=ENG}}";
    let save = restore_text_save_reader(input.as_slice(), &Default::default()).unwrap();
    assert_eq!(
        save.world.states[&1].triggers.state.owner.as_deref(),
        Some("ENG")
    );
}

#[test]
fn zip_rejects_non_regular_entries_and_consistently_unsupported_flags() {
    let base = archive(b"gamestate", TEXT, 0, 30, CRC);
    let dir = 39 + TEXT.len();
    for flag in [1, 0x40, 0x2000] {
        let mut bytes = base.clone();
        bytes[6..8].copy_from_slice(&u16::to_le_bytes(flag));
        bytes[dir + 8..dir + 10].copy_from_slice(&u16::to_le_bytes(flag));
        assert!(restore_save_reader(Cursor::new(bytes), &Default::default()).is_err());
    }
    for attributes in [0x10u32, 0o120777 << 16] {
        let mut bytes = base.clone();
        bytes[dir + 5] = 3;
        bytes[dir + 38..dir + 42].copy_from_slice(&attributes.to_le_bytes());
        assert!(restore_save_reader(Cursor::new(bytes), &Default::default()).is_err());
    }
}

#[test]
fn zip_descriptor_with_or_without_signature_must_match_the_directory() {
    for signature in [false, true] {
        let mut bytes = archive(b"gamestate", FIXED, 8, 30, CRC);
        let after = 39 + FIXED.len();
        bytes[6] = 8;
        bytes[after + 8] = 8;
        let mut descriptor = Vec::new();
        if signature {
            descriptor.extend(b"PK\x07\x08");
        }
        descriptor.extend_from_slice(&bytes[14..26]);
        bytes[14..26].fill(0);
        let dir = (after + descriptor.len()) as u32;
        bytes.splice(after..after, descriptor);
        let n = bytes.len();
        bytes[n - 6..n - 2].copy_from_slice(&dir.to_le_bytes());
        let opts = RestoreOptions {
            max_input_bytes: n,
            max_text_bytes: 30,
            ..Default::default()
        };
        assert_eq!(
            restore_save_reader(Cursor::new(&bytes), &opts)
                .unwrap()
                .summary
                .bytes,
            30
        );
        bytes[after + 5] ^= 1;
        assert!(restore_save_reader(Cursor::new(bytes), &opts).is_err());
    }
}

const FACTS: &str = r#"HOI4txt
countries={
    MAD={
        flags={ a_country_flag_with_a_long_name={ value=1 date="854.1.1.21" days=31 } }
        variables={ random={ 1 2 } ammo_ratio_var=-0.38223 key_longer_than_16^0=0 key_longer_than_16^num=1 }
        cores={ 1 2 99 } claims={ 3 }
    }
    MZB={ cores={ 1 } claims={ 2 } variables={x=3} }
}
states={ 1={owner=MZB variables={energy_generation=0.06 random={ 3 4 }}} 2={} 3={} }
"#;

#[test]
fn explicit_flags_variables_and_territories_survive_short_reads_and_reversed_order() {
    let save =
        restore_text_save_reader(ShortReads(FACTS.as_bytes(), 1), &Default::default()).unwrap();
    let world = save.world;
    assert_eq!(world.states.len(), 3);
    assert_eq!(
        world.eval_country(
            "MAD",
            &script::parse("has_country_flag=a_country_flag_with_a_long_name").unwrap()
        ),
        Truth::True
    );
    assert_eq!(
        world.eval_country("MAD", &script::parse("has_country_flag=absent").unwrap()),
        Truth::Unknown
    );
    let vars = &world.countries["MAD"].variables;
    assert_eq!(vars.len(), 3);
    assert_eq!(vars["ammo_ratio_var"], -0.38223);
    assert_eq!(vars["key_longer_than_16^0"], 0.0);
    assert_eq!(vars["key_longer_than_16^num"], 1.0);
    assert_eq!(world.states[&1].variables.len(), 1);
    assert_eq!(world.states[&1].variables["energy_generation"], 0.06);
    assert_eq!(
        world.eval_state(
            1,
            &script::parse("is_core_of=MAD is_core_of=MZB is_owned_by=MZB").unwrap()
        ),
        Truth::True
    );
    assert_eq!(
        world.eval_state(
            2,
            &script::parse("is_core_of=MAD is_claimed_by=MZB").unwrap()
        ),
        Truth::True
    );
    assert_eq!(
        world.eval_state(3, &script::parse("is_claimed_by=MAD").unwrap()),
        Truth::True
    );
    assert_eq!(
        world.eval_state(3, &script::parse("is_core_of=MAD").unwrap()),
        Truth::Unknown
    );
}

#[test]
fn synthetic_root_flags_and_local_flags_do_not_establish_global_facts() {
    // These root entries are synthetic lookalikes, not evidence of a save format.
    let text = br#"HOI4txt
        flags={shared={value=1} off={value=0}}
        global_flags={other=yes}
        set_global_flag=from_script
        countries={GER={flags={shared={value=1 date="1936.1.1.12"}}}}
        states={7={owner=GER}}
    "#;
    let options = RestoreOptions {
        max_facts: 1,
        max_fact_name_bytes: 6,
        ..Default::default()
    };
    let save = restore_text_save_reader(ShortReads(text.as_slice(), 1), &options).unwrap();
    let world = save.world;
    assert_eq!(
        world.eval_country("GER", &script::parse("has_country_flag=shared").unwrap()),
        Truth::True
    );
    assert!(world.global_flags.is_empty());
    for name in ["shared", "off", "other", "from_script", "absent"] {
        let check = script::parse(&format!("has_global_flag={name}")).unwrap();
        assert_eq!(world.eval_country("GER", &check), Truth::Unknown, "{name}");
        assert_eq!(world.eval_state(7, &check), Truth::Unknown, "{name}");
    }
}

#[test]
fn skipped_root_flags_still_require_valid_syntax_and_preserve_local_duplicate_errors() {
    let truncated = b"HOI4txt\nflags={entry={value=1}";
    assert!(matches!(
        restore_text_save_reader(truncated.as_slice(), &Default::default()),
        Err(SaveError::MalformedText(_))
    ));
    let duplicate = b"HOI4txt\nflags={entry={value=1}}\ncountries={GER={flags={entry={value=1}\nentry={value=1}}}}";
    let err = restore_text_save_reader(duplicate.as_slice(), &Default::default()).unwrap_err();
    assert!(
        matches!(err, SaveError::MalformedText(msg) if msg.contains("line 4") && msg.contains("duplicate country flag"))
    );
}

#[test]
fn selected_records_ignore_unselected_data_and_unconfirmed_fields() {
    let text = br#"HOI4txt
        flags={global={value=1}} variables={global=2}
        states={7={owner=GER flags={} variables={random={1 2} x=2 nested={bad=9}}}
                8={variables={a=1 a=2}}}
        countries={GER={
            nested={cores={7} flags={no={value=1}} variables={no=3}}
            flags={empty={} dated={date="1936.1.1.12"} other={value=0} extra={child={value=1}}}
            variables={random={42 43} unknown={x=1} ignored?=3}
            claims={7 8}
        } FRA={variables={n=1 n=2}}}
    "#;
    let options = RestoreOptions {
        countries: Some(&["GER"]),
        states: Some(&[7]),
        ..Default::default()
    };
    let save = restore_text_save_reader(text.as_slice(), &options).unwrap();
    assert_eq!(
        (save.world.countries.len(), save.world.states.len()),
        (1, 1)
    );
    let country = &save.world.countries["GER"];
    assert!(country.variables.is_empty() && country.triggers.country.flags.is_empty());
    let state = &save.world.states[&7];
    assert_eq!(state.variables.len(), 1);
    assert_eq!(state.variables["x"], 2.0);
    assert!(state.state_flags.is_empty() && state.triggers.state.cores.is_empty());
    assert_eq!(state.triggers.state.claims.get("GER"), Some(&true));
}

#[test]
fn duplicate_or_damaged_observations_fail_the_whole_restore() {
    for body in [
        "countries={GER={flags={a={value=1 value=1}}}}",
        "countries={GER={flags={a={value=1} a={value=1}}}}",
        "countries={GER={variables={long_variable_name_1=1 long_variable_name_1=2}}}",
        "states={1={variables={a=0} variables={a=1}}}",
        "countries={GER={variables={a=NaN}}}",
        "states={1={variables={a=inf}}}",
        "states={1={}} countries={GER={cores={1 1}}}",
        "states={1={}} countries={GER={claims={1} claims={1}}}",
        "countries={GER={cores={0}}}",
        "countries={GER={claims={4294967296}}}",
        "countries={GER={cores={1 x=2}}}",
        "countries={GER={claims={{1}}}}",
        "countries={GER={variables={a=1} cores={1",
    ] {
        let input = format!("HOI4txt\n{body}");
        assert!(
            matches!(
                restore_text_save_reader(input.as_bytes(), &Default::default()),
                Err(SaveError::MalformedText(_))
            ),
            "{body}"
        );
    }
}

#[test]
fn zip_checks_and_additional_fact_limits_are_inclusive() {
    let text = b"HOI4txt\nstates={7={variables={x=-1}}} countries={GER={flags={active={value=1 date=\"1936.1.1.12\"}} cores={7}}}";
    let zip = archive(b"gamestate", text, 0, text.len() as u32, 0x701b9750);
    let exact = RestoreOptions {
        max_records: 2,
        max_facts: 3,
        max_fact_name_bytes: 10,
        ..Default::default()
    };
    let save = restore_save_reader(Cursor::new(&zip), &exact).unwrap();
    assert!(save.world.global_flags.is_empty());
    assert_eq!(
        save.world
            .eval_state(7, &script::parse("has_global_flag=active").unwrap()),
        Truth::Unknown
    );
    assert_eq!(save.world.states[&7].variables["x"], -1.0);
    assert_eq!(
        save.world.states[&7].triggers.state.cores.get("GER"),
        Some(&true)
    );
    assert_eq!(
        save.world.countries["GER"]
            .triggers
            .country
            .flags
            .get("active"),
        Some(&true)
    );
    for options in [
        RestoreOptions {
            max_facts: 2,
            ..exact
        },
        RestoreOptions {
            max_fact_name_bytes: 9,
            ..exact
        },
        RestoreOptions {
            max_scalar_bytes: 5,
            ..exact
        },
    ] {
        assert!(matches!(
            restore_save_reader(Cursor::new(&zip), &options),
            Err(SaveError::RestoreLimit(_))
        ));
    }
    let bad = archive(b"gamestate", text, 0, text.len() as u32, 0x701b9751);
    assert!(matches!(
        restore_save_reader(Cursor::new(bad), &exact),
        Err(SaveError::InvalidArchive(_))
    ));
    let long = format!(
        "HOI4txt\nstates={{1={{variables={{{}=1}}}}}}",
        "v".repeat(5000)
    );
    assert!(matches!(
        restore_text_save_reader(long.as_bytes(), &Default::default()),
        Err(SaveError::RestoreLimit(_))
    ));
}

#[test]
fn limits_apply_to_selected_facts_only_and_ignore_random_blocks() {
    let data = b"HOI4txt\ncountries={GER={variables={random={123 456} nested_extension={x=5} a=0} cores={3 4}} FRA={variables={other=200}}} states={3={} 4={}}";
    let options = RestoreOptions {
        countries: Some(&["GER"]),
        states: Some(&[3]),
        max_records: 2,
        max_facts: 2,
        max_fact_name_bytes: 4,
        max_scalar_bytes: 3,
        ..Default::default()
    };
    let save = restore_text_save_reader(data.as_slice(), &options).unwrap();
    assert_eq!(save.world.countries["GER"].variables.len(), 1);
    assert_eq!(save.world.countries["GER"].variables["a"], 0.0);
    assert_eq!(
        save.world.states[&3].triggers.state.cores.get("GER"),
        Some(&true)
    );
    assert!(!save.world.states.contains_key(&4));
    assert!(!save.world.countries.contains_key("FRA"));
}

fn assert_unknown_country_observations(save: &hoi4_data_engine::saves::RestoredSave) {
    let world = &save.world;
    let country = &world.countries["GER"].triggers.country;
    assert_eq!(country.manpower, None);
    assert_eq!(country.fuel, None);
    assert_eq!(country.fuel_ratio, None);
    assert_eq!(country.surrender_progress, None);
    assert_eq!(country.divisions, None);

    // The original country predicates are supported, but each needs its own observation.
    for predicate in [
        "has_manpower < 49999",
        "has_fuel < 60000",
        "fuel_ratio < 0.9",
        "surrender_progress < 0.5",
        "num_divisions > 15",
    ] {
        let entries = script::parse(predicate).unwrap();
        assert_eq!(
            world.eval_country("GER", &entries),
            Truth::Unknown,
            "{predicate}"
        );
    }
}

#[test]
fn same_named_variables_remain_literal_in_streams_and_zip() {
    let input = b"HOI4txt\ncountries={GER={stability=0.75 variables={manpower=0 fuel=60000.5 fuel_k=60 fuel_ratio=0.9 surrender_progress=0.5 num_divisions=17}}}";
    let options = RestoreOptions {
        max_facts: 6,
        max_text_bytes: input.len(),
        ..Default::default()
    };
    // CRC32 of this synthetic plaintext, computed independently with zlib.
    let zip = archive(b"gamestate", input, 0, input.len() as u32, 0x331e1f99);
    for save in [
        restore_text_save_reader(ShortReads(input.as_slice(), 1), &options).unwrap(),
        restore_save_reader(Cursor::new(zip), &options).unwrap(),
    ] {
        assert_unknown_country_observations(&save);
        let facts = &save.world.countries["GER"];
        assert_eq!(facts.triggers.country.stability, Some(0.75));
        for (name, value) in [
            ("manpower", 0.0),
            ("fuel", 60000.5),
            ("fuel_k", 60.0),
            ("fuel_ratio", 0.9),
            ("surrender_progress", 0.5),
            ("num_divisions", 17.0),
        ] {
            assert_eq!(facts.variables[name], value);
        }
    }
    let limited = RestoreOptions {
        max_facts: 5,
        ..options
    };
    assert!(matches!(
        restore_text_save_reader(input.as_slice(), &limited),
        Err(SaveError::RestoreLimit(_))
    ));
}

#[test]
fn partial_blocks_and_script_names_do_not_supply_country_totals() {
    // Deliberate lookalikes, not a proposed HOI4txt schema.
    let data = br#"HOI4txt
        states={1={owner=GER manpower=322900}}
        countries={
            GER={
                war_support=0.4 set_fuel_ratio=0.8
                manpower={available=10} fuel={amount=5 capacity=10}
                units={division={name="sample"}}
                history={surrender_progress=1 num_divisions=1}
                has_manpower>100 has_fuel<500 fuel_ratio>0.5
                surrender_progress<0.5 num_divisions>15
            }
            FRA={variables={fuel=1 fuel=2}}
        }
    "#;
    let options = RestoreOptions {
        countries: Some(&["GER"]),
        max_records: 2,
        max_facts: 0,
        max_scalar_bytes: 3,
        ..Default::default()
    };
    let save = restore_text_save_reader(data.as_slice(), &options).unwrap();
    assert_eq!(save.world.countries.len(), 1);
    assert_eq!(
        save.world.countries["GER"].triggers.country.war_support,
        Some(0.4)
    );
    assert_eq!(
        save.world.states[&1].triggers.state.owner.as_deref(),
        Some("GER")
    );
    assert_unknown_country_observations(&save);

    let err = restore_text_save_reader(data.as_slice(), &Default::default()).unwrap_err();
    assert!(
        matches!(err, SaveError::MalformedText(msg) if msg.contains("duplicate numeric variable"))
    );
}

#[test]
fn unverified_country_keys_do_not_alias_verified_ratios() {
    let data = b"HOI4txt\ncountries={GER={manpower=100 fuel=8 fuel_ratio=0.7 surrender_progress=0.1 num_divisions=5 stability=0.6 war_support=0.2}}";
    let save = restore_text_save_reader(data.as_slice(), &Default::default()).unwrap();
    let country = &save.world.countries["GER"].triggers.country;
    assert_eq!(country.stability, Some(0.6));
    assert_eq!(country.war_support, Some(0.2));
    assert_unknown_country_observations(&save);
}
