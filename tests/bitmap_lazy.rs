//! Separate process so other lookup tests cannot initialize the bitmap first.
use cep_core::{cep_exists, load_cities, BITMAP};
use std::sync::LazyLock;

#[test]
fn bitmap_is_loaded_once_on_first_lookup() {
    let _ = load_cities();
    assert!(LazyLock::get(&BITMAP).is_none());
    assert!(cep_exists(1_001_001));
    let first = LazyLock::get(&BITMAP).unwrap();
    assert!(!cep_exists(99_999_999));
    assert!(std::ptr::eq(first, LazyLock::get(&BITMAP).unwrap()));
}
