// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) rsNomad contributors

//! Live Nomad node: register destination, serve pages/files, announce.
//!
//! The LinkManager request handler is invoked synchronously on the link event
//! loop. Serve paths therefore perform bounded synchronous filesystem reads
//! (with size caps). Callers that need non-blocking I/O should keep content
//! small or host behind a process that isolates disk stalls.

use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use rns_identity::identity::Identity;
use rns_runtime::link_manager::{LinkManager, RequestOutcome, register_destination};
use rns_transport::messages::TransportMessage;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::acl::{AclDecision, request_allowed};
use crate::announce::{
    clamp_node_name, nomad_destination_hash, send_nomad_announce, send_nomad_announce_try,
};
#[cfg(unix)]
use crate::cgi::run_cgi;
use crate::cgi::{CgiOptions, is_unix_executable};
use crate::client::pack_file_name_metadata;
use crate::error::NomadError;
use crate::media_cache::{MediaCache, MediaCacheConfig};
use crate::media_convert::{
    DEFAULT_CONVERSION_MAX_DIMENSION, DEFAULT_CONVERSION_QUALITY, cache_key_for_source,
    convert_bytes_to_webp, converted_basename, is_media_ext, is_native_media_ext, media_extension,
};
use crate::micron::{not_allowed_page, not_found_page, script_failed_page};
use crate::paths::{
    DEFAULT_INDEX_ROUTE, FILE_PREFIX, MEDIA_ROUTE, NOMAD_NODE_ASPECT, PAGE_PREFIX,
    normalize_file_route, normalize_page_route, path_hash, resolve_under_root, strip_file_prefix,
    strip_page_prefix,
};
use crate::request::decode_media_request;
#[cfg(unix)]
use crate::request::decode_request_fields;
use crate::storage::NomadContentStore;

/// Max concurrent request handlers (disk/network budget).
const MAX_IN_FLIGHT_REQUESTS: u64 = 8;
/// Max requests accepted per fixed window.
const MAX_REQUESTS_PER_WINDOW: u64 = 60;
const REQUEST_WINDOW: Duration = Duration::from_secs(10);
/// Timeout for awaited announce sends on the periodic ticker. The first
/// announce includes destination-stamp proof-of-work (Reticulum 1.6), which can
/// take tens of seconds on slow hardware; it is persisted for later announces.
const ANNOUNCE_SEND_TIMEOUT: Duration = Duration::from_secs(60);
/// NomadNet registers file handlers with `auto_compress = 32_000_000`
/// (compress responses under this size).
const FILE_AUTO_COMPRESS_MAX_BYTES: usize = 32_000_000;

/// Configuration for [`NomadNode::spawn`].
#[derive(Debug, Clone)]
pub struct NomadNodeConfig {
    /// UTF-8 display name announced as app data (truncated to 256 bytes).
    pub display_name: String,
    /// Periodic announce interval; `None` disables the ticker.
    pub announce_interval: Option<Duration>,
    /// Send an announce immediately after spawn.
    pub announce_at_start: bool,
    /// When true (Unix only), serve `+x` pages via the hardened CGI runner and
    /// allow executable `.allowed` companions. Default off for security.
    /// Scripts run with host privileges and must be trusted; this is not a
    /// sandbox.
    pub allow_executable_pages: bool,
    /// The `PATH` executable pages are started with. `None` keeps the
    /// sanitized `/usr/bin:/bin`; NomadNet passes the host's own.
    pub script_path: Option<String>,
    /// How long an executable page may run. NomadNet waits without limit;
    /// the default here is 10 seconds. A page runs inside the request
    /// handler, so a long limit holds up other requests while it runs.
    pub script_timeout: Duration,
    /// Host `/media` conversion cache (in-memory by default; disk only with
    /// an embedder-owned [`MediaCacheConfig::disk_root`]).
    pub media_cache: MediaCacheConfig,
    /// WebP conversion quality (NomadNet default 85; used in cache keys).
    pub media_conversion_quality: u8,
    /// Max longest edge when converting (NomadNet default 1200).
    pub media_conversion_max_dimension: u32,
}

impl Default for NomadNodeConfig {
    /// The defaults: a one hour announce, the standard script timeout and no scripts.
    fn default() -> Self {
        Self {
            display_name: "Nomad node".into(),
            announce_interval: Some(Duration::from_secs(3600)),
            announce_at_start: true,
            allow_executable_pages: false,
            script_path: None,
            script_timeout: crate::cgi::CGI_TIMEOUT,
            media_cache: MediaCacheConfig::memory_only(),
            media_conversion_quality: DEFAULT_CONVERSION_QUALITY,
            media_conversion_max_dimension: DEFAULT_CONVERSION_MAX_DIMENSION,
        }
    }
}

/// Snapshot of serve counters.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NomadServeStats {
    /// Total requests admitted (including not-found).
    pub request_count: u64,
    /// Successful page replies.
    pub page_hits: u64,
    /// Successful file replies.
    pub file_hits: u64,
    /// Successful `/media` replies.
    pub media_hits: u64,
    /// Missing routes / missing content.
    pub not_found_count: u64,
    /// Wall-clock ms of the last admitted request, if any.
    pub last_request_ms: Option<u64>,
    /// Different identities that identified themselves to this node since it
    /// started (a visitor who doesn't identify can't be told apart). Stops
    /// growing at `MAX_TRACKED_VISITORS`.
    #[serde(default)]
    pub visitors: u64,
}

/// The most identities remembered to count visitors, so a flood of new
/// identities can't grow the node's memory without end.
pub const MAX_TRACKED_VISITORS: usize = 10_000;

struct RouteTable {
    /// path_hash → absolute route string (`/page/...` or `/file/...`)
    by_hash: HashMap<[u8; 16], String>,
}

impl RouteTable {
    /// Creates an empty route table.
    fn new() -> Self {
        Self {
            by_hash: HashMap::new(),
        }
    }

    /// Adds a route by its path hash, and fails if a different route has the same hash.
    fn register(&mut self, route: String) -> Result<(), NomadError> {
        let hash = path_hash(&route);
        if let Some(existing) = self.by_hash.get(&hash)
            && existing != &route
        {
            return Err(NomadError::message(format!(
                "route hash collision between {existing} and {route}"
            )));
        }
        self.by_hash.insert(hash, route);
        Ok(())
    }

    /// Removes every route.
    fn clear(&mut self) {
        self.by_hash.clear();
    }
}

/// Clears the route table and registers every page and file in the store, plus the media route.
fn rebuild_routes(routes: &mut RouteTable, store: &NomadContentStore) -> Result<(), NomadError> {
    routes.clear();
    for page in store.list_pages()? {
        routes.register(normalize_page_route(&page.path)?)?;
    }
    for file in store.list_files()? {
        routes.register(normalize_file_route(&file.path)?)?;
    }
    // Always register index even if list was empty before ensure.
    routes.register(DEFAULT_INDEX_ROUTE.into())?;
    // Exact `/media` route (NomadNet 1.4.1 in-page WebP).
    routes.register(MEDIA_ROUTE.into())?;
    Ok(())
}

