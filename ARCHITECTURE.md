# Architecture

rsNomad is a single Rust library crate (`crates/nomad-core`, package `nomad-core`)
that implements Nomad Network page, file, and media hosting over Reticulum Links. It
is an embeddable interaction layer: browser UI, Micron rendering, and image caches
for remote content belong in clients such as mesh-client.

## High-level design

```text
 embedder / host process (e.g. mesh-client sidecar)
   |  spawns NomadNode, calls content CRUD, reload_routes, announce
   v
+--------------------------- nomad-core ---------------------------+
| NomadNode (node.rs)                                               |
|   - registers nomadnetwork.node destination (rsReticulum)         |
|   - Link request handler, in-flight budget + rate limit           |
|   - routes: /page/..., /file/..., /media                          |
|   - announces with display-name app data (announce.rs)            |
|                                                                   |
|  paths.rs      route normalization, path hashing, safe resolve    |
|  storage.rs    NomadContentStore under pages/ and files/          |
|  acl.rs        .allowed identity allowlists                       |
|  cgi.rs        opt-in hardened executable pages (Unix, host privs) |
|  micron.rs     default/404/not-allowed pages, text sanitization   |
|  request.rs    MessagePack form + /media payload codecs           |
|  media_convert.rs  PNG/JPG/GIF/BMP/TIFF -> WebP conversion        |
|  media_cache.rs    in-memory LRU / opt-in disk cache              |
|  client.rs     request builder helpers and timeout stages         |
|  error.rs      NomadError                                         |
+-------------------------------------------------------------------+
        |                                   |
        v                                   v
  content roots (pages/, files/)      rsReticulum (Link, crypto, transport)
```

## Actors and actions

| Actor | Actions |
| --- | --- |
| Remote NomadNet / MeshChat peer | Opens a Reticulum Link to `nomadnetwork.node`, requests `/page/...`, `/file/...`, `/media`, submits form bodies, receives replies/resources |
| Embedder / host process | Constructs `NomadContentStore`, spawns `NomadNode`, writes/reads content, reloads routes after CRUD, clears media cache, builds client requests with the helper functions |
| Nomad node (`NomadNode`) | Handles Link requests synchronously on the link event loop, serves content, applies ACLs, optionally runs CGI, converts and caches media, sends announces |
| CGI child process (opt-in) | Runs an executable page or `.allowed` script with the host process's privileges (scripts must be trusted; not a sandbox) in a cleared environment; reads request context from env, writes response to stdout. Isolation requires external controls such as a separate OS user or container |

## Request flow

1. rsReticulum delivers a Link REQUEST to the handler installed by `NomadNode`.
2. The handler checks the in-flight request budget (default 8) and fixed-window rate
   limit (default 60 requests / 10 s).
3. `paths` normalizes the route and validates the content-relative path; unknown path
   hashes do not rescan the filesystem (callers invoke `reload_routes()` after CRUD).
4. For `/page/...` and `/file/...`: resolve under the corresponding root without
   following symlinks, check `.allowed` ACL (`acl`), serve static content from
   `storage` (with size caps) or, when enabled, execute a CGI page (`cgi`). CGI runs
   with host privileges and scripts must be trusted; the cleared environment,
   timeout, and output cap are hardening, not a sandbox.
5. For `/media`: decode `{path, key}` (`request`), resolve under `pages/`, check ACL,
   serve native WebP or convert to WebP via `media_convert` and cache in `media_cache`.
6. Replies are Link responses: `/page/...` and `/file/...` bodies are `Reply` bytes
   (file replies carry no filename metadata), while `/media` returns a `ReplyFile`
   resource with filename metadata. A missing page or unregistered route returns a
   Micron 404 page; a previously registered file that has since been removed (and bad
   `/media` requests) is dropped silently for NomadNet parity.
7. `announce` builds signed/stamped announces using rsReticulum's destination stamper
   at startup, periodically, and on transport reannounce.

## External interfaces

- **Reticulum aspect:** `nomadnetwork.node`; announces carry the display name as raw
  UTF-8 app data (max 256 bytes).
- **Routes:** `/page/...` (`.mu` and other text), `/file/...` (binary downloads),
  exact `/media` (in-page WebP). Wire path hash is the first 16 bytes of SHA-256 of
  the exact route string.
- **Form bodies:** MessagePack map of string keys/values (`field_*`, `var_*`),
  bounded by size/entry/depth limits; injected into CGI environment when enabled.
- **Media payload:** MessagePack map `{path: string, key: any}`.
- **CGI contract:** environment variables (`PATH` sanitized, `link_id`,
  `remote_identity`, `field_*`, `var_*`), stdout returned as page bytes, ~10 s
  timeout, stderr discarded, no shell.
- **Rust API:** exported from `crates/nomad-core/src/lib.rs`; gives content roots/store,
  node config, request builders/decoders, media helpers, ACL/Micron helpers, errors.
  See `cargo doc -p nomad-core --open`.

## Trust boundaries and limits

- Remote peers are untrusted: every route, path, payload, and media input is
  validated and size/depth bounded.
- Content directories are trusted local storage; symlinks and escapes are rejected,
  hard links inside the volume are treated as ordinary content.
- `.allowed` ACLs gate page/file/media access; ACL is evaluated before CGI.
- CGI/executable pages are opt-in (`allow_executable_pages`, default false) and
  Unix-only. They run with the host process's privileges and must be trusted;
  sandboxing/isolation is not provided and requires external controls.
- Media cache disk roots are embedder-owned and must never live under `pages/` or
  `files/`.
- Full threat analysis is in [THREAT_MODEL.md](THREAT_MODEL.md).
