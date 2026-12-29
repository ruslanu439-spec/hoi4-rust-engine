use hoi4_data_engine::mod_overlay::{LayeredFiles, SubtreeLayer, parse_descriptor_replace_paths};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static SEQ: AtomicU64 = AtomicU64::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "hoi4-overlay-{}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    fn dir(&self, rel: &str) -> PathBuf {
        let p = self.0.join(rel);
        fs::create_dir_all(&p).unwrap();
        p
    }
    fn file(&self, rel: &str, content: &str) -> PathBuf {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, content).unwrap();
        p
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn ordered_layers_keep_base_files_and_replace_only_exact_relative_paths() {
    let f = Fixture::new();
    let base = f.dir("base");
    let first = f.dir("first");
    let second = f.dir("second");
    f.file("base/history/a.txt", "base only");
    f.file("base/history/sub/shared.txt", "base shared");
    f.file("first/history/sub/shared.txt", "first shared");
    f.file("first/history/b.txt", "first only");
    f.file("second/history/sub/shared.txt", "second shared");
    f.file("second/history/c.txt", "second only");
    f.file("second/common/unrelated.txt", "not history");
    let overlay = LayeredFiles::build(
        &base,
        &[first.clone(), second.clone()],
        Path::new("history"),
    )
    .unwrap();
    let paths: Vec<_> = overlay
        .files()
        .iter()
        .map(|file| file.relative.clone())
        .collect();
    assert_eq!(
        paths,
        [
            "history/a.txt",
            "history/b.txt",
            "history/c.txt",
            "history/sub/shared.txt"
        ]
        .map(PathBuf::from)
    );
    let file = overlay
        .get(Path::new("history/sub/shared.txt"))
        .unwrap()
        .unwrap();
    assert_eq!(file.layer, 2);
    assert_eq!(
        file.source,
        fs::canonicalize(second.join("history/sub/shared.txt")).unwrap()
    );
    assert_eq!(fs::read_to_string(&file.source).unwrap(), "second shared");
    assert_eq!(
        fs::read_to_string(base.join("history/sub/shared.txt")).unwrap(),
        "base shared"
    );
    assert_eq!(
        fs::read_to_string(first.join("history/sub/shared.txt")).unwrap(),
        "first shared"
    );
    assert_eq!(
        overlay
            .get(Path::new("history/a.txt"))
            .unwrap()
            .unwrap()
            .layer,
        0
    );
    assert!(
        overlay
            .get(Path::new("history/absent.txt"))
            .unwrap()
            .is_none()
    );
    assert!(
        overlay
            .get(Path::new("common/unrelated.txt"))
            .unwrap()
            .is_none()
    );
}

#[test]
fn traversal_and_absolute_paths_are_rejected() {
    let f = Fixture::new();
    let base = f.dir("base");
    f.file("outside.txt", "not allowed");
    f.file("base/history/test.txt", "in base");
    assert!(LayeredFiles::build(&base, &[], Path::new("../")).is_err());
    assert!(LayeredFiles::build(&base, &[], &f.0).is_err());
    assert!(LayeredFiles::build(&base, &[], Path::new("history/../history")).is_err());
    let overlay = LayeredFiles::build(&base, &[], Path::new("history")).unwrap();
    assert!(overlay.get(Path::new("../outside.txt")).is_err());
    assert!(overlay.get(&f.0.join("outside.txt")).is_err());
}

#[test]
fn absent_prefix_is_empty_but_missing_layer_root_is_an_error() {
    let f = Fixture::new();
    let base = f.dir("base");
    let first = f.dir("first");
    let overlay = LayeredFiles::build(&base, &[first], Path::new("history")).unwrap();
    assert!(overlay.files().is_empty());
    assert!(LayeredFiles::build(&base, &[f.0.join("not-a-layer")], Path::new("history")).is_err());
}

#[test]
fn conflicting_file_and_directory_are_rejected_not_guessed() {
    let f = Fixture::new();
    let base = f.dir("base");
    let first = f.dir("first");
    f.file("base/history/a", "file");
    f.file("first/history/a/nested.txt", "directory");
    assert!(LayeredFiles::build(&base, &[first], Path::new("history")).is_err());
}

