// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) rsNomad contributors

//! Nomad Network page/file hosting for Reticulum (`rsReticulum`).
//!
//! This crate implements the NomadNet application protocol over Reticulum Link
//! request/response (aspect `nomadnetwork.node`). It is not a fork of Python
//! NomadNet and is not the source-of-truth implementation. Python NomadNet
//! 1.5.2 is the compatibility target.
//!
//! # External interface
//!
//! - [`NomadNode`] registers the `nomadnetwork.node` destination, installs a
//!   Link request handler, and serves routes from a [`NomadContentStore`].
//! - `/page/...` returns Micron page bytes (or a 404 page). `/file/...`
//!   returns file bytes as a plain Reply with no filename metadata; clients
//!   derive the filename from the request path. `/media` returns a response
//!   Resource (`ReplyFile`) with basename metadata and serves native WebP or
//!   converts other image formats to WebP.
//! - [`build_page_request`], [`build_file_request`], and
//!   [`build_media_request`] build matching LINKREQUEST bodies without doing
//!   Link I/O. [`decode_request_fields`] / [`decode_media_request`] and the
//!   `encode_*` counterparts cover MessagePack form and media payloads.
//! - Optional `.allowed` companion files restrict access to listed identity
//!   hashes; opt-in executable pages and CGI companions run in a cleared
//!   environment (Unix only, default off) with host privileges and must be
//!   trusted operator content — this is hardening, not a sandbox.
//! - Announces carry the display name (raw UTF-8, [`MAX_ANNOUNCE_NAME_BYTES`])
//!   via rsReticulum's destination stamper.
//!
//! # Security invariants
//!
//! - Content paths are validated and resolved under their roots without
//!   following symlink components; `..`, absolute escapes, NUL, backslash, and
//!   control characters are rejected.
//! - Remote inputs are bounded: request bodies, field counts/keys/values,
//!   MessagePack nesting depth, path length/components, page/file sizes, and
//!   media cache entries. Request handling is subject to an in-flight budget
//!   and a fixed-window rate limit.
//! - ACL checks run before CGI. CGI is opt-in, Unix-only, invoked without a
//!   shell, with a cleared/sanitized environment, a timeout, and bounded stdout.
//! - Content directories are trusted local storage; see the repository
//!   `THREAT_MODEL.md` for assets, trust boundaries, and residual risks.
//! - Cryptography is delegated to rsReticulum / `rns-crypto`. This crate
//!   implements no cryptographic primitives and stores no passwords.
//!
//! # Module map
//!
//! `paths` route/path normalization and hashing, `storage` filesystem content
//! roots, `request` MessagePack payloads, `micron` page helpers, `acl` identity
//! allowlists, `cgi` opt-in executable pages, `media_convert` and `media_cache`
//! image conversion and caching, `client` request builder helpers, `announce`
//! announce packets, `node` the live node, and `error` error types.
//!
//! # Repository documentation
//!
//! The repository root also carries `README.md`, `ARCHITECTURE.md`,
//! `THREAT_MODEL.md`, `SECURITY.md`, `CONTRIBUTING.md`, `GOVERNANCE.md`, and
//! `docs/RELEASE.md`.

#![forbid(unsafe_op_in_unsafe_fn)]

mod acl;
mod announce;
mod cgi;
mod client;
mod error;
mod media_cache;
mod media_convert;
mod micron;
mod node;
mod paths;
mod request;
mod storage;

pub use announce::{
    MAX_ANNOUNCE_NAME_BYTES, build_nomad_announce_packet, build_stamped_nomad_announce_packet,
    clamp_node_name, nomad_destination_hash,
};
pub use client::{
    NOMAD_PATH_LOOKUP_SECS, NOMAD_RF_FIRST_HOP_SECS, NOMAD_RF_MAX_OVERALL_SECS,
    NOMAD_RF_PER_HOP_TIMEOUT_SECS, NOMAD_RF_TRANSFER_GRACE_SECS, NOMAD_TCP_LINK_ESTABLISH_SECS,
    NOMAD_TCP_TRANSFER_GRACE_SECS, NomadClientRequest, NomadEgress, build_file_request,
    build_media_request, build_page_request, link_initiator_hops, overall_timeout,
    overall_timeout_secs, pack_file_name_metadata, reply_file_name,
};
pub use error::NomadError;
pub use media_cache::{
    DEFAULT_MEDIA_CACHE_MAX_BYTES, DEFAULT_MEDIA_CACHE_MAX_ENTRIES, MediaCache, MediaCacheConfig,
    conversion_cache_key,
};
pub use media_convert::{
    DEFAULT_CONVERSION_MAX_DIMENSION, DEFAULT_CONVERSION_QUALITY, MEDIA_EXTS, NATIVE_MEDIA_EXTS,
    cache_key_for_source, convert_bytes_to_webp, converted_basename, is_media_ext,
    is_native_media_ext, media_extension, source_content_sha256_hex,
};
pub use micron::{
    MAX_MICRON_TEXT_CHARS, default_index_page, not_allowed_page, not_found_page,
    sanitize_micron_text,
};
pub use node::{NomadNode, NomadNodeConfig, NomadServeStats};
pub use paths::{
    DEFAULT_INDEX_ROUTE, FILE_PREFIX, MAX_COMPONENT_BYTES, MAX_PATH_COMPONENTS, MAX_REL_PATH_BYTES,
    MEDIA_ROUTE, NOMAD_NODE_ASPECT, PAGE_PREFIX, is_hidden_or_allowlist_name, normalize_file_route,
    normalize_page_route, path_hash, resolve_under_root, strip_file_prefix, strip_page_prefix,
    validate_content_relative_path,
};
pub use request::{
    MAX_REQUEST_BODY_BYTES, MAX_REQUEST_FIELD_KEY_BYTES, MAX_REQUEST_FIELD_VALUE_BYTES,
    MAX_REQUEST_FIELDS, MAX_REQUEST_MSGPACK_DEPTH, MediaRequest, NomadRequestFields,
    decode_media_request, decode_request_fields, encode_media_request, encode_request_fields,
};
pub use storage::{
    DEFAULT_MAX_FILE_BYTES, DEFAULT_MAX_PAGE_BYTES, MAX_LISTED_ENTRIES, NomadContentRoots,
    NomadContentStore, NomadPageEntry,
};
