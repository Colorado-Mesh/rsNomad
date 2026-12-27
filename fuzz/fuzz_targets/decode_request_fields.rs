// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) rsNomad contributors

#![no_main]

use libfuzzer_sys::fuzz_target;
use nomad_core::decode_request_fields;

fuzz_target!(|data: &[u8]| {
    if let Ok(fields) = decode_request_fields(data) {
        // Decoding must stay within the documented caps.
        assert!(fields.fields.len() <= nomad_core::MAX_REQUEST_FIELDS);
        assert!(fields.raw.len() <= nomad_core::MAX_REQUEST_BODY_BYTES);
    }
});
