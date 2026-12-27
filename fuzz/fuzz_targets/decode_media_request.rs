// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) rsNomad contributors

#![no_main]

use libfuzzer_sys::fuzz_target;
use nomad_core::decode_media_request;

fuzz_target!(|data: &[u8]| {
    let _ = decode_media_request(data);
});