#[test]
fn case_variants_are_ambiguous_not_silently_selected() {
    let f = Fixture::new();
    let base = f.dir("base");
    let first = f.dir("first");
    f.file("base/history/FILE.txt", "base");
    f.file("first/history/file.txt", "mod");
    assert!(LayeredFiles::build(&base, &[first], Path::new("history")).is_err());
}

#[cfg(any(unix, windows))]
#[test]
fn symlink_escape_is_rejected_when_creation_is_supported() {
    let f = Fixture::new();
    let base = f.dir("base");
    let outside = f.dir("outside");
    f.dir("base/history");
    f.file("outside/secret.txt", "do not index");
    let linked = base.join("history/link");
    #[cfg(unix)]
    let result = std::os::unix::fs::symlink(&outside, &linked);
    #[cfg(windows)]
    let result = std::os::windows::fs::symlink_dir(&outside, &linked);
    if let Err(error) = result {
        #[cfg(windows)]
        if error.raw_os_error() == Some(1314)
            || error.kind() == std::io::ErrorKind::PermissionDenied
        {
            eprintln!("symlink creation unavailable: {error}");
            return;
        }
        panic!("failed to create symlink fixture: {error}");
    }
    assert!(LayeredFiles::build(&base, &[], Path::new("history")).is_err());
    assert!(LayeredFiles::build(&base, &[], Path::new("history/link")).is_err());
}

#[cfg(windows)]
#[test]
fn windows_junction_escape_is_rejected_without_reading_target() {
    let f = Fixture::new();
    let base = f.dir("base");
    let outside = f.dir("outside");
    f.dir("base/history");
    let secret = f.file("outside/secret.txt", "do not index");
    let linked = base.join("history/junction");
    let status=std::process::Command::new("powershell.exe")
        .args(["-NoProfile","-NonInteractive","-Command","New-Item -ItemType Junction -Path $env:HOI4_OVERLAY_LINK -Target $env:HOI4_OVERLAY_TARGET -ErrorAction Stop | Out-Null"])
        .env("HOI4_OVERLAY_LINK",&linked).env("HOI4_OVERLAY_TARGET",&outside)
        .status().unwrap();
    assert!(status.success(), "junction fixture creation failed");
    let scan = LayeredFiles::build(&base, &[], Path::new("history"));
    let direct = LayeredFiles::build(&base, &[], Path::new("history/junction"));
    fs::remove_dir(&linked).unwrap();
    assert!(scan.is_err());
    assert!(direct.is_err());
    assert_eq!(fs::read_to_string(secret).unwrap(), "do not index");
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn original_state_history_index_matches_installed_revision() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let index = LayeredFiles::build(&root, &[], Path::new("history/states")).unwrap();
    assert_eq!(index.files().len(), 1081);
    assert!(index.files().iter().all(|entry| entry.layer == 0
        && entry.source.is_file()
        && entry.relative.extension().is_some_and(|e| e == "txt")));
}

#[test]
fn explicit_subtree_replacement_masks_previous_layers_only() {
    let f = Fixture::new();
    let base = f.dir("base");
    let first = f.dir("first");
    let second = f.dir("second");
    let third = f.dir("third");
    f.file("base/history/states/a.txt", "hidden base");
    f.file("base/history/states2/neighbor.txt", "unrelated");
    f.file("base/history/countries/c.txt", "unrelated");
    f.file("first/history/states/sub/b.txt", "hidden mod");
    f.file("second/history/states/new.txt", "replacement");
    f.file("third/history/states/later.txt", "later merge");
    let layers = [
        SubtreeLayer {
            root: first,
            replace_subtrees: vec![],
        },
        SubtreeLayer {
            root: second,
            replace_subtrees: vec!["history/states".into()],
        },
        SubtreeLayer {
            root: third,
            replace_subtrees: vec![],
        },
    ];
    let whole = LayeredFiles::build_with_subtree_replacements(&base, &layers, Path::new("history"))
        .unwrap();
    let paths: Vec<_> = whole
        .files()
        .iter()
        .map(|entry| (entry.relative.clone(), entry.layer))
        .collect();
    assert_eq!(
        paths,
        vec![
            ("history/countries/c.txt".into(), 0),
            ("history/states/later.txt".into(), 3),
            ("history/states/new.txt".into(), 2),
            ("history/states2/neighbor.txt".into(), 0),
        ]
    );
    let subset = LayeredFiles::build_with_subtree_replacements(
        &base,
        &layers,
        Path::new("history/states/sub"),
    )
    .unwrap();
    assert!(subset.files().is_empty());
    assert_eq!(
        fs::read_to_string(base.join("history/states/a.txt")).unwrap(),
        "hidden base"
    );
}

