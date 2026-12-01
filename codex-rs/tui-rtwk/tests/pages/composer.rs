//! Screen tests of the `composer` directory. Its editing keys live in
//! `src/pages/session/composer/edit_keys.rs` (tested in `tests/pages/composer_*.rs`), and its
//! screens in the oracle shards `composer_1..4`, `composer_popups` and `textarea`.

use crate::common::slot;

#[test]
fn composer_slot_is_registered() {
    slot("composer");
}
