# awapi-server

Multi-session WhatsApp API gateway in Rust powered by [`whatsapp-rust`](../../whatsapp-rust), designed as a modern, drop-in alternative to `wuzapi` with scoped API tokens, WebSocket + Webhook event delivery, and Swagger/OpenAPI documentation.

> Architecture details: see [ARCHITECTURE.md](./ARCHITECTURE.md).

## Features (Planned & In-Progress)

- **Multi-Session Engine:** Run many isolated WhatsApp accounts in one process, with automatic reconnect on restart.
- **Two-Level Auth & Scoped Tokens:**
  - `AWAPI_ADMIN_TOKEN` for `/admin/*` session and token management.
  - Multiple **Scoped API Tokens** per session (`session:*`, `messages:*`, `media:*`, `groups:*`, `contacts:*`, `calls:manage`, `*`) with optional `allowed_jids`, `denied_jids`, `rate_limit_per_min`, `expires_at`, and instant revocation.
- **Event Delivery:**
  - Real-time **WebSocket** (`GET /ws`) with typed `AwapiEvent` JSON frames.
  - Optional per-session **HTTP Webhook** with HMAC-SHA256 signature (`X-Awapi-Signature`) and bounded retry queue.
- **Startup Safety:** Offline history sync filtering (`emit_offline_history: false` by default) and self-echo filtering (`ignore_from_me: true` by default).
- **OpenAPI / Swagger UI:** Interactive API docs at `/docs` and OpenAPI JSON at `/api-docs/openapi.json`.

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
4. Open Swagger UI at `http://localhost:8080/docs` or check health:
   ```powershell
   curl http://localhost:8080/health
   ```

## Quick Start (Docker)

Because `awapi-server` currently depends on the sibling local `../../whatsapp-rust` crate, `docker-compose.yml` uses `../..` as the build context:

```powershell
copy .env.example .env
docker compose up --build -d
```

Data (control-plane `awapi.db` and per-session `wa.db` / media) is persisted in `./data` (or the named volume configured in `docker-compose.yml`).

## Environment Variables

| Variable | Default | Description |
| --- | --- | --- |
| `AWAPI_ADDR` | `0.0.0.0:8080` | HTTP/WS bind address |
| `AWAPI_ADMIN_TOKEN` | *(required)* | Bearer/header token for `/admin/*` endpoints |
| `AWAPI_DATA_DIR` | `./data` | Directory for `awapi.db` and `sessions/<id>/wa.db` |
| `AWAPI_LOG_LEVEL` | `info,awapi_server=debug` | `RUST_LOG` filter string |
| `AWAPI_MAX_MEDIA_BYTES` | `52428800` | Max media upload/download size in bytes (50 MiB) |
| `AWAPI_WS_BUFFER` | `512` | Per-session broadcast channel capacity for WS events |

## Authentication

- **Admin routes (`/admin/*`):** pass `Authorization: Bearer <AWAPI_ADMIN_TOKEN>` or `X-Admin-Token: <AWAPI_ADMIN_TOKEN>`.
- **Session routes (`/session/*`, `/chat/*`, `/media/*`, `/group/*`, `/user/*`, `/ws`):** pass `Authorization: Bearer <SESSION_TOKEN>` or `Token: <SESSION_TOKEN>` (also `?token=<SESSION_TOKEN>` for WebSocket clients that cannot set headers).

## API Overview (Initial Base)

- `GET /health` — liveness & version check
- `GET /docs` — Swagger UI
- `POST /admin/sessions` — create session + initial full-access token
- `GET /admin/sessions` — list sessions
- `DELETE /admin/sessions/{id}` — delete session
- `POST /admin/sessions/{id}/tokens` — issue a scoped token
- `GET /admin/sessions/{id}/tokens` — list tokens for a session
- `DELETE /admin/sessions/{id}/tokens/{token_id}` — revoke a token
- `GET /session/status` — current session state & token info
- `POST /session/connect` — start/connect WhatsApp engine
- `POST /session/disconnect` — disconnect WhatsApp engine
- `GET /session/qr` — get current QR code string (when pairing)
- `GET /ws` — WebSocket event stream