struct SharedState {
    display_name: Mutex<String>,
    store: NomadContentStore,
    routes: RwLock<RouteTable>,
    stats: NomadServeStatsInner,
    budget: RequestBudget,
    allow_executable_pages: bool,
    /// Only read where scripts can run (Unix).
    #[cfg_attr(not(unix), allow(dead_code))]
    cgi: CgiOptions,
    media_cache: Mutex<MediaCache>,
    media_conversion_quality: u8,
    media_conversion_max_dimension: u32,
}

struct RequestBudgetState {
    in_flight: u64,
    window_start: Instant,
    window_count: u64,
}

struct RequestBudget {
    state: Mutex<RequestBudgetState>,
}

impl RequestBudget {
    /// Creates a budget with no requests in flight.
    fn new() -> Self {
        Self {
            state: Mutex::new(RequestBudgetState {
                in_flight: 0,
                window_start: Instant::now(),
                window_count: 0,
            }),
        }
    }

    /// Try to admit one request. Returns a guard that decrements in-flight on drop.
    fn try_acquire(&self) -> Option<RequestBudgetGuard<'_>> {
        let mut state = self.state.lock().unwrap_or_else(|e| {
            tracing::warn!("request budget lock poisoned; recovering");
            e.into_inner()
        });
        let now = Instant::now();
        if now.duration_since(state.window_start) >= REQUEST_WINDOW {
            state.window_start = now;
            state.window_count = 0;
        }
        if state.window_count >= MAX_REQUESTS_PER_WINDOW {
            return None;
        }
        if state.in_flight >= MAX_IN_FLIGHT_REQUESTS {
            return None;
        }
        state.window_count += 1;
        state.in_flight += 1;
        Some(RequestBudgetGuard { budget: self })
    }
}

struct RequestBudgetGuard<'a> {
    budget: &'a RequestBudget,
}

impl Drop for RequestBudgetGuard<'_> {
    /// Releases the in-flight slot when a request finishes.
    fn drop(&mut self) {
        let mut state = self.budget.state.lock().unwrap_or_else(|e| {
            tracing::warn!("request budget lock poisoned on drop; recovering");
            e.into_inner()
        });
        state.in_flight = state.in_flight.saturating_sub(1);
    }
}

struct NomadServeStatsInner {
    request_count: AtomicU64,
    page_hits: AtomicU64,
    file_hits: AtomicU64,
    media_hits: AtomicU64,
    not_found_count: AtomicU64,
    last_request_ms: AtomicU64,
    visitors: Mutex<HashSet<[u8; 16]>>,
}

impl NomadServeStatsInner {
    /// Creates counters that all start at zero.
    fn new() -> Self {
        Self {
            request_count: AtomicU64::new(0),
            page_hits: AtomicU64::new(0),
            file_hits: AtomicU64::new(0),
            media_hits: AtomicU64::new(0),
            not_found_count: AtomicU64::new(0),
            last_request_ms: AtomicU64::new(0),
            visitors: Mutex::new(HashSet::new()),
        }
    }

    /// Copies the counters into a plain snapshot.
    fn snapshot(&self) -> NomadServeStats {
        let last = self.last_request_ms.load(Ordering::Relaxed);
        NomadServeStats {
            request_count: self.request_count.load(Ordering::Relaxed),
            page_hits: self.page_hits.load(Ordering::Relaxed),
            file_hits: self.file_hits.load(Ordering::Relaxed),
            media_hits: self.media_hits.load(Ordering::Relaxed),
            not_found_count: self.not_found_count.load(Ordering::Relaxed),
            last_request_ms: if last == 0 { None } else { Some(last) },
            visitors: self.visitors.lock().map_or(0, |set| set.len() as u64),
        }
    }

    /// Remember a visitor who identified (up to the cap).
    fn note_visitor(&self, identity: &Identity) {
        if let Ok(mut set) = self.visitors.lock()
            && set.len() < MAX_TRACKED_VISITORS
        {
            set.insert(identity.hash);
        }
    }
}

/// Returns the node's current display name, even if its lock was poisoned.
fn shared_display_name(shared: &SharedState) -> String {
    shared
        .display_name
        .lock()
        .unwrap_or_else(|e| {
            tracing::warn!("display_name lock poisoned; recovering");
            e.into_inner()
        })
        .clone()
}

/// Running Nomad Network page/file host.
pub struct NomadNode {
    destination_hash: [u8; 16],
    identity_hash: [u8; 16],
    shared: Arc<SharedState>,
    transport_tx: mpsc::Sender<TransportMessage>,
    identity: Identity,
    _link_task: Option<JoinHandle<()>>,
    _announce_task: Option<JoinHandle<()>>,
}

impl NomadNode {
    /// Register `nomadnetwork.node`, start LinkManager request handler, optional announce loop.
    pub async fn spawn(
        transport_tx: mpsc::Sender<TransportMessage>,
        identity: Identity,
        store: NomadContentStore,
        config: NomadNodeConfig,
    ) -> Result<Self, NomadError> {
        let display_name = clamp_node_name(&config.display_name);
        store.ensure_default_index(&display_name)?;

        let destination_hash = nomad_destination_hash(&identity);
        let event_rx = register_destination(&transport_tx, destination_hash, NOMAD_NODE_ASPECT);

        let media_cache = MediaCache::new(config.media_cache.clone())?;
        let shared = Arc::new(SharedState {
            display_name: Mutex::new(display_name),
            store,
            routes: RwLock::new(RouteTable::new()),
            stats: NomadServeStatsInner::new(),
            budget: RequestBudget::new(),
            allow_executable_pages: config.allow_executable_pages,
            cgi: CgiOptions {
                path: config
                    .script_path
                    .clone()
                    .unwrap_or_else(|| crate::cgi::SANITIZED_PATH.into()),
                timeout: config.script_timeout,
            },
            media_cache: Mutex::new(media_cache),
            media_conversion_quality: config.media_conversion_quality,
            media_conversion_max_dimension: config.media_conversion_max_dimension,
        });

        // Pre-register known filesystem pages/files for path-hash lookup.
        {
            let mut routes = shared
                .routes
                .write()
                .map_err(|_| NomadError::message("routes lock poisoned"))?;
            rebuild_routes(&mut routes, &shared.store)?;
        }

        let signing_key = identity
            .get_signing_key()
            .ok_or_else(|| NomadError::message("identity has no signing key"))?;

        let mut link_mgr = LinkManager::with_destination(
            transport_tx.clone(),
            event_rx,
            &identity,
            NOMAD_NODE_ASPECT,
            Some(signing_key),
        );

        let handler_shared = shared.clone();
        link_mgr.set_request_handler_ex(move |link_id, path_hash, data, remote_identity| {
            handle_request(&handler_shared, link_id, path_hash, data, remote_identity)
        });

        let announce_tx = transport_tx.clone();
        let announce_identity = identity.clone();
        let announce_name = shared.clone();
        link_mgr.set_announce_handler(move || {
            let name = shared_display_name(&announce_name);
            send_nomad_announce_try(&announce_tx, &announce_identity, Some(name.as_str()));
        });

        let link_task = tokio::spawn(async move {
            link_mgr.run().await;
            tracing::warn!("nomad link manager task exited");
        });

        let announce_task = config.announce_interval.map(|interval| {
            let tx = transport_tx.clone();
            let id = identity.clone();
            let state = shared.clone();
            tokio::spawn(async move {
                let mut ticker = tokio::time::interval(interval);
                ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                loop {
                    ticker.tick().await;
                    let name = shared_display_name(&state);
                    match tokio::time::timeout(
                        ANNOUNCE_SEND_TIMEOUT,
                        send_nomad_announce(&tx, &id, Some(name.as_str())),
                    )
                    .await
                    {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) if should_stop_announce_loop(&e) => {
                            tracing::warn!(error = %e, "nomad periodic announce stopped: transport closed");
                            break;
                        }
                        Ok(Err(e)) => {
                            tracing::warn!(error = %e, "nomad periodic announce failed");
                        }
                        Err(_) => {
                            tracing::warn!("nomad periodic announce timed out");
                        }
                    }
                }
                tracing::warn!("nomad announce task exited");
            })
        });

