# AGENT.md — awapi-server (v0.5.0)

## Роль проекта
`awapi-server` — это **не библиотека, а самостоятельный сервер** (multi-session WhatsApp API gateway на базе `axum` и `whatsapp-rust`), полностью отделённый от клиента (`awapi-client`).

## Архитектурные правила
1. **Только сервер, не библиотека:**
   - Не превращайте `awapi-server` в переиспользуемую библиотеку или SDK и не связывайте его напрямую с кодом клиентских приложений (`awapi-client`, боты и т.д.).
   - Единственная точка интеграции с внешним миром и клиентами — это **HTTP REST API** и **WebSocket** (`GET /ws`, `AwapiEvent` JSON).
2. **Зона ответственности сервера:**
   - Управление жизненным циклом WhatsApp-сессий, хранение состояния (`awapi.db`, unified compressed snapshots + `wa_session_state`), авторизация (`AWAPI_ADMIN_TOKEN`, scoped-токены), прокси, загрузка/скачивание/reupload медиа, доставка событий через WebSocket и Webhook.
   - Не добавляйте на сторону сервера прикладную логику ботов, парсинг/обработку чат-команд или клиентские SDK-обёртки.
3. **Модульная структура (`mod.rs`):**
   - Используйте классическую организацию поддиректорий на базе `mod.rs` и держите модули компактными (ориентир ~150–400 строк на файл):
     - `src/api/` — тонкий [`src/api/mod.rs`](src/api/mod.rs), [`health.rs`](src/api/health.rs), [`openapi.rs`](src/api/openapi.rs), [`ws.rs`](src/api/ws.rs), [`ui/`](src/api/ui/), [`tests.rs`](src/api/tests.rs), [`common/`](src/api/common/mod.rs) (`SessionGuard`, `IdempotencyCache`, `extract_idempotency_key`), доменные [`dto/`](src/api/dto/mod.rs) и [`handlers/`](src/api/handlers/mod.rs) (`admin/`, `session/`, `chat/`, `group/`, `user/`, `channel/`, `business/`, `community/`, `media.rs`, `profile.rs`, `status.rs`, `labels.rs`, `call.rs`).
     - `src/engine/` — [`session/`](src/engine/session/mod.rs), [`manager/`](src/engine/manager/mod.rs), [`backend/`](src/engine/backend/mod.rs) (`signal_store/`, `protocol_store/`), [`events/`](src/engine/events/mod.rs), `jid.rs`, `media.rs`, `net.rs`, `proxy.rs`, `ratelimit.rs`.
     - `src/store/` — [`traits.rs`](src/store/traits.rs), [`models/`](src/store/models/mod.rs), [`sqlite/`](src/store/sqlite/mod.rs) (включая `read_cache/`).
     - `src/webhook/` — [`mod.rs`](src/webhook/mod.rs), `worker.rs`, `outbox_poller.rs`, `tests.rs`.
   - В новых API-хендлерах используйте `SessionGuard` (`src/api/common/guards.rs`) для проверки scope/capability/rate-limit/JID-ACL и `extract_idempotency_key` (`src/api/common/idempotency.rs`), не дублируя шаблонную логику.
4. **Контракты и OpenAPI:**
   - Любые изменения в эндпоинтах, форматах запросов/ответов или событиях `AwapiEvent` должны быть отражены в OpenAPI-схеме (`utoipa` в `src/api/openapi.rs` + `#[utoipa::path]` в `src/api/handlers/**`) и учитывать совместимость с `awapi-client`.
   - Каждый доменный модуль в `src/api/handlers/` сам экспортирует `pub fn routes() -> Router<Arc<AppState>>` и подключается в `handlers::all_routes()`.

## Сборка и проверки
- Rust **1.95+** (Edition **2024**).
- Перед завершением изменений проверяйте:
  - `cargo check --all-targets`
  - `cargo test` (при нехватке виртуальной памяти на Windows при линковке `--test`: `$env:CARGO_INCREMENTAL='0'; cargo test -j 1`)
  - `cargo clippy --all-targets -- -D warnings`