#[test]
fn replacement_allows_empty_subtree_but_rejects_unsafe_targets() {
    let f = Fixture::new();
    let base = f.dir("base");
    let layer = f.dir("mod");
    f.file("base/history/states/a.txt", "base");
    f.file("base/history/file.txt", "not directory");
    let with_path = |path: &str| SubtreeLayer {
        root: layer.clone(),
        replace_subtrees: vec![path.into()],
    };
    assert!(
        LayeredFiles::build_with_subtree_replacements(
            &base,
            &[with_path("history/states")],
            Path::new("history/states")
        )
        .unwrap()
        .files()
        .is_empty()
    );
    for invalid in [
        "",
        "../history",
        "history/../states",
        "history/STATES",
        "history/file.txt",
    ] {
        assert!(
            LayeredFiles::build_with_subtree_replacements(
                &base,
                &[with_path(invalid)],
                Path::new("history")
            )
            .is_err(),
            "accepted: {invalid}"
        );
    }
    assert!(
        LayeredFiles::build_with_subtree_replacements(
            &base,
            &[with_path("history/STATES")],
            Path::new("history/states")
        )
        .is_err()
    );
    f.file("mod/history/states", "not directory");
    assert!(
        LayeredFiles::build_with_subtree_replacements(
            &base,
            &[with_path("history/states")],
            Path::new("history")
        )
        .is_err()
    );
}

#[test]
fn replacement_drops_hidden_conflicts_but_retains_unrelated_ambiguity() {
    let f = Fixture::new();
    let base = f.dir("base");
    let layer = f.dir("mod");
    f.file("base/history/states/file", "old file");
    f.file("mod/history/states/file/new.txt", "new directory");
    let layers = [SubtreeLayer {
        root: layer.clone(),
        replace_subtrees: vec!["history/states".into()],
    }];
    let overlay =
        LayeredFiles::build_with_subtree_replacements(&base, &layers, Path::new("history"))
            .unwrap();
    assert!(
        overlay
            .get(Path::new("history/states/file"))
            .unwrap()
            .is_none()
    );
    assert!(
        overlay
            .get(Path::new("history/states/file/new.txt"))
            .unwrap()
            .is_some()
    );
    f.file("base/history/countries/A.txt", "base");
    f.file("mod/history/countries/a.txt", "collision");
    assert!(
        LayeredFiles::build_with_subtree_replacements(&base, &layers, Path::new("history"))
            .is_err()
    );
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn replacement_masks_original_state_paths_without_modifying_them() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let original = LayeredFiles::build(&root, &[], Path::new("history/states")).unwrap();
    let original_path = original.files()[0].source.clone();
    let before = fs::read(&original_path).unwrap();
    let f = Fixture::new();
    let layer = f.dir("mod");
    f.file("mod/history/states/test.txt", "state={id=1234}");
    let layers = [SubtreeLayer {
        root: layer,
        replace_subtrees: vec!["history/states".into()],
    }];
    let overlay =
        LayeredFiles::build_with_subtree_replacements(&root, &layers, Path::new("history/states"))
            .unwrap();
    assert_eq!(overlay.files().len(), 1);
    assert_eq!(
        overlay.files()[0].relative,
        PathBuf::from("history/states/test.txt")
    );
    assert_eq!(overlay.files()[0].layer, 1);
    assert_eq!(fs::read(original_path).unwrap(), before);
}

