//! Pinned, read-only independent audit of the malformed installed NOR history.
//! The synthetic appended brace exists only in this test's memory; neither this
//! audit nor the parser repairs, modifies or infers original campaign content.
use hoi4_data_engine::{
    country::read_country_snapshot,
    history::Date,
    script::{self, Entry, Value},
};
use std::path::PathBuf;

#[test]
#[ignore = "requires pinned original HOI4 installation; set HOI4_DIR"]
fn nor_final_future_block_prefix_matches_in_memory_single_brace_completion_for_1936() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let path = root.join("history/countries/NOR - Norway.txt");
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(bytes.len(), 12_592);
    let text = std::str::from_utf8(&bytes).unwrap();
    assert_eq!(
        script::parse(text).unwrap_err(),
        "line 422: unterminated block"
    );
    let marker = "\n1939.1.1 = {";
    let offset = text.rfind(marker).unwrap() + 1;
    assert_eq!(offset, 11_872);
    let prefix = &text[..offset];
    let prefix_entries = script::parse(prefix).unwrap();
    let completed = format!("{text}\n}}");
    let completed_entries = script::parse(&completed).unwrap();
    assert_eq!(completed_entries.len(), prefix_entries.len() + 1);
    assert_eq!(
        &completed_entries[..prefix_entries.len()],
        prefix_entries.as_slice()
    );
    assert!(
        matches!(completed_entries.last(),Some(Entry::Assign{key,op,value:Value::Block(_)}) if key=="1939.1.1" && op=="=")
    );
    let earlier_dates: Vec<_> = prefix_entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Assign { key, .. }
                if key.split('.').count() == 3
                    && key.split('.').all(|part| part.parse::<u32>().is_ok()) =>
            {
                Some(key.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(earlier_dates, ["1939.1.1", "1939.1.1"]);

    let date = Date(1936, 1, 1);
    let snapshot = read_country_snapshot(prefix, date).unwrap();
    let independent = read_country_snapshot(&completed, date).unwrap();
    assert_eq!(snapshot, independent);
    println!(
        "prefix top-level entries={} suffix bytes={} explicit={:?} politics={:?} popularities={:?} flags={:?} ideas={:?} technology={:?} characters={:?} variables={:?} doctrines={:?} deferred={:?}",
        prefix_entries.len(),
        bytes.len() - offset,
        snapshot.explicit,
        snapshot.politics,
        snapshot.popularities,
        snapshot.flags,
        snapshot.ideas,
        snapshot.technologies,
        snapshot.recruited_character_tokens,
        snapshot.numeric_variables,
        snapshot.declared_doctrines,
        snapshot.deferred
    );

    assert_eq!(snapshot.recruited_character_tokens.len(), 25);
    assert_eq!(snapshot.numeric_variables.len(), 0);
    assert_eq!(snapshot.declared_doctrines.len(), 0);
    assert_eq!(snapshot.deferred.values().sum::<usize>(), 9);
    assert_eq!(snapshot.deferred.get("if"), Some(&8));
    assert_eq!(snapshot.deferred.get("set_global_flag"), Some(&1));
    assert_eq!(snapshot.explicit["capital"], "110");
    assert_eq!(snapshot.explicit["set_stability"], "0.60");
    assert_eq!(snapshot.explicit["set_war_support"], "0.1");
    assert_eq!(snapshot.politics["ruling_party"], "democratic");
    assert_eq!(snapshot.popularities["democratic"], 96.0);
    assert_eq!(snapshot.technologies.len(), 9);
    assert_eq!(snapshot.ideas.len(), 1);
    assert!(snapshot.flags.is_empty());

    // Independent strict baseline, not CountryDataset::load (which may gain an
    // explicitly bounded future-block prefix policy). All data read-only.
    let mut baseline = [0usize; 5];
    let mut unique_recruited = std::collections::BTreeSet::new();
    let mut failures = Vec::new();
    for file in std::fs::read_dir(root.join("history/countries")).unwrap() {
        let path = file.unwrap().path();
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
        {
            continue;
        }
        let raw = std::fs::read(&path).unwrap();
        match read_country_snapshot(&String::from_utf8_lossy(&raw), date) {
            Ok(c) => {
                baseline[0] += 1;
                baseline[1] += c.recruited_character_tokens.len();
                unique_recruited.extend(c.recruited_character_tokens);
                baseline[2] += c.numeric_variables.len();
                baseline[3] += c.declared_doctrines.len();
                baseline[4] += c.deferred.values().sum::<usize>();
            }
            Err(e) => failures.push((path.file_name().unwrap().to_string_lossy().to_string(), e)),
        }
    }
    assert_eq!(baseline, [363, 3380, 1714, 283, 1878]);
    assert_eq!(
        failures,
        [(
            "NOR - Norway.txt".into(),
            "line 422: unterminated block".into()
        )]
    );
    let recovered = [
        baseline[0] + 1,
        baseline[1] + snapshot.recruited_character_tokens.len(),
        baseline[2] + snapshot.numeric_variables.len(),
        baseline[3] + snapshot.declared_doctrines.len(),
        baseline[4] + snapshot.deferred.values().sum::<usize>(),
    ];
    assert_eq!(recovered, [364, 3405, 1714, 283, 1887]);
    assert_eq!(unique_recruited.len(), 3380);
    assert!(
        snapshot
            .recruited_character_tokens
            .is_disjoint(&unique_recruited)
    );
    unique_recruited.extend(snapshot.recruited_character_tokens.iter().cloned());
    assert_eq!(unique_recruited.len(), 3405);
    let characters = hoi4_data_engine::characters::CharacterDataset::load(&root).unwrap();
    assert!(characters.issues.is_empty());
    assert!(
        unique_recruited
            .iter()
            .all(|token| characters.query(token).is_some())
    );
    assert!(snapshot.recruited_character_tokens.iter().all(|token| {
        characters
            .definitions
            .get(token)
            .is_some_and(|definitions| definitions.len() == 1)
    }));
    println!(
        "unique recruited={}; all resolved; all 25 recovered candidates uniquely declared",
        unique_recruited.len()
    );
    println!(
        "strict baseline={baseline:?}, failures={failures:?}, explicit recovery totals={recovered:?}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}
