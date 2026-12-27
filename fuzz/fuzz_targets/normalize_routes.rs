// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) rsNomad contributors

#![no_main]

use std::path::{Component, Path};

use libfuzzer_sys::fuzz_target;
use nomad_core::{normalize_file_route, normalize_page_route, validate_content_relative_path};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let _ = normalize_page_route(text);
    let _ = normalize_file_route(text);
    if validate_content_relative_path(text).is_ok() {
        let rel = text.trim().trim_start_matches('/');
        for component in Path::new(rel).components() {
            let Component::Normal(name) = component else {
                panic!("accepted path has non-normal component: {text:?}");
            };
            let name = name.to_string_lossy();
            assert!(!name.starts_with('.'), "hidden path accepted: {text:?}");
            assert!(!name.ends_with(".allowed"), "allowlist path accepted: {text:?}");
        }
    }
});