        // Construct Self before the optional startup announce so cancellation/Drop
        // can abort the link task (no untracked zombie destination).
        let node = Self {
            destination_hash,
            identity_hash: identity.hash,
            shared,
            transport_tx,
            identity,
            _link_task: Some(link_task),
            _announce_task: announce_task,
        };
        if config.announce_at_start
            && let Err(e) = node.announce_now().await
        {
            tracing::warn!(error = %e, "nomad startup announce failed");
        }
        Ok(node)
    }

    /// Destination hash for `nomadnetwork.node`.
    pub fn destination_hash(&self) -> [u8; 16] {
        self.destination_hash
    }

    /// Identity hash of the hosting identity.
    pub fn identity_hash(&self) -> [u8; 16] {
        self.identity_hash
    }

    /// Hex-encoded destination hash.
    pub fn destination_hash_hex(&self) -> String {
        hex::encode(self.destination_hash)
    }

    /// Hex-encoded identity hash.
    pub fn identity_hash_hex(&self) -> String {
        hex::encode(self.identity_hash)
    }

    /// Current display name used in announces.
    pub fn display_name(&self) -> String {
        shared_display_name(&self.shared)
    }

    /// Update the display name (clamped / control-stripped). Call `announce_now`
    /// to publish the change immediately.
    pub fn set_display_name(&self, name: impl Into<String>) {
        let mut guard = self.shared.display_name.lock().unwrap_or_else(|e| {
            tracing::warn!("display_name lock poisoned; recovering");
            e.into_inner()
        });
        *guard = clamp_node_name(&name.into());
    }

    /// Snapshot of serve counters.
    pub fn stats(&self) -> NomadServeStats {
        self.shared.stats.snapshot()
    }

    /// Borrow the content store (write pages/files, then [`Self::reload_routes`]).
    pub fn store(&self) -> &NomadContentStore {
        &self.shared.store
    }

    /// Refresh route table from the filesystem (call after CRUD).
    pub fn reload_routes(&self) -> Result<(), NomadError> {
        let mut routes = self
            .shared
            .routes
            .write()
            .map_err(|_| NomadError::message("routes lock poisoned"))?;
        rebuild_routes(&mut routes, &self.shared.store)
    }

    /// Clear the host media conversion cache (memory and optional disk root).
    ///
    /// Embedders (e.g. mesh-client) must call this from any user-facing
    /// “Clear cache” control when a conversion cache is active. In-memory-only
    /// caches are wiped the same way.
    pub fn clear_media_cache(&self) -> Result<(), NomadError> {
        let mut cache = self.shared.media_cache.lock().unwrap_or_else(|e| {
            tracing::warn!("media_cache lock poisoned; recovering");
            e.into_inner()
        });
        cache.clear()
    }

    /// Remove one conversion cache entry by key (`{sha}.q{q}.d{d}.webp`).
    pub fn clear_media_cache_key(&self, key: &str) -> Result<(), NomadError> {
        let mut cache = self.shared.media_cache.lock().unwrap_or_else(|e| {
            tracing::warn!("media_cache lock poisoned; recovering");
            e.into_inner()
        });
        cache.clear_key(key)
    }

    /// Send one announce with the current display name.
    pub async fn announce_now(&self) -> Result<(), NomadError> {
        let name = self.display_name();
        tokio::time::timeout(
            ANNOUNCE_SEND_TIMEOUT,
            send_nomad_announce(&self.transport_tx, &self.identity, Some(name.as_str())),
        )
        .await
        .map_err(|_| NomadError::message("announce send timed out"))?
    }

    /// Abort and join background tasks before dropping the node's content
    /// store. Embedders can release directory capabilities after this returns.
    pub async fn shutdown(mut self) {
        if let Some(task) = self._link_task.take() {
            task.abort();
            let _ = task.await;
        }
        if let Some(task) = self._announce_task.take() {
            task.abort();
            let _ = task.await;
        }
    }
}

impl Drop for NomadNode {
    /// Stops the background tasks when the node is dropped.
    fn drop(&mut self) {
        if let Some(task) = self._link_task.take() {
            task.abort();
        }
        if let Some(task) = self._announce_task.take() {
            task.abort();
        }
    }
}

/// Look up a registered route by wire path hash.
///
/// Misses are definitive 404s — callers must use [`NomadNode::reload_routes`]
/// after content CRUD. Unknown hashes must not trigger filesystem walks
/// (remote DoS amplification).
fn should_stop_announce_loop(err: &NomadError) -> bool {
    matches!(err, NomadError::TransportClosed)
}

/// Finds the route registered for a path hash, even if the lock was poisoned.
fn lookup_route(shared: &SharedState, path_hash_bytes: [u8; 16]) -> Option<String> {
    let routes = shared.routes.read().unwrap_or_else(|e| {
        tracing::warn!("routes lock poisoned; recovering");
        e.into_inner()
    });
    routes.by_hash.get(&path_hash_bytes).cloned()
}

/// Answers one link request: checks the request budget, finds the route, and serves a page, a file or media.
fn handle_request(
    shared: &SharedState,
    link_id: [u8; 16],
    path_hash_bytes: [u8; 16],
    data: Vec<u8>,
    remote_identity: Option<Identity>,
) -> RequestOutcome {
    let Some(_budget) = shared.budget.try_acquire() else {
        tracing::warn!("nomad request budget exceeded; dropping request");
        return RequestOutcome::Drop;
    };

    let now_ms = match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_millis() as u64,
        Err(_) => {
            tracing::warn!("system clock before UNIX_EPOCH; last_request_ms set to 0");
            0
        }
    };

    shared.stats.request_count.fetch_add(1, Ordering::Relaxed);
    shared
        .stats
        .last_request_ms
        .store(now_ms, Ordering::Relaxed);
    if let Some(identity) = remote_identity.as_ref() {
        shared.stats.note_visitor(identity);
    }

    let route = lookup_route(shared, path_hash_bytes);

    let Some(route) = route else {
        shared.stats.not_found_count.fetch_add(1, Ordering::Relaxed);
        return RequestOutcome::ReplyBytes(not_found_page("/page/unknown").into_bytes());
    };

    if route == MEDIA_ROUTE {
        return serve_media(shared, &data, remote_identity.as_ref());
    }

    if route.starts_with(PAGE_PREFIX) {
        serve_page(shared, &route, link_id, &data, remote_identity.as_ref())
    } else if route.starts_with(FILE_PREFIX) {
        serve_file(shared, &route, remote_identity.as_ref())
    } else {
        RequestOutcome::Drop
    }
}