#[test]
fn descriptor_extracts_ordered_literal_replacements_only() {
    let text = r#"
        name="Fixture mentions replace_path"
        # replace_path = "not/a/declaration"
        tags={ "Gameplay" "replace_path" }
        supported_version="1.20.*"
        replace_path = "common/ai_strategy"
        replace_path="history/states" # repeated field
        replace_path = "common/ai_strategy"
        replace_path="common/peace_conference/cost_modifiers"
        path="not/a/root"
    "#;
    assert_eq!(
        parse_descriptor_replace_paths(text).unwrap(),
        [
            "common/ai_strategy",
            "history/states",
            "common/ai_strategy",
            "common/peace_conference/cost_modifiers"
        ]
        .map(PathBuf::from)
    );
    assert!(
        parse_descriptor_replace_paths("name=\"metadata only\"")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn descriptor_rejects_nonliteral_or_unsafe_replacements() {
    for text in [
        "replace_path",
        "Replace_Path = \"history/states\"",
        "replace_path < \"history/states\"",
        "replace_path = { \"history/states\" }",
        "replace_path = variable { path = \"history/states\" }",
        "metadata = { replace_path = \"history/states\" }",
        "replace_path = \"../history\"",
        "replace_path = \"history/../states\"",
        "replace_path = \"history/./states\"",
        "replace_path = \"history//states\"",
        "replace_path = \"history/states/\"",
        "replace_path = \"/history/states\"",
        "replace_path = \"C:/history/states\"",
        "replace_path = \"history\\states\"",
        "replace_path = \"history/states:stream\"",
        "replace_path = \"@var\"",
        "replace_path = \"history/$variable$\"",
        "replace_path = \"history/CON.txt\"",
        "replace_path = \"history/states. \"",
        "replace_path = \"\"",
        "replace_path = \"history",
    ] {
        assert!(
            parse_descriptor_replace_paths(text).is_err(),
            "accepted: {text}"
        );
    }
    assert!(parse_descriptor_replace_paths(&"#".repeat(1024 * 1024 + 1)).is_err());
}

#[test]
#[ignore = "requires installed Steam workshop descriptors; set HOI4_DIR"]
fn descriptor_local_workshop_literal_declarations_match() {
    let install = PathBuf::from(std::env::var_os("HOI4_DIR").expect("set HOI4_DIR"));
    let root = install
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("workshop/content/394360");
    if !root.is_dir() {
        eprintln!("workshop not installed; no local descriptor corpus");
        return;
    }
    let mut parsed_count = 0;
    let mut declaration_count = 0;
    let mut unsupported_count = 0;
    for entry in fs::read_dir(root).unwrap() {
        let descriptor = entry.unwrap().path().join("descriptor.mod");
        if !descriptor.is_file() {
            continue;
        }
        let text = match fs::read_to_string(descriptor) {
            Ok(text) => text,
            Err(_) => {
                unsupported_count += 1;
                continue;
            }
        };
        let mut expected = Vec::new();
        let mut supported = true;
        for line in text.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("replace_path") {
                let value = rest.trim().strip_prefix('=').map(str::trim);
                let literal = value
                    .and_then(|v| v.strip_prefix('"'))
                    .and_then(|v| v.split_once('"'));
                match literal {
                    Some((path, tail))
                        if tail.trim().is_empty() || tail.trim().starts_with('#') =>
                    {
                        expected.push(PathBuf::from(path))
                    }
                    _ => {
                        supported = false;
                        break;
                    }
                }
            }
        }
        if !supported {
            unsupported_count += 1;
            continue;
        }
        let actual = match parse_descriptor_replace_paths(&text) {
            Ok(paths) => paths,
            Err(_) => {
                unsupported_count += 1;
                continue;
            }
        };
        assert_eq!(actual, expected);
        parsed_count += 1;
        declaration_count += actual.len();
    }
    eprintln!(
        "descriptor corpus: {parsed_count} parsed, {declaration_count} declarations matched, {unsupported_count} unsupported or unreadable"
    );
    assert!(parsed_count > 0 && declaration_count > 0);
}
