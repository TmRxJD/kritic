//! Shared placement for retained unit-test fixtures; no cleanup or production API.
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Select a suite directory beneath `KRITIC_TEST_ROOT`, or the system temporary
/// directory when unset. Callers keep their existing unique-case and retention
/// behavior. An explicit root must be absolute and nonempty: a typo must never
/// silently spill fixtures into the checkout or another volume.
pub(crate) fn fixture_root(suite: &str) -> PathBuf {
    select_root(
        std::env::var_os("KRITIC_TEST_ROOT").as_deref(),
        &std::env::temp_dir(),
    )
    .join(suite)
}

fn select_root(explicit: Option<&OsStr>, default: &Path) -> PathBuf {
    match explicit {
        Some(value) => {
            let root = PathBuf::from(value);
            assert!(
                root.is_absolute(),
                "KRITIC_TEST_ROOT must be an absolute, nonempty path"
            );
            root
        }
        None => default.to_path_buf(),
    }
}

#[test]
fn explicit_root_overrides_system_temporary_directory() {
    let default = std::env::temp_dir().join("system-temp");
    let explicit = std::env::temp_dir().join("admitted-tests");
    assert_eq!(select_root(Some(explicit.as_os_str()), &default), explicit);
}

#[test]
fn unset_root_preserves_system_temporary_directory() {
    let default = std::env::temp_dir().join("system-temp");
    assert_eq!(select_root(None, &default), default);
}

#[test]
#[should_panic(expected = "KRITIC_TEST_ROOT must be an absolute, nonempty path")]
fn empty_override_rejects_checkout_relative_placement() {
    select_root(Some(OsStr::new("")), &std::env::temp_dir());
}

#[test]
#[should_panic(expected = "KRITIC_TEST_ROOT must be an absolute, nonempty path")]
fn relative_override_rejects_checkout_relative_placement() {
    select_root(Some(OsStr::new("relative-fixtures")), &std::env::temp_dir());
}

#[path = "../tests/support/mod.rs"]
pub(crate) mod protocol;