/// The reply for a visitor who is not on the allow list.
fn deny_pages_or_files() -> RequestOutcome {
    RequestOutcome::ReplyBytes(not_allowed_page().as_bytes().to_vec())
}

/// Serves a page. An executable page runs as a script when scripts are on, and a script that fails gets an error page.
fn serve_page(
    shared: &SharedState,
    route: &str,
    link_id: [u8; 16],
    data: &[u8],
    remote_identity: Option<&Identity>,
) -> RequestOutcome {
    let rel = match strip_page_prefix(route) {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!(error = %e, route = %route, "invalid page route");
            return RequestOutcome::Drop;
        }
    };
    let abs = match resolve_under_root(&shared.store.roots().pages_dir, rel) {
        Ok(p) => p,
        Err(NomadError::NotFound(_)) | Err(NomadError::PathTraversal) => {
            shared.stats.not_found_count.fetch_add(1, Ordering::Relaxed);
            return RequestOutcome::ReplyBytes(not_found_page(route).into_bytes());
        }
        Err(e) => {
            tracing::warn!(error = %e, route = %route, "page path resolve failed");
            return RequestOutcome::Drop;
        }
    };

    if request_allowed(&abs, remote_identity, shared.allow_executable_pages) == AclDecision::Deny {
        return deny_pages_or_files();
    }

    #[cfg(unix)]
    if shared.allow_executable_pages && is_unix_executable(&abs) {
        // LinkManager request handlers must return RequestOutcome synchronously
        // (no deferred-reply API). CGI therefore runs inline with a process-group
        // timeout in `run_cgi`; moving this off-thread without dropping the reply
        // requires rsReticulum support.
        let fields = decode_request_fields(data)
            .map(|f| f.fields)
            .unwrap_or_default();
        let max = shared.store.roots().max_page_bytes;
        match run_cgi(&abs, link_id, remote_identity, &fields, max, &shared.cgi) {
            Ok(bytes) => {
                shared.stats.page_hits.fetch_add(1, Ordering::Relaxed);
                return RequestOutcome::ReplyBytes(bytes);
            }
            Err(e) => {
                tracing::warn!(error = %e, route = %route, "nomad CGI page failed");
                return RequestOutcome::ReplyBytes(script_failed_page(route).into_bytes());
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (link_id, data);
    }

    // With scripts off, an executable page is a program, not content: its
    // text (which may hold secrets) must not go out as if it were a page.
    if !shared.allow_executable_pages && is_unix_executable(&abs) {
        shared.stats.not_found_count.fetch_add(1, Ordering::Relaxed);
        return RequestOutcome::ReplyBytes(not_found_page(route).into_bytes());
    }

    match shared.store.read_page_route(route) {
        Ok(bytes) => {
            shared.stats.page_hits.fetch_add(1, Ordering::Relaxed);
            RequestOutcome::ReplyBytes(bytes)
        }
        Err(NomadError::NotFound(_)) => {
            shared.stats.not_found_count.fetch_add(1, Ordering::Relaxed);
            RequestOutcome::ReplyBytes(not_found_page(route).into_bytes())
        }
        Err(e) => {
            tracing::warn!(error = %e, route = %route, "nomad page serve failed");
            RequestOutcome::Drop
        }
    }
}

/// Serves a file from the files directory, after the allow list check.
fn serve_file(
    shared: &SharedState,
    route: &str,
    remote_identity: Option<&Identity>,
) -> RequestOutcome {
    let rel = match strip_file_prefix(route) {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!(error = %e, route = %route, "invalid file route");
            return RequestOutcome::Drop;
        }
    };
    let abs = match resolve_under_root(&shared.store.roots().files_dir, rel) {
        Ok(p) => p,
        Err(NomadError::NotFound(_)) | Err(NomadError::PathTraversal) => {
            shared.stats.not_found_count.fetch_add(1, Ordering::Relaxed);
            return RequestOutcome::Drop;
        }
        Err(e) => {
            tracing::warn!(error = %e, route = %route, "file path resolve failed");
            return RequestOutcome::Drop;
        }
    };

    if request_allowed(&abs, remote_identity, shared.allow_executable_pages) == AclDecision::Deny {
        return deny_pages_or_files();
    }

    match shared.store.read_file_route(route) {
        Ok(bytes) => {
            shared.stats.file_hits.fetch_add(1, Ordering::Relaxed);
            // Prefer ReplyBytes for file bodies so LinkSession receives content as a
            // RESPONSE packet (Cursor ReplyFile was completing with empty payloads on
            // loopback TCP). Filename still comes from the request path on the client.
            let _rel_name = route.strip_prefix(FILE_PREFIX).unwrap_or(route).to_string();
            let _auto_compress = bytes.len() < FILE_AUTO_COMPRESS_MAX_BYTES;
            RequestOutcome::ReplyBytes(bytes)
        }
        Err(NomadError::NotFound(_)) => {
            // Files have no Micron 404 body — drop silently (NomadNet parity).
            shared.stats.not_found_count.fetch_add(1, Ordering::Relaxed);
            RequestOutcome::Drop
        }
        Err(e) => {
            tracing::warn!(error = %e, route = %route, "nomad file serve failed");
            RequestOutcome::Drop
        }
    }
}

