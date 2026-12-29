use hoi4_data_engine::explicit_hooks::{
    ExplicitHook, HookReadError, HookSource, MAX_EXPLICIT_HOOK_SOURCE_BYTES,
};
use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
fn source() -> HookSource {
    HookSource {
        path: "common/on_actions/test.txt".into(),
        root_index: 0,
        member_index: 0,
        name: "on_leave_faction".into(),
    }
}
const VALID: &str = "on_actions={on_leave_faction={effect={set_country_flag=ok}}}";
#[test]
fn from_text_size_limit_is_inclusive_and_precedes_parse() {
    let padding = MAX_EXPLICIT_HOOK_SOURCE_BYTES - VALID.len();
    let mut body = String::from(VALID);
    body.extend(std::iter::repeat_n(' ', padding));
    assert!(ExplicitHook::from_text(source(), &body).is_ok());
    body.push(' ');
    assert!(matches!(
        ExplicitHook::from_text(source(), &body),
        Err(HookReadError::SourceTooLarge)
    ));
}
struct Scratch {
    root: PathBuf,
    path: PathBuf,
}
impl Scratch {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "hoi4-explicit-hook-bounds-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("common")).unwrap();
        fs::create_dir(root.join("common/on_actions")).unwrap();
        let path = root.join(source().path);
        Self { root, path }
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_dir(self.root.join("common/on_actions"));
        let _ = fs::remove_dir(self.root.join("common"));
        let _ = fs::remove_dir(&self.root);
    }
}
#[test]
fn bounded_file_read_and_stale_verification_never_accept_oversized_or_invalid_utf8() {
    let s = Scratch::new();
    fs::write(&s.path, VALID).unwrap();
    let h = ExplicitHook::load(&s.root, source()).unwrap();
    h.verify_source(&s.root).unwrap();
    fs::write(&s.path, b"\xff").unwrap();
    assert!(matches!(
        ExplicitHook::load(&s.root, source()),
        Err(HookReadError::Io(_))
    ));
    let file = fs::File::create(&s.path).unwrap();
    file.set_len((MAX_EXPLICIT_HOOK_SOURCE_BYTES + 1) as u64)
        .unwrap();
    drop(file);
    assert!(matches!(
        ExplicitHook::load(&s.root, source()),
        Err(HookReadError::SourceTooLarge)
    ));
    assert!(matches!(
        h.verify_source(&s.root),
        Err(HookReadError::SourceTooLarge)
    ));
    fs::write(&s.path, VALID.replace("=ok", "=changed")).unwrap();
    assert!(matches!(
        h.verify_source(&s.root),
        Err(HookReadError::StaleSource)
    ));
}
