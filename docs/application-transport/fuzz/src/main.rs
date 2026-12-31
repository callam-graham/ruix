#![no_main]
#[path = "../../../../crates/connect/src/draft/mod.rs"]
mod draft;
libfuzzer_sys::fuzz_target!(|data: &[u8]| draft::wire::fuzz::exercise(data));