/// Serves an image from the media route, converting and caching it as needed.
fn serve_media(
    shared: &SharedState,
    data: &[u8],
    remote_identity: Option<&Identity>,
) -> RequestOutcome {
    let media = match decode_media_request(data) {
        Ok(m) => m,
        Err(_) => return RequestOutcome::Drop,
    };

    let rel = media
        .path
        .trim()
        .strip_prefix("/media/")
        .unwrap_or(media.path.trim())
        .trim_start_matches('/');
    if rel.is_empty() {
        return RequestOutcome::Drop;
    }

    let basename = std::path::Path::new(rel)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    let Some(ext) = media_extension(basename) else {
        return RequestOutcome::Drop;
    };
    if !is_media_ext(ext) {
        return RequestOutcome::Drop;
    }

    let abs = match resolve_under_root(&shared.store.roots().pages_dir, rel) {
        Ok(p) => p,
        Err(_) => return RequestOutcome::Drop,
    };

    // NomadNet checks absolute path length ≤ 512.
    if abs.to_string_lossy().len() > 512 {
        return RequestOutcome::Drop;
    }

    if request_allowed(&abs, remote_identity, shared.allow_executable_pages) == AclDecision::Deny {
        return RequestOutcome::Drop;
    }

    let source = match shared.store.read_media_rel(rel) {
        Ok(bytes) => bytes,
        Err(NomadError::TooLarge { .. }) => return RequestOutcome::Drop,
        Err(NomadError::NotFound(_)) => {
            shared.stats.not_found_count.fetch_add(1, Ordering::Relaxed);
            return RequestOutcome::Drop;
        }
        Err(e) => {
            tracing::warn!(error = %e, path = %rel, "nomad media serve failed");
            return RequestOutcome::Drop;
        }
    };

    let (reply_bytes, reply_name) = if is_native_media_ext(ext) {
        (source, basename.to_string())
    } else {
        let quality = shared.media_conversion_quality;
        let max_dim = shared.media_conversion_max_dimension;
        let key = cache_key_for_source(&source, quality, max_dim);
        let cached = {
            let mut cache = shared.media_cache.lock().unwrap_or_else(|e| {
                tracing::warn!("media_cache lock poisoned; recovering");
                e.into_inner()
            });
            match cache.get(&key) {
                Ok(hit) => hit,
                Err(e) => {
                    tracing::warn!(error = %e, "media cache get failed");
                    None
                }
            }
        };
        let webp = if let Some(hit) = cached {
            hit
        } else {
            let converted = match convert_bytes_to_webp(&source, quality, max_dim) {
                Ok(bytes) => bytes,
                Err(e) => {
                    tracing::warn!(error = %e, path = %rel, "media conversion failed");
                    return RequestOutcome::Drop;
                }
            };
            let mut cache = shared.media_cache.lock().unwrap_or_else(|e| {
                tracing::warn!("media_cache lock poisoned; recovering");
                e.into_inner()
            });
            if let Err(e) = cache.insert(key, converted.clone()) {
                tracing::warn!(error = %e, "media cache insert failed");
            }
            converted
        };
        (webp, converted_basename(basename))
    };

    shared.stats.media_hits.fetch_add(1, Ordering::Relaxed);
    let _auto_compress = reply_bytes.len() < FILE_AUTO_COMPRESS_MAX_BYTES;
    RequestOutcome::ReplyFile {
        source: Box::new(Cursor::new(reply_bytes)),
        metadata: Some(pack_file_name_metadata(&reply_name)),
    }
}

#[cfg(test)]
mod tests {

    fn drain_resource_source(
        mut source: Box<dyn rns_runtime::resource_source::ResourceSource>,
    ) -> Vec<u8> {
        use std::io::{Read, Seek, SeekFrom};
        source.seek(SeekFrom::Start(0)).expect("seek");
        let mut buf = Vec::new();
        source.read_to_end(&mut buf).expect("read");
        buf
    }

    use super::*;
    use crate::request::encode_media_request;
    use crate::storage::NomadContentRoots;
    use rns_runtime::link_manager::RequestOutcome;
    use tempfile::TempDir;

    /// Test helper: shared state with the given pages and files and scripts off.
    fn shared_with_content(
        dir: &TempDir,
        pages: &[(&str, &[u8])],
        files: &[(&str, &[u8])],
    ) -> Arc<SharedState> {
        shared_with_content_opts(dir, pages, files, false)
    }

    /// Test helper: like `shared_with_content`, with scripts on or off.
    fn shared_with_content_opts(
        dir: &TempDir,
        pages: &[(&str, &[u8])],
        files: &[(&str, &[u8])],
        allow_executable_pages: bool,
    ) -> Arc<SharedState> {
        shared_with_cgi(
            dir,
            pages,
            files,
            allow_executable_pages,
            CgiOptions::default(),
        )
    }

    /// Test helper: like `shared_with_content_opts`, with chosen script options.
    fn shared_with_cgi(
        dir: &TempDir,
        pages: &[(&str, &[u8])],
        files: &[(&str, &[u8])],
        allow_executable_pages: bool,
        cgi: CgiOptions,
    ) -> Arc<SharedState> {
        let store = NomadContentStore::new(NomadContentRoots::under(dir.path())).unwrap();
        for (path, body) in pages {
            store.write_page_rel(path, body).unwrap();
        }
        for (path, body) in files {
            store.write_file_rel(path, body).unwrap();
        }
        let shared = Arc::new(SharedState {
            display_name: Mutex::new("Test".into()),
            store,
            routes: RwLock::new(RouteTable::new()),
            stats: NomadServeStatsInner::new(),
            budget: RequestBudget::new(),
            allow_executable_pages,
            cgi,
            media_cache: Mutex::new(MediaCache::new(MediaCacheConfig::memory_only()).unwrap()),
            media_conversion_quality: DEFAULT_CONVERSION_QUALITY,
            media_conversion_max_dimension: DEFAULT_CONVERSION_MAX_DIMENSION,
        });
        {
            let mut routes = shared.routes.write().unwrap();
            rebuild_routes(&mut routes, &shared.store).unwrap();
        }
        shared
    }

    /// Test helper: sends a request for a route hash straight to the request handler.
    fn call(
        shared: &SharedState,
        route_hash: [u8; 16],
        data: Vec<u8>,
        remote: Option<Identity>,
    ) -> RequestOutcome {
        handle_request(shared, [0u8; 16], route_hash, data, remote)
    }

    /// Test helper: an identity with a chosen hash.
    fn identity_with_hash(hash: [u8; 16]) -> Identity {
        let mut id = Identity::new();
        id.hash = hash;
        id
    }

    /// The request handler serves both a page and a file.
    #[test]
    fn link_request_handler_serves_page_and_file() {
        let dir = TempDir::new().unwrap();
        let shared = shared_with_content(
            &dir,
            &[("index.mu", b"> Hello from host\n")],
            &[("readme.txt", b"file-bytes")],
        );

        let page_hash = path_hash("/page/index.mu");
        match call(&shared, page_hash, Vec::new(), None) {
            RequestOutcome::ReplyBytes(bytes) => {
                assert_eq!(bytes, b"> Hello from host\n");
            }
            _ => panic!("expected page reply from link request handler"),
        }

        let file_hash = path_hash("/file/readme.txt");
        match call(&shared, file_hash, Vec::new(), None) {
            RequestOutcome::ReplyBytes(data) => {
                assert_eq!(data, b"file-bytes");
            }
            _ => panic!("expected ReplyBytes from link request handler"),
        }

        let stats = shared.stats.snapshot();
        assert_eq!(stats.page_hits, 1);
        assert_eq!(stats.file_hits, 1);
        assert_eq!(stats.request_count, 2);
        assert_eq!(stats.visitors, 0, "nobody identified");

        // Visitors who identify are counted once each.
        let (amy, ben) = (identity_with_hash([1; 16]), identity_with_hash([2; 16]));
        for visitor in [&amy, &ben, &amy, &amy] {
            call(&shared, page_hash, Vec::new(), Some(visitor.clone()));
        }
        call(&shared, page_hash, Vec::new(), None);
        assert_eq!(shared.stats.snapshot().visitors, 2);
    }

    /// A file reply keeps the nested relative name.
    #[test]
    fn file_reply_preserves_nested_relative_name() {
        let dir = TempDir::new().unwrap();
        let shared = shared_with_content(
            &dir,
            &[("index.mu", b"> ok\n")],
            &[("photos/pic.png", b"PNG")],
        );
        match call(&shared, path_hash("/file/photos/pic.png"), Vec::new(), None) {
            RequestOutcome::ReplyBytes(data) => {
                assert_eq!(data, b"PNG");
            }
            _ => panic!("expected ReplyBytes for nested file"),
        }
    }

