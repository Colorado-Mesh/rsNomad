// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) rsNomad contributors

//! Minimal Micron helpers for default and error pages.

/// Max characters kept when interpolating operator-controlled text into Micron.
pub const MAX_MICRON_TEXT_CHARS: usize = 128;

/// Sanitize text interpolated into Micron pages (display names, routes).
///
/// Strips control characters, replaces backticks (Micron code spans), and
/// truncates length so operator-controlled strings cannot inject directives.
///
/// This is **not** a full Micron-grammar sanitizer: directive forms such as
/// `#!c=...` are not parsed or neutralized. Suitable for operator-controlled
/// interpolation only; dynamic user content would need a stricter filter.
pub fn sanitize_micron_text(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .map(|c| if c == '`' { '\'' } else { c })
        .take(MAX_MICRON_TEXT_CHARS)
        .collect()
}

/// Placeholder `index.mu` when the host has no pages yet.
pub fn default_index_page(display_name: &str) -> String {
    let name = sanitize_micron_text(display_name.trim());
    let name = if name.is_empty() {
        "Nomad node".to_string()
    } else {
        name
    };
    format!(
        "#!c=30\n\
         > {name}\n\
         \n\
         This node is hosted by `rsNomad` (Rust Nomad Network for Reticulum).\n\
         \n\
         Add pages under `pages/` to replace this placeholder.\n"
    )
}

/// Micron 404 body for a missing page route.
pub fn not_found_page(route: &str) -> String {
    let route = sanitize_micron_text(route);
    format!(
        "#!c=0\n\
         > Not found\n\
         \n\
         The page `{route}` is not available on this node.\n"
    )
}

/// Micron body for an executable page that failed (timed out, too much
/// output, or could not run), so the visitor isn't left waiting.
pub fn script_failed_page(route: &str) -> String {
    let route = sanitize_micron_text(route);
    format!(
        "#!c=0\n\
         > Page failed\n\
         \n\
         The page `{route}` could not be generated on this node.\n"
    )
}

/// Micron body matching Python NomadNet `DEFAULT_NOTALLOWED` (ACL deny).
pub fn not_allowed_page() -> &'static str {
    ">Request Not Allowed\n\
     \n\
     You are not authorised to carry out the request.\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The default index page shows the node name.
    #[test]
    fn default_index_includes_name() {
        let page = default_index_page("Test Node");
        assert!(page.contains("Test Node"));
        assert!(page.starts_with("#!c="));
    }

    /// The not-found page names the route.
    #[test]
    fn not_found_includes_route() {
        let page = not_found_page("/page/missing.mu");
        assert!(page.contains("/page/missing.mu"));
    }

    /// Sanitizing strips backticks and control characters.
    #[test]
    fn sanitize_strips_backticks_and_controls() {
        assert_eq!(sanitize_micron_text("a`b\nc"), "a'bc");
        assert!(sanitize_micron_text(&"x".repeat(200)).len() == MAX_MICRON_TEXT_CHARS);
    }

    /// The default index page falls back to a name when the node's is empty.
    #[test]
    fn default_index_empty_name_falls_back() {
        let page = default_index_page("   ");
        assert!(page.contains("Nomad node"));
    }

    /// Sanitizing cuts a multibyte name on a character boundary.
    #[test]
    fn sanitize_truncates_multibyte_at_char_limit() {
        let input = "😀".repeat(MAX_MICRON_TEXT_CHARS + 10);
        let out = sanitize_micron_text(&input);
        assert_eq!(out.chars().count(), MAX_MICRON_TEXT_CHARS);
        assert!(out.is_char_boundary(out.len()));
    }

    /// The not-allowed page matches the reference implementation's default.
    #[test]
    fn not_allowed_matches_python_default() {
        let page = not_allowed_page();
        assert!(page.starts_with(">Request Not Allowed"));
        assert!(page.contains("You are not authorised to carry out the request."));
    }
}
