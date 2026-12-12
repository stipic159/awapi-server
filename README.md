# awapi-server

Multi-session WhatsApp API gateway in Rust (**v0.5.1**) powered by [`whatsapp-rust`](../../whatsapp-rust), designed as a modern, drop-in alternative to `wuzapi` with scoped API tokens, WebSocket + Webhook event delivery, resource profiles, and Swagger/OpenAPI documentation.

## Features

- **Multi-Session Engine:** Run many isolated WhatsApp accounts in one process with low per-session RAM overhead (in-memory hot state + unified single-file persistence in `awapi.db`, with automatic migration from legacy `wa.db`) and configurable `ResourceProfile` (`eco`, `balanced`, `performance`).
- **Two-Level Auth & Scoped Tokens:**
  - `AWAPI_ADMIN_TOKEN` for `/admin/*` session and token management.
  - Multiple **Scoped API Tokens** per session (`session:*`, `messages:*`, `media:*`, `groups:*`, `contacts:*`, `calls:manage`, `labels:*`, `channels:*`, `status:send`, `profile:manage`, `business:*`, `community:*`, `*`) with optional `allowed_jids`, `denied_jids`, `rate_limit_per_min`, `expires_at`, and instant revocation.
- **Event Delivery:**
  - Real-time **WebSocket** (`GET /ws`) with typed `AwapiEvent` JSON frames (33 event variants including messages, reactions, calls, chat themes, scheduled messages, app-state sync, identity/ban/stream lifecycle).
  - Optional per-session **HTTP Webhook** with HMAC-SHA256 signature (`X-Awapi-Signature`), custom `webhook_headers`, and persistent SQLite outbox retry queue.
- **Idempotency (`Idempotency-Key`):**
  - Optional `Idempotency-Key` header on all sending endpoints (`/chat/send/*`, `/media/send`, `/chat/forward`, `/chat/schedule`, `/chat/theme/*`, `/status/*`), deduplicated per session in a bounded TTL cache.
- **Startup Safety:** Offline history sync filtering (`emit_offline_history: false` by default) and self-echo filtering (`ignore_from_me: true` by default).
- **OpenAPI / Swagger UI & Admin Dashboard:** Interactive API docs at `/docs`, OpenAPI JSON at `/api-docs/openapi.json`, Prometheus metrics at `/metrics`, and an embedded Web Admin Dashboard at `/ui` (backed by `/admin/overview` and `/admin/sessions/{id}/*` lifecycle endpoints).

## Quick Start (Local)

Requires Rust **1.95+** (uses Edition 2024, matching `whatsapp-rust`).

1. Copy environment variables:
   ```powershell
   copy .env.example .env
   ```
2. Edit `.env` and set a strong `AWAPI_ADMIN_TOKEN`.
3. Run the server:
   ```powershell
   cargo run
   ```
4. Open the Admin Dashboard at `http://localhost:8080/ui`, Swagger UI at `http://localhost:8080/docs`, or check health:
   ```powershell
   curl http://localhost:8080/health
   ```

## Quick Start (Docker)

Because `awapi-server` currently depends on the sibling local `../../whatsapp-rust` crate, `docker-compose.yml` uses `../..` as the build context:

```powershell
copy .env.example .env
docker compose up --build -d
```

Data (unified `awapi.db` containing control-plane state and `wa_session_state` snapshots, or legacy per-session `wa.db`) is persisted in `./data` (or the named volume configured in `docker-compose.yml`).

## Environment Variables

| Variable | Default | Description |
| --- | --- | --- |
| `AWAPI_ADDR` | `0.0.0.0:8080` | HTTP/WS bind address |
| `AWAPI_ADMIN_TOKEN` | *(required)* | Bearer/header token for `/admin/*` endpoints |
| `AWAPI_MEDIA_HMAC_SECRET` | *(derived from admin token)* | HMAC secret for signing `media_handle` tokens |
| `AWAPI_DATA_DIR` | `./data` | Directory for unified `awapi.db` (and legacy `sessions/<id>/wa.db`) |
| `AWAPI_SESSION_STORAGE` | `unified` | Session storage mode: `unified` (RAM + single-file `awapi.db`), `memory` (ephemeral RAM), or `sqlite` (legacy per-session DB) |
| `AWAPI_SNAPSHOT_FLUSH_MS` | `1000` | Debounce interval in ms for flushing dirty session snapshots in `unified` mode |
| `AWAPI_LOG_LEVEL` | `info,awapi_server=debug` | `RUST_LOG` filter string |
| `AWAPI_MAX_MEDIA_BYTES` | `52428800` | Max media upload/download size in bytes (50 MiB) |
| `AWAPI_WS_BUFFER` | `512` | Per-session broadcast channel capacity for WS events |
| `AWAPI_DEFAULT_PROXY` | *(none)* | Fallback proxy URL (`http://...` or `socks5://...`) for sessions without explicit `proxy_url` |
| `AWAPI_RESOURCE_PROFILE` | `balanced` | Default `ResourceProfile`: `eco`, `balanced`, or `performance` |
| `AWAPI_PQXDH_ENABLED` | `false` | Enable post-quantum Signal (PQXDH / Kyber-1024) prekeys & 1:1 sessions globally |
| `AWAPI_WANTED_PREKEY_COUNT` | *(profile default)* | Optional override for wanted Signal prekey count |
| `AWAPI_SIGNAL_CACHE_ENTRIES` | *(profile default)* | Optional override for Signal session cache size |
| `AWAPI_APP_STATE_MAX_MB` | *(profile default)* | Optional override for app-state cache limit in MiB |
| `AWAPI_CORS_ORIGINS` | `*` (permissive) | Comma-separated list of allowed CORS origins (`*` or empty = permissive) |
| `AWAPI_ALLOW_PRIVATE_URLS` | `false` | Allow webhooks and URL media fetches to reach private/loopback IP ranges |