    /// An unknown path hash neither clears nor rescans the routes.
    #[test]
    fn unknown_path_hash_does_not_clear_or_rescan_routes() {
        let dir = TempDir::new().unwrap();
        let shared = shared_with_content(&dir, &[("index.mu", b"> ok\n")], &[]);
        let before = shared.routes.read().unwrap().by_hash.len();
        assert!(before >= 1);

        match call(&shared, [0u8; 16], Vec::new(), None) {
            RequestOutcome::ReplyBytes(bytes) => {
                let body = String::from_utf8_lossy(&bytes);
                assert!(body.contains("Not found"));
            }
            _ => panic!("expected not-found Micron reply"),
        }

        let after = shared.routes.read().unwrap().by_hash.len();
        assert_eq!(before, after, "soft-miss must not wipe the route table");

        match call(&shared, path_hash("/page/index.mu"), Vec::new(), None) {
            RequestOutcome::ReplyBytes(bytes) => assert_eq!(bytes, b"> ok\n"),
            _ => panic!("expected page reply after unknown-hash miss"),
        }
    }

    /// A missing file gets no reply.
    #[test]
    fn missing_file_drops_without_reply() {
        let dir = TempDir::new().unwrap();
        let shared = shared_with_content(&dir, &[("index.mu", b"> ok\n")], &[]);
        {
            let mut routes = shared.routes.write().unwrap();
            routes.register("/file/gone.bin".into()).unwrap();
        }
        match call(&shared, path_hash("/file/gone.bin"), Vec::new(), None) {
            RequestOutcome::Drop => {}
            _ => panic!("expected Drop for missing file"),
        }
        assert_eq!(shared.stats.not_found_count.load(Ordering::Relaxed), 1);
    }

    /// The request budget limits how many requests run at once.
    #[test]
    fn request_budget_bounds_in_flight_concurrency() {
        let budget = RequestBudget::new();
        let mut guards = Vec::new();
        for _ in 0..MAX_IN_FLIGHT_REQUESTS {
            guards.push(budget.try_acquire().expect("admit under cap"));
        }
        assert!(
            budget.try_acquire().is_none(),
            "must reject over concurrency"
        );
        drop(guards);
        assert!(
            budget.try_acquire().is_some(),
            "must admit again after in-flight drain"
        );
    }

    /// The request budget limits how many requests arrive in a time window.
    #[test]
    fn request_budget_bounds_window_count() {
        let budget = RequestBudget::new();
        for _ in 0..MAX_REQUESTS_PER_WINDOW {
            assert!(budget.try_acquire().is_some());
        }
        assert!(budget.try_acquire().is_none(), "must reject over window");
    }

    /// Dotfile routes that were never registered are not served.
    #[test]
    fn link_request_handler_skips_unregistered_dotfile_routes() {
        let dir = TempDir::new().unwrap();
        let shared = shared_with_content(&dir, &[("index.mu", b"> ok\n")], &[]);
        let forbidden = path_hash("/page/.secret.mu");
        match call(&shared, forbidden, Vec::new(), None) {
            RequestOutcome::ReplyBytes(bytes) => {
                let body = String::from_utf8_lossy(&bytes);
                assert!(body.contains("Not found"));
            }
            RequestOutcome::Drop => panic!("expected not-found reply"),
            _ => panic!("unexpected request outcome"),
        }
        assert_eq!(shared.stats.page_hits.load(Ordering::Relaxed), 0);
    }

    /// Reloading the routes picks up a new page.
    #[test]
    fn reload_routes_picks_up_new_page() {
        let dir = TempDir::new().unwrap();
        let shared = shared_with_content(&dir, &[("index.mu", b"> ok\n")], &[]);
        shared
            .store
            .write_page_rel("extra.mu", b"> extra\n")
            .unwrap();
        match call(&shared, path_hash("/page/extra.mu"), Vec::new(), None) {
            RequestOutcome::ReplyBytes(bytes) => {
                assert!(String::from_utf8_lossy(&bytes).contains("Not found"));
            }
            _ => panic!("expected not-found before reload"),
        }
        {
            let mut routes = shared.routes.write().unwrap();
            rebuild_routes(&mut routes, &shared.store).unwrap();
        }
        match call(&shared, path_hash("/page/extra.mu"), Vec::new(), None) {
            RequestOutcome::ReplyBytes(bytes) => assert_eq!(bytes, b"> extra\n"),
            _ => panic!("expected reply after reload"),
        }
    }

