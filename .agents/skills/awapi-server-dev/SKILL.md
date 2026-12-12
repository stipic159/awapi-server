---
name: awapi-server-dev
description: >-
  Use this skill when adding, modifying, or refactoring endpoints, DTOs, engine/store
  modules, or OpenAPI schemas in awapi-server (v0.5.0).
---

# awapi-server Development Runbook

## Module Architecture (`mod.rs` layout)

- **API layer (`src/api/`)**:
  - `common/guards.rs`: `SessionGuard::new(&auth, &state)` for scope, capability, rate-limit, JID ACL, and client acquisition.
  - `common/idempotency.rs`: `IdempotencyCache` and `extract_idempotency_key`.
  - `dto/`: Domain-split DTO structs/enums (`admin`, `session`, `events`, `chat`, `chat_interactive`, `media`, `group`, `user`, `profile_status`, `channel`, `business`, `community`, `labels_call`, `common`), all re-exported from `src/api/dto/mod.rs` so `crate::api::dto::*` stays canonical.
  - `handlers/`: Each domain module owns its `#[utoipa::path(...)]` handlers and exports `pub fn routes() -> Router<Arc<AppState>>`, merged in `handlers/mod.rs::all_routes()`.
  - `openapi.rs`: Central `ApiDoc` listing all paths; `health.rs`: `/health`, `/readyz`, `/metrics`.
- **Engine (`src/engine/`)**: `session/`, `manager/`, `backend/` (`signal_store/`, `protocol_store/`), `events/`, plus `jid.rs`, `media.rs`, `net.rs`, `proxy.rs`, `ratelimit.rs`.
- **Store (`src/store/`)**: `traits.rs`, `models/`, `sqlite/` (with `read_cache/`).
- **Webhook (`src/webhook/`)**: `mod.rs`, `worker.rs`, `outbox_poller.rs`, `tests.rs`.

## Steps to Add or Update an Endpoint

1. **DTOs**: Add request/response types with `#[derive(..., ToSchema)]` to the matching domain file under `src/api/dto/` (verify `dto/mod.rs` re-exports them via `pub use ...::*;`).
2. **Handler**: Place the handler in the appropriate `src/api/handlers/<domain>/` submodule:
   - Annotate with `#[utoipa::path(...)]` and doc comments.
   - Use `SessionGuard::new(&auth, &state)` (`prepare_message`, `check_message_preflight`, `check_scoped`, `require_scope`, `target_jid`, `client`) rather than repeating raw `auth` + `manager` + `rate_limiter` blocks.
   - Register the route in that domain's `pub fn routes()` inside `src/api/handlers/<domain>/mod.rs` (or the flat handler file for `media`/`profile`/`status`/`labels`/`call`).
3. **OpenAPI**: Add the handler path to `#[openapi(paths(...))]` in `src/api/openapi.rs`.
4. **Tests**: Add fixture/roundtrip checks in `src/api/dto/tests.rs` or HTTP integration assertions in `src/api/tests.rs`.

## Verification

Run before finishing any server change:

```powershell
cargo check --all-targets
cargo clippy --all-targets -- -D warnings
$env:CARGO_INCREMENTAL = '0'; cargo test -j 1
```