## Authentication

- **Admin routes (`/admin/*`):** pass `Authorization: Bearer <AWAPI_ADMIN_TOKEN>` or `X-Admin-Token: <AWAPI_ADMIN_TOKEN>`.
- **Session routes (`/session/*`, `/chat/*`, `/media/*`, `/group/*`, `/user/*`, `/profile/*`, `/status/*`, `/channel/*`, `/business/*`, `/community/*`, `/labels/*`, `/call/*`, `/ws`):** pass `Authorization: Bearer <SESSION_TOKEN>` or `Token: <SESSION_TOKEN>` (also `?token=<SESSION_TOKEN>` for WebSocket clients that cannot set headers).

## API Overview

- `GET /health`, `GET /readyz`, `GET /metrics` — liveness, readiness, and Prometheus metrics
- `GET /docs`, `GET /api-docs/openapi.json`, `GET /ui` — Swagger UI, OpenAPI spec, and Admin Dashboard
- **Admin (`/admin/*`):**
  - `POST/GET /admin/sessions`, `PATCH/DELETE /admin/sessions/{id}` (supports `webhook_headers`, `ResourceProfile`, `SessionResourceTuning`)
  - `POST /admin/sessions/{id}/connect|disconnect|logout|pair`, `GET /admin/sessions/{id}/qr`
  - `POST/GET /admin/sessions/{id}/tokens`, `DELETE /admin/sessions/{id}/tokens/{token_id}`
  - `POST/GET /admin/proxy-pool`, `DELETE /admin/proxy-pool/{id}`, `POST /admin/sessions/{id}/proxy-pool/release`
  - `GET /admin/overview`
- **Session (`/session/*`):**
  - `GET /session/status`, `POST /session/connect`, `POST /session/disconnect`, `POST /session/logout`, `GET /session/qr`, `POST /session/pair`, `GET /session/tokens/me`
  - `GET/PUT /session/webhook`, `PUT /session/proxy`, `GET/PUT/DELETE /session/s3/config`, `POST /session/s3/test`
  - `GET/PATCH /session/settings`, `PUT /session/settings/link-previews`, `PUT /session/settings/keep-chats-archived`
  - `POST /session/app-state/resync` (supports optional `{ collections, mode }` body with `incremental`/`snapshot`), `GET /session/capping`, `GET /session/timelock`
- **Chat (`/chat/*`):**
  - Messaging: `/chat/send/text`, `/chat/send/album`, `/chat/forward`, `/chat/react`, `/chat/edit`, `/chat/delete`, `/chat/delete-for-me`, `/chat/new-message-id`
  - Rich & Interactive: `/chat/send/poll`, `/chat/poll/vote`, `/chat/poll/decrypt-vote`, `/chat/send/quiz`, `/chat/send/location`, `/chat/send/live-location`, `/chat/send/contact`, `/chat/send/link-preview`, `/chat/send/template`, `/chat/send/carousel`, `/chat/send/list`, `/chat/send/event`, `/chat/event/respond`, `/chat/event/decrypt-response`
  - Themes & Scheduled: `POST /chat/theme/set`, `POST /chat/theme/custom-image`, `POST /chat/theme/clear`, `POST /chat/schedule`, `POST /chat/unschedule`
  - State & History: `/chat/markread`, `/chat/markplayed`, `/chat/presence`, `/chat/pin`, `/chat/pinchat`, `/chat/star`, `/chat/mute`, `/chat/unread`, `/chat/archive`, `/chat/clear`, `/chat/lock`, `DELETE /chat/{jid}`, `GET /chat/list`, `GET /chat/{jid}/messages`, `GET /chat/{jid}/messages/{message_id}`
