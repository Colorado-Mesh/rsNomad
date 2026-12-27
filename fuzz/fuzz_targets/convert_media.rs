// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) rsNomad contributors

#![no_main]

use libfuzzer_sys::fuzz_target;
use nomad_core::convert_bytes_to_webp;

fuzz_target!(|data: &[u8]| {
    // Bound image-decoder input so the target stays fast in smoke runs.
    if data.len() > 32 * 1024 {
        return;
    }
    let _ = convert_bytes_to_webp(data, 85, 64);
});
