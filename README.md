# awapi-server

Multi-session WhatsApp API gateway in Rust powered by [`whatsapp-rust`](../../whatsapp-rust), designed as a modern, drop-in alternative to `wuzapi` with scoped API tokens, WebSocket + Webhook event delivery, and Swagger/OpenAPI documentation.

## Features (Planned & In-Progress)

- **Multi-Session Engine:** Run many isolated WhatsApp accounts in one process with low per-session RAM overhead (in-memory hot state + unified single-file persistence in `awapi.db`, with automatic migration from legacy `wa.db`).
- **Two-Level Auth & Scoped Tokens:**
  - `AWAPI_ADMIN_TOKEN` for `/admin/*` session and token management.
  - Multiple **Scoped API Tokens** per session (`session:*`, `messages:*`, `media:*`, `groups:*`, `contacts:*`, `calls:manage`, `*`) with optional `allowed_jids`, `denied_jids`, `rate_limit_per_min`, `expires_at`, and instant revocation.
- **Event Delivery:**
  - Real-time **WebSocket** (`GET /ws`) with typed `AwapiEvent` JSON frames.
  - Optional per-session **HTTP Webhook** with HMAC-SHA256 signature (`X-Awapi-Signature`) and bounded retry queue.
- **Startup Safety:** Offline history sync filtering (`emit_offline_history: false` by default) and self-echo filtering (`ignore_from_me: true` by default).
- **OpenAPI / Swagger UI & Admin Dashboard:** Interactive API docs at `/docs`, OpenAPI JSON at `/api-docs/openapi.json`, and an embedded Web Admin Dashboard at `/ui` (backed by `/admin/overview` and `/admin/sessions/{id}/*` lifecycle endpoints).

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
| `AWAPI_DATA_DIR` | `./data` | Directory for unified `awapi.db` (and legacy `sessions/<id>/wa.db`) |
| `AWAPI_SESSION_STORAGE` | `unified` | Session storage mode: `unified` (RAM + single-file `awapi.db`), `memory` (ephemeral RAM), or `sqlite` (legacy per-session DB) |
| `AWAPI_SNAPSHOT_FLUSH_MS` | `1000` | Debounce interval in ms for flushing dirty session snapshots in `unified` mode |
| `AWAPI_LOG_LEVEL` | `info,awapi_server=debug` | `RUST_LOG` filter string |
| `AWAPI_MAX_MEDIA_BYTES` | `52428800` | Max media upload/download size in bytes (50 MiB) |
| `AWAPI_WS_BUFFER` | `512` | Per-session broadcast channel capacity for WS events |
| `AWAPI_DEFAULT_PROXY` | *(none)* | Fallback proxy URL (`http://...` or `socks5://...`) for sessions without explicit `proxy_url` |

## Authentication

- **Admin routes (`/admin/*`):** pass `Authorization: Bearer <AWAPI_ADMIN_TOKEN>` or `X-Admin-Token: <AWAPI_ADMIN_TOKEN>`.
- **Session routes (`/session/*`, `/chat/*`, `/media/*`, `/group/*`, `/user/*`, `/call/*`, `/ws`):** pass `Authorization: Bearer <SESSION_TOKEN>` or `Token: <SESSION_TOKEN>` (also `?token=<SESSION_TOKEN>` for WebSocket clients that cannot set headers).

## API Overview

- `GET /health` — liveness & version check
- `GET /docs` — Swagger UI (`/api-docs/openapi.json`)
- **Admin:**
  - `POST/GET /admin/sessions`, `PATCH/DELETE /admin/sessions/{id}`
  - `POST/GET /admin/sessions/{id}/tokens`, `DELETE /admin/sessions/{id}/tokens/{token_id}`
  - `POST/GET /admin/proxy-pool`, `DELETE /admin/proxy-pool/{id}`
- **Session:** `GET /session/status`, `POST /session/connect`, `POST /session/disconnect`, `POST /session/logout`, `GET /session/qr`, `POST /session/pair`, `GET /session/tokens/me`, `GET/PUT /session/webhook`, `PUT /session/proxy`, `GET/PUT /session/s3/config`
- **Chat:** `POST /chat/send/text`, `/chat/react`, `/chat/edit`, `/chat/delete`, `/chat/markread`, `/chat/presence`, `/chat/send/poll`, `/chat/poll/vote`, `/chat/send/location`, `/chat/send/contact`
- **Media:** `POST /media/send` (`multipart`/`base64`/`url`), `POST /media/download` (with optional S3 upload)
- **Groups:** `POST /group/create`, `GET /group/list`, `GET /group/{jid}`, `GET /group/{jid}/invitelink`, `POST /group/{jid}/participants`, `PATCH /group/{jid}/settings`
- **Users & Calls:** `POST /user/check`, `POST /user/info`, `GET /user/{jid}/avatar`, `POST /user/block`, `POST /user/unblock`, `GET /user/blocklist`, `POST /call/reject`
- **Events:** `GET /ws` — WebSocket event stream