- **Media (`/media/*`):** `POST /media/send` (`multipart`/`base64`/`url`), `POST /media/download` (with optional S3 export), `POST /media/reupload`
- **Groups (`/group/*`):** `POST /group/create`, `GET /group/list`, `GET /group/{jid}`, `GET /group/{jid}/invitelink`, `POST /group/{jid}/invitelink/revoke`, `POST /group/{jid}/participants`, `PATCH /group/{jid}/settings`, `POST /group/{jid}/name`, `POST /group/{jid}/photo`, `POST /group/{jid}/photo/remove`, `POST /group/{jid}/locked`, `POST /group/{jid}/memberaddmode`, `POST /group/{jid}/ephemeral`, `GET /group/{jid}/requestparticipants`, `POST /group/{jid}/updaterequestparticipants`, `POST /group/{jid}/joinapprovalmode`, `POST /group/join`, `GET /group/join-info`, `POST /group/{jid}/leave`, `POST /group/{jid}/description`, `POST /group/{jid}/member-label`, `POST /group/{jid}/share-history-mode`
- **Users & Profile (`/user/*`):** `POST /user/check`, `POST /user/info`, `GET /user/avatar`, `GET /user/{jid}/avatar`, `GET/PUT /user/privacy`, `POST /user/presence/subscribe`, `GET /user/presence`, `GET /user/presence/{jid}`, `POST /user/business-profile`, `GET /user/contacts`, `POST /user/contact`, `DELETE /user/contact/{jid}`, `POST /user/status-mute`, `GET /user/by-username/{username}`, `GET /user/bots`, `POST /user/block`, `POST /user/unblock`, `GET /user/blocklist`, `GET /user/lids`, `GET /user/lids/{lid}`, `GET /user/lids/pn/{phone}`, `GET /user/profile/me`, `PUT /user/profile/name`, `PUT /user/profile/status`, `PUT/DELETE /user/profile/picture`, `GET /user/profile/username`
- **Status / Stories (`/status/*`):** `GET /status/audience`, `POST /status/text`, `POST /status/image`, `POST /status/video`, `POST /status/audio`, `POST /status/read`, `POST /status/revoke`
- **Channels / Newsletters (`/channel/*`):** `GET /channel/list`, `POST /channel/create`, `GET/DELETE /channel/{jid}`, `POST /channel/{jid}/follow`, `POST /channel/{jid}/unfollow`, `POST /channel/{jid}/mute`, `GET /channel/{jid}/messages`, `POST /channel/{jid}/send/text`, `POST /channel/{jid}/react`, `POST /channel/{jid}/poll`, `POST /channel/{jid}/poll/vote`, `POST /channel/{jid}/edit`, `POST /channel/{jid}/delete`, `GET /channel/invite-info`, `PATCH /channel/{jid}`, `PUT/DELETE /channel/{jid}/picture`, `GET /channel/{jid}/followers`, `POST /channel/live-updates`
- **Business (`/business/*`):** `GET /business/catalog`, `GET /business/collections`, `GET /business/order/{order_id}`, `PUT /business/profile`, `PUT/DELETE /business/profile/cover-photo`, `PUT /business/quick-replies`, `DELETE /business/quick-replies/{id}`, `POST /business/send/product`, `POST /business/send/catalog`
- **Communities (`/community/*`):** `GET /community/list`, `POST /community/create`, `POST /community/{jid}/deactivate`, `GET /community/{jid}/subgroups`, `POST /community/{jid}/subgroups`, `POST /community/{jid}/subgroups/link`, `POST /community/{jid}/subgroups/unlink`, `POST /community/{jid}/subgroups/join`, `POST /community/{jid}/participants/remove`, `POST /community/{jid}/comment`
- **Labels (`/labels/*`):** `GET /labels`, `POST /labels/edit`, `POST /labels/chat`, `POST /labels/message`, `GET /labels/chats/{jid}`, `GET /labels/{label_id}/chats` (reactively synced with phone via `LabelEditUpdate` & `LabelAssociationUpdate`)
- **Calls (`/call/*`):** `POST /call/reject`, `POST /call/link`, `GET /call/link/preview`
- **Events (`GET /ws` & Webhooks):** 33 `AwapiEvent` variants (`session_status`, `message`, `reaction`, `message_edited`, `message_deleted`, `receipt`, `chat_presence`, `call`, `event_response`, `poll_vote`, `group_update`, `presence`, `disappearing_mode_changed`, `newsletter_live_update`, `chat_theme_update`, `scheduled_message_revealed`, `scheduled_message_posted`, `note_edit_update`, `favorites_update`, `favorite_sticker_update`, `remove_recent_sticker_update`, `call_log_sync`, `call_log_history`, `unarchive_chats_setting_update`, `status_privacy_update`, `reachout_timelock_update`, `identity_change`, `temporary_ban`, `stream_replaced`, `client_outdated`, `app_state_sync_failed`, `undecryptable_message`, `lagged`).
