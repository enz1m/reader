use super::classify::refresh_projection;
use super::*;
use crate::message::Msg;
use crate::model::{Format, Overlay, Screen};

mod notes_tests;
mod recents_tests;
mod unlock_tests;
fn tmpdir(label: &str) -> std::path::PathBuf {
    let base = std::env::temp_dir().join(format!(
        "reader-chrome-{}-{}-{:?}",
        label,
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    base
}

fn encrypted_fixture() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/test-encrypted.pdf")
}
