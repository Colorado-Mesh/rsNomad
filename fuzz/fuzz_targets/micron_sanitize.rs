// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) rsNomad contributors

#![no_main]

use libfuzzer_sys::fuzz_target;
use nomad_core::{MAX_MICRON_TEXT_CHARS, sanitize_micron_text};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let sanitized = sanitize_micron_text(text);
    assert!(sanitized.chars().count() <= MAX_MICRON_TEXT_CHARS);
    assert!(!sanitized.chars().any(|c| c.is_control()));
});
