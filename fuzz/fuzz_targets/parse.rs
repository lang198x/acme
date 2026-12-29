//! Parses any text, which must neither panic nor lose any of it.
#![no_main]

use lang198x_acme::{Profile, parse};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|text: &str| {
    let found = parse(text, Profile::ACME_0_97).expect("a tree");
    assert_eq!(found.tree().text(), text);
});