    /// The request budget keeps working after its lock was poisoned.
    #[test]
    fn request_budget_recovers_from_poison() {
        let budget = RequestBudget::new();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = budget.state.lock().unwrap();
            panic!("poison budget");
        }));
        let guard = budget
            .try_acquire()
            .expect("must admit after poison recovery");
        drop(guard);
        assert!(
            budget.try_acquire().is_some(),
            "in_flight must decrement after poisoned drop path"
        );
    }

    /// Route lookup keeps working after its lock was poisoned.
    #[test]
    fn lookup_route_recovers_from_poison() {
        let dir = TempDir::new().unwrap();
        let shared = shared_with_content(&dir, &[("index.mu", b"> ok\n")], &[]);
        let page_hash = path_hash("/page/index.mu");
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = shared.routes.write().unwrap();
            panic!("poison routes");
        }));
        assert_eq!(
            lookup_route(&shared, page_hash).as_deref(),
            Some("/page/index.mu")
        );
    }

    /// The announce loop stops only when the transport is closed.
    #[test]
    fn announce_loop_stops_only_on_transport_closed() {
        assert!(should_stop_announce_loop(&NomadError::TransportClosed));
        assert!(!should_stop_announce_loop(&NomadError::message("other")));
        assert!(!should_stop_announce_loop(&NomadError::NotFound(
            "x".into()
        )));
    }

    /// Two routes with the same hash are reported as a collision.
    #[test]
    fn route_register_detects_hash_collision() {
        let mut table = RouteTable::new();
        let route = "/page/a.mu".to_string();
        let hash = path_hash(&route);
        table
            .by_hash
            .insert(hash, "/page/colliding-other.mu".into());
        let err = table.register(route).unwrap_err();
        assert!(err.to_string().contains("collision"));
    }

    /// The display name is clamped when it is set through the shared lock.
    #[test]
    fn display_name_clamp_via_shared_mutex() {
        let dir = TempDir::new().unwrap();
        let shared = shared_with_content(&dir, &[("index.mu", b"> ok\n")], &[]);
        {
            let mut guard = shared.display_name.lock().unwrap();
            *guard = clamp_node_name("  hi\nthere  ");
        }
        assert_eq!(shared_display_name(&shared), "hithere");
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = shared.display_name.lock().unwrap();
            panic!("poison name");
        }));
        {
            let mut guard = shared
                .display_name
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *guard = clamp_node_name("recovered");
        }
        assert_eq!(shared_display_name(&shared), "recovered");
    }

    /// The media route is registered.
    #[test]
    fn media_route_is_registered() {
        let dir = TempDir::new().unwrap();
        let shared = shared_with_content(&dir, &[("index.mu", b"> ok\n")], &[]);
        assert_eq!(
            lookup_route(&shared, path_hash(MEDIA_ROUTE)).as_deref(),
            Some(MEDIA_ROUTE)
        );
    }

    /// Media is served as WebP with the base name in the metadata.
    #[test]
    fn media_serves_webp_with_basename_metadata() {
        let dir = TempDir::new().unwrap();
        let shared = shared_with_content(
            &dir,
            &[("index.mu", b"> ok\n"), ("img/Hero.WEBP", b"RIFFWEBP")],
            &[],
        );
        let body = encode_media_request("/media/img/Hero.WEBP");
        match call(&shared, path_hash(MEDIA_ROUTE), body, None) {
            RequestOutcome::ReplyFile { source, metadata } => {
                let data = drain_resource_source(source);
                assert_eq!(data, b"RIFFWEBP");
                let meta = metadata.expect("basename metadata");
                let value = rmpv::decode::read_value(&mut &meta[..]).unwrap();
                let map = value.as_map().unwrap();
                assert_eq!(map[0].1.as_slice(), Some(b"Hero.WEBP".as_slice()));
            }
            other => panic!("expected ReplyFile, got {other:?}"),
        }
        assert_eq!(shared.stats.media_hits.load(Ordering::Relaxed), 1);
    }

    /// A media request for a missing key gets no reply.
    #[test]
    fn media_missing_key_drops() {
        let dir = TempDir::new().unwrap();
        let shared = shared_with_content(&dir, &[("index.mu", b"> ok\n"), ("a.webp", b"x")], &[]);
        let map = vec![(
            rmpv::Value::String("path".into()),
            rmpv::Value::String("a.webp".into()),
        )];
        let mut buf = Vec::new();
        rmpv::encode::write_value(&mut buf, &rmpv::Value::Map(map)).unwrap();
        match call(&shared, path_hash(MEDIA_ROUTE), buf, None) {
            RequestOutcome::Drop => {}
            _ => panic!("expected Drop when key missing"),
        }
    }

    /// A PNG is converted to WebP and cached.
    #[test]
    fn media_converts_png_and_caches() {
        let dir = TempDir::new().unwrap();
        let png = {
            use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
            use std::io::Cursor;
            let img = RgbImage::from_pixel(2, 2, Rgb([0, 128, 255]));
            let mut buf = Vec::new();
            DynamicImage::ImageRgb8(img)
                .write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
                .unwrap();
            buf
        };
        let shared = shared_with_content(&dir, &[("index.mu", b"> ok\n"), ("pix.png", &png)], &[]);
        let body = encode_media_request("pix.png");
        let first = call(&shared, path_hash(MEDIA_ROUTE), body.clone(), None);
        let webp_bytes = match first {
            RequestOutcome::ReplyFile {
                source, metadata, ..
            } => {
                let name = crate::client::reply_file_name(metadata.as_deref());
                assert_eq!(name.as_deref(), Some("pix.webp"));
                let data = drain_resource_source(source);
                assert!(data.windows(4).any(|w| w == b"WEBP"));
                data
            }
            other => panic!("expected converted ReplyFile, got {other:?}"),
        };
        assert_eq!(shared.stats.media_hits.load(Ordering::Relaxed), 1);
        assert_eq!(
            shared.media_cache.lock().unwrap().memory_len(),
            1,
            "conversion must populate media cache"
        );
        // Second hit should serve from cache (same bytes).
        match call(&shared, path_hash(MEDIA_ROUTE), body, None) {
            RequestOutcome::ReplyFile { source, .. } => {
                assert_eq!(drain_resource_source(source), webp_bytes)
            }
            other => panic!("expected cached ReplyFile, got {other:?}"),
        }
        shared.media_cache.lock().unwrap().clear().unwrap();
        assert_eq!(shared.media_cache.lock().unwrap().memory_len(), 0);
    }

    /// An unsupported media extension is rejected.
    #[test]
    fn media_rejects_unsupported_ext() {
        let dir = TempDir::new().unwrap();
        let shared = shared_with_content(&dir, &[("index.mu", b"> ok\n"), ("a.txt", b"nope")], &[]);
        let body = encode_media_request("a.txt");
        match call(&shared, path_hash(MEDIA_ROUTE), body, None) {
            RequestOutcome::Drop => {}
            _ => panic!("expected Drop for unsupported media type"),
        }
    }

    /// An anonymous visitor to a protected page gets the not-allowed page.
    #[test]
    fn allowed_denies_anonymous_page_with_not_allowed_body() {
        let dir = TempDir::new().unwrap();
        let shared = shared_with_content(
            &dir,
            &[("index.mu", b"> ok\n"), ("secret.mu", b"> no\n")],
            &[],
        );
        let hash = [0x42u8; 16];
        std::fs::write(
            dir.path().join("pages/secret.mu.allowed"),
            format!("{}\n", hex::encode(hash)),
        )
        .unwrap();
        match call(&shared, path_hash("/page/secret.mu"), Vec::new(), None) {
            RequestOutcome::ReplyBytes(bytes) => {
                let body = String::from_utf8_lossy(&bytes);
                assert!(body.contains("Request Not Allowed"));
            }
            _ => panic!("expected not-allowed micron"),
        }
        match call(
            &shared,
            path_hash("/page/secret.mu"),
            Vec::new(),
            Some(identity_with_hash(hash)),
        ) {
            RequestOutcome::ReplyBytes(bytes) => assert_eq!(bytes, b"> no\n"),
            _ => panic!("expected allow for listed identity"),
        }
    }

    /// An anonymous visitor to a protected file gets the not-allowed page.
    #[test]
    fn allowed_denies_file_with_not_allowed_body() {
        let dir = TempDir::new().unwrap();
        let shared =
            shared_with_content(&dir, &[("index.mu", b"> ok\n")], &[("secret.bin", b"ABC")]);
        let hash = [0x7au8; 16];
        std::fs::write(
            dir.path().join("files/secret.bin.allowed"),
            format!("{}\n", hex::encode(hash)),
        )
        .unwrap();
        match call(&shared, path_hash("/file/secret.bin"), Vec::new(), None) {
            RequestOutcome::ReplyBytes(bytes) => {
                assert!(String::from_utf8_lossy(&bytes).contains("Request Not Allowed"));
            }
            _ => panic!("expected not-allowed micron for file deny"),
        }
    }

    /// A denied media request gets no reply.
    #[test]
    fn media_acl_deny_drops() {
        let dir = TempDir::new().unwrap();
        let shared =
            shared_with_content(&dir, &[("index.mu", b"> ok\n"), ("lock.webp", b"W")], &[]);
        let hash = [0x99u8; 16];
        std::fs::write(
            dir.path().join("pages/lock.webp.allowed"),
            format!("{}\n", hex::encode(hash)),
        )
        .unwrap();
        let body = encode_media_request("lock.webp");
        match call(&shared, path_hash(MEDIA_ROUTE), body, None) {
            RequestOutcome::Drop => {}
            _ => panic!("media ACL deny must Drop"),
        }
        let body = encode_media_request("lock.webp");
        match call(
            &shared,
            path_hash(MEDIA_ROUTE),
            body,
            Some(identity_with_hash(hash)),
        ) {
            RequestOutcome::ReplyFile { source, .. } => {
                assert_eq!(drain_resource_source(source), b"W")
            }
            _ => panic!("listed identity must receive media"),
        }
    }

    /// With scripts off, an executable page's text is not sent.
    #[test]
    #[cfg(unix)]
    fn cgi_off_does_not_send_an_executable_pages_text() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new().unwrap();
        let shared = shared_with_content(&dir, &[("index.mu", b"> ok\n")], &[]);
        let script = dir.path().join("pages/dyn.mu");
        std::fs::write(&script, b"#!/bin/sh\necho SHOULD_NOT_RUN\n").unwrap();
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).unwrap();
        {
            let mut routes = shared.routes.write().unwrap();
            rebuild_routes(&mut routes, &shared.store).unwrap();
        }
        match call(&shared, path_hash("/page/dyn.mu"), Vec::new(), None) {
            RequestOutcome::ReplyBytes(bytes) => {
                let text = String::from_utf8_lossy(&bytes);
                assert!(!text.contains("SHOULD_NOT_RUN"), "{text}");
                assert_eq!(bytes, not_found_page("/page/dyn.mu").into_bytes());
            }
            _ => panic!("CGI off must answer, not leak or run the script"),
        }
    }

    /// With scripts on, an executable page runs with the request's form fields.
    #[test]
    #[cfg(unix)]
    fn cgi_on_runs_executable_page_with_fields() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new().unwrap();
        let shared = shared_with_content_opts(&dir, &[("index.mu", b"> ok\n")], &[], true);
        let script = dir.path().join("pages/dyn.mu");
        std::fs::write(&script, b"#!/bin/sh\nprintf '> %s\\n' \"$field_q\"\n").unwrap();
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).unwrap();
        {
            let mut routes = shared.routes.write().unwrap();
            rebuild_routes(&mut routes, &shared.store).unwrap();
        }
        let mut fields = std::collections::BTreeMap::new();
        fields.insert("field_q".into(), "cgi-ok".into());
        let data = crate::request::encode_request_fields(&fields);
        match call(&shared, path_hash("/page/dyn.mu"), data, None) {
            RequestOutcome::ReplyBytes(bytes) => {
                assert_eq!(bytes, b"> cgi-ok\n");
            }
            other => panic!("expected CGI stdout reply, got {other:?}"),
        }
    }

    /// Writes an executable script into the pages directory and refreshes the routes.
    #[cfg(unix)]
    fn write_script(shared: &SharedState, dir: &TempDir, name: &str, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        let script = dir.path().join("pages").join(name);
        std::fs::write(&script, body).unwrap();
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).unwrap();
        let mut routes = shared.routes.write().unwrap();
        rebuild_routes(&mut routes, &shared.store).unwrap();
    }

    /// Asserts that `route` answers with the failure page naming that route.
    #[cfg(unix)]
    fn assert_failure_page(shared: &SharedState, route: &str) {
        match call(shared, path_hash(route), Vec::new(), None) {
            RequestOutcome::ReplyBytes(bytes) => {
                let body = String::from_utf8_lossy(&bytes);
                assert!(
                    body.contains("Page failed") && body.contains(route),
                    "{body}"
                );
            }
            other => panic!("expected an error page for {route}, got {other:?}"),
        }
    }

    /// A script that is too big, too slow or cannot start gets an error page naming its route.
    #[test]
    #[cfg(unix)]
    fn cgi_failure_replies_with_an_error_page() {
        let dir = TempDir::new().unwrap();
        let cgi = CgiOptions {
            timeout: std::time::Duration::from_millis(300),
            ..CgiOptions::default()
        };
        let shared = shared_with_cgi(&dir, &[("index.mu", b"> ok\n")], &[], true, cgi);
        let max = shared.store.roots().max_page_bytes;

        // Output over the page limit.
        write_script(
            &shared,
            &dir,
            "huge.mu",
            &format!("#!/bin/sh\nhead -c {} /dev/zero\n", max + 1),
        );
        assert_failure_page(&shared, "/page/huge.mu");

        // A script that outlives the timeout.
        write_script(&shared, &dir, "slow.mu", "#!/bin/sh\nsleep 30\n");
        assert_failure_page(&shared, "/page/slow.mu");

        // An executable whose interpreter does not exist, so it cannot start.
        write_script(&shared, &dir, "broken.mu", "#!/nonexistent/interpreter\n");
        assert_failure_page(&shared, "/page/broken.mu");
    }

    /// The allow list is checked before a script runs.
    #[test]
    #[cfg(unix)]
    fn acl_runs_before_cgi() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new().unwrap();
        let shared = shared_with_content_opts(&dir, &[("index.mu", b"> ok\n")], &[], true);
        let script = dir.path().join("pages/dyn.mu");
        std::fs::write(&script, b"#!/bin/sh\necho ran\n").unwrap();
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).unwrap();
        let hash = [0x55u8; 16];
        std::fs::write(
            dir.path().join("pages/dyn.mu.allowed"),
            format!("{}\n", hex::encode(hash)),
        )
        .unwrap();
        {
            let mut routes = shared.routes.write().unwrap();
            rebuild_routes(&mut routes, &shared.store).unwrap();
        }
        match call(&shared, path_hash("/page/dyn.mu"), Vec::new(), None) {
            RequestOutcome::ReplyBytes(bytes) => {
                assert!(String::from_utf8_lossy(&bytes).contains("Request Not Allowed"));
            }
            _ => panic!("ACL must deny before CGI"),
        }
    }

    /// An executable `.allowed` file runs when scripts are on.
    #[test]
    #[cfg(unix)]
    fn executable_allowed_runs_when_cgi_enabled() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new().unwrap();
        let shared = shared_with_content_opts(
            &dir,
            &[("index.mu", b"> ok\n"), ("gate.mu", b"> in\n")],
            &[],
            true,
        );
        let hash = [0x66u8; 16];
        let allowed = dir.path().join("pages/gate.mu.allowed");
        std::fs::write(
            &allowed,
            format!("#!/bin/sh\nprintf '%s\\n' '{}'\n", hex::encode(hash)),
        )
        .unwrap();
        let mut perms = std::fs::metadata(&allowed).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&allowed, perms).unwrap();
        match call(
            &shared,
            path_hash("/page/gate.mu"),
            Vec::new(),
            Some(identity_with_hash(hash)),
        ) {
            RequestOutcome::ReplyBytes(bytes) => assert_eq!(bytes, b"> in\n"),
            other => panic!("expected allow via executable .allowed, got {other:?}"),
        }
        match call(&shared, path_hash("/page/gate.mu"), Vec::new(), None) {
            RequestOutcome::ReplyBytes(bytes) => {
                assert!(String::from_utf8_lossy(&bytes).contains("Request Not Allowed"));
            }
            _ => panic!("anonymous must still be denied"),
        }
    }
}
