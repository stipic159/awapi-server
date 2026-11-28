# `awapi-server` — Детальная архитектура сервера

`awapi-server` — автономный мультисессионный WhatsApp API-шлюз на Rust поверх локального движка [`whatsapp-rust`](../../whatsapp-rust) (`0.7.0`, Rust edition `2024`, MSRV `1.95`). Проект полностью независим от `awapi-client` (отдельный `Cargo.toml`) и предназначен для запуска в Docker.

---

## 1. Стек и ключевые зависимости

- **HTTP / WebSocket:** `axum` (`ws`, `multipart`) + `tower-http` (`trace`, `cors`, `limit`)
- **Async runtime:** `tokio` (`rt-multi-thread`, `macros`, `sync`, `time`, `signal`, `net`)
- **WhatsApp-движок:**
  - `whatsapp-rust` (локальный path `../../whatsapp-rust`)
  - `whatsapp-rust-sqlite-storage` (`wa.db` на каждую сессию для Signal-ключей, prekeys, `lid_pn` и appstate)
  - `whatsapp-rust-tokio-transport` (`TokioWebSocketTransportFactory::with_dialer` для кастомных прокси-туннелей)
  - `whatsapp-rust-ureq-http-client` (`UreqHttpClient` с `ureq::Agent` для медиа-запросов через прокси)
  - `wacore`, `waproto` (типы `wa::Message`, `Event`, `JID`)
- **Прокси-туннели:** `tokio-socks` (SOCKS5) + HTTP `CONNECT` хендшейк поверх `tokio::net::TcpStream`
- **Control-plane БД:** `sqlx` (SQLite) за trait-абстракцией `SessionStore` (готово к `mongodb`)
- **OpenAPI / Swagger:** `utoipa` + `utoipa-swagger-ui` (`/docs`, `/openapi.json`)
- **Вебхуки и криптография:** `reqwest` (`rustls-tls`), `hmac`, `sha2`, `hex`

---

## 2. Структура проекта

```text
awapi-server/
├── Cargo.toml
├── Dockerfile                  # Multi-stage сборка с cargo-chef / кэшированием whatsapp-rust
├── docker-compose.yml          # Контекст сборки F:\project + volume /app/data
├── .dockerignore               # Исключение target/, .git/, .idea/, tests/ из контекста
└── src/
    ├── main.rs                 # Инициализация config, SessionStore, SessionManager, axum, graceful shutdown
    ├── config.rs               # ENV: AWAPI_ADDR, AWAPI_ADMIN_TOKEN, AWAPI_DATA_DIR, AWAPI_WS_BUFFER
    ├── error.rs                # AppError -> (StatusCode, Json<ApiErrorBody>)
    ├── auth.rs                 # Axum extractors: AdminAuth и SessionAuth
    ├── store/
    │   ├── mod.rs              # Trait SessionStore + TokenStore + ProxyPoolStore + WebhookQueueStore
    │   ├── sqlite.rs           # Реализация на sqlx::SqlitePool + SQLite миграции
    │   └── mongo.rs            # (Задел на будущее) Реализация на mongodb::Database
    ├── engine/
    │   ├── mod.rs              # SessionManager: реестр RwLock<HashMap<SessionId, Arc<SessionInstance>>>
    │   ├── instance.rs         # Жизненный цикл BotHandle, broadcast-канал, send-очередь
    │   ├── proxy.rs            # ProxyStreamDialer (HTTP CONNECT / SOCKS5) + ProxyPool + Ureq proxy
    │   ├── events.rs           # Распаковка Event::Messages(MessageBatch) и wa::Message -> AwapiEvent
    │   ├── jid.rs              # Нормализация @lid <-> @s.whatsapp.net через client.lid_pn / JID
    │   ├── ratelimit.rs        # Token-bucket rate limiter на уровне API-ключа и сессии
    │   └── media.rs            # Сериализация MediaHandle, upload/download, опциональный S3-экспорт
    ├── webhook/
    │   └── mod.rs              # Воркер доставки с ограниченным пулом, ретраями и HMAC-SHA256
    └── api/
        ├── mod.rs              # Сборка Router, Swagger UI (/docs), /openapi.json
        ├── dto.rs              # Строгий контракт Request/Response/AwapiEvent (utoipa::ToSchema)
        ├── admin.rs            # /admin/sessions/*, /admin/proxy-pool/*, /admin/sessions/{id}/tokens/*
        ├── session.rs          # /session/* (connect, disconnect, logout, status, qr, pair, s3, hmac)
        ├── chat.rs             # /chat/* (text, react, edit, delete, poll, location, contact, markread)
        ├── media.rs            # /media/* (send, download)
        ├── group.rs            # /group/* (create, list, info, invite, participants, settings)
        ├── user.rs             # /user/* (check, info, avatar, block/unblock, privacy, presence)
        ├── call.rs             # /call/reject
        └── ws.rs               # GET /ws (heartbeat Ping/Pong, фильтрация по allowed_jids, lag handling)
```

---

## 3. Интеграция с `whatsapp-rust` и реальные подводные камни

### 3.1. Жизненный цикл сессии (`SessionInstance`)
В `whatsapp-rust` подключение строится через `Bot::builder()`:
- `.with_backend(SqliteStore::new(&wa_db_path).await?)`
- `.with_transport_factory(transport_factory)`
- `.with_http_client(http_client)`
- `.with_runtime(TokioRuntime)`
- `.on_event(...)` -> отправляет сырые `whatsapp_rust::types::events::Event` в неблокирующий обработчик.

`bot.spawn()` возвращает `BotHandle`, у которого есть `handle.client() -> Arc<Client>` и `handle.abort()`.
**Проблема:**
- `on_event` вызывается внутри event-loop `whatsapp-rust`. Нельзя делать в нём долгие сетевые вызовы (например, HTTP-вебхук или блокирующий SQL), иначе остановится чтение сокета WhatsApp и протухнет keepalive.
- **Решение:** `on_event` выполняет только быструю конвертацию `Event -> Vec<AwapiEvent>` и рассылает через:
  1. `tokio::sync::broadcast::Sender<AwapiEvent>` (для WebSocket-клиентов),
  2. `tokio::sync::mpsc::Sender<WebhookJob>` (в фоновую очередь вебхуков, при `try_send` — без блокировки event-loop).

### 3.2. Прокси на каждую сессию (`engine/proxy.rs`)
В WhatsApp-шлюзе трафик идёт по **двум** независимым каналам, и оба должны идти через прокси сессии:
1. **Основной Noise/WebSocket-туннель:** `TokioWebSocketTransportFactory` не принимает `proxy_url` строкой, но имеет `TokioWebSocketTransportFactory::with_dialer(Arc<dyn StreamDialer>)`. Реализуем `ProxyStreamDialer`:
   - `socks5://[user:pass@]host:port` → `tokio_socks::tcp::Socks5Stream::connect_with_password(...)`
   - `http://[user:pass@]host:port` → `TcpStream::connect` + ручной `CONNECT target:443 HTTP/1.1` (с `Proxy-Authorization: Basic ...`).
   - Возвращаем `BoxedStream` (`DialStream`), поверх которого `whatsapp-rust-tokio-transport` сам делает TLS и WebSocket upgrade.
2. **Медиа CDN (upload/download):** `UreqHttpClient` внутри использует `ureq::Agent`. Для сессии с `proxy_url` собираем кастомный `ureq::Agent` с `ureq::Proxy::new(proxy_url)` и передаём его в `UreqHttpClient`.

### 3.3. Распаковка `Event::Messages(MessageBatch)` и `wa::Message`
В `whatsapp-rust` (`wacore/src/types/events.rs`) нет плоского `Event::Message`:
- Приходит `Event::Messages(MessageBatch)`, где внутри список сообщений и поле **`batch.origin`** (различает live-сообщения и `offline` backlog при реконнекте).
- Также приходят `Event::OfflineSyncPreview`, `Event::OfflineSyncCompleted`, `Event::OfflineSyncInterrupted`.
- **Фильтрация истории на старте:** вместо ненадёжного сравнения системных часов используется именно `batch.origin` / флаг `offline_sync_completed` на `SessionInstance`. Если `ignore_offline_on_start = true`, батчи из offline-дренажа не уходят в `AwapiEvent` (но всё равно корректно обрабатываются внутри `whatsapp-rust` для Signal-состояния).
- **Обёртки `wa::Message`:** входящее сообщение может быть завёрнуто в `ephemeral_message`, `view_once_message`, `view_once_message_v2`, `edited_message`, `document_with_caption_message`. В `engine/events.rs` пишется рекурсивный unwrap до полезного контента:
  - `conversation` / `extended_text_message` (текст, `context_info.stanza_id` как `reply_to_id`, `mentioned_jid`) → `AwapiEvent::Message`
  - `reaction_message` (`key.id`, `text` — если пустой, значит реакция снята) → `AwapiEvent::Reaction`
  - `protocol_message`:
    - `type == REVOKE` → `AwapiEvent::MessageDeleted`
    - `type == MESSAGE_EDIT` → `AwapiEvent::MessageEdited`
  - `image_message` / `video_message` / `audio_message` (`ptt == true` для голосовых) / `document_message` / `sticker_message` → `AwapiEvent::Message` с заполненным `MediaMeta`.

### 3.4. Проблема `@lid` и `@s.whatsapp.net` (`engine/jid.rs`)
WhatsApp Multi-Device массово использует LID (`123456789@lid`) вместо номера телефона (`79991234567@s.whatsapp.net`) в `chat_jid` и `sender_jid`.
- В каждом входящем `IncomingMessage` и `ReactionEvent` отдаём:
  - `chat_jid` (как пришёл от WhatsApp — нужен для `reply` и `react` в тот же чат)
  - `sender_jid` (оригинальный JID отправителя)
  - `sender_pn` (`Option<String>` — номер телефона, разрешённый через `lid_pn` кэш `whatsapp-rust`, если известен)
- При отправке (`POST /chat/send/text`) принимаем как `79991234567`, так и `79991234567@s.whatsapp.net` или `12345@lid` / `12345@g.us`.

### 3.5. Медиа: `MediaHandle` без утечек памяти (`engine/media.rs`)
Чтобы не держать скачанные байты всех входящих картинок/видео в RAM и не гонять base64 через WebSocket:
- Сервер упаковывает метаданные, нужные для `client.download(...)` (`direct_path`, `media_key`, `file_sha256`, `file_enc_sha256`, `file_length`, `media_type`), в компактный сериализованный `media_handle` (JSON/base64url, опционально подписанный HMAC, чтобы клиент не мог подделать путь).
- В WS/Webhook уходит только `MediaMeta` (`kind`, `mimetype`, `filename`, `size`, `caption`, `is_voice_note`, `media_handle`).
- Когда клиент вызывает `POST /media/download` с `media_handle`, сервер валидирует его, вызывает `client.download(...)` и стримит байты в HTTP-ответ с ограничением по размеру (`AWAPI_MAX_MEDIA_BYTES`, по умолчанию например 64 MiB).
- При отправке `POST /media/send` поддерживаются:
  1. `multipart/form-data` (поля `meta` JSON + `file` binary),
  2. JSON с `base64` или `url` (сервер скачивает по HTTP с таймаутом и лимитом размера),
  3. Вызов `client.upload(bytes, media_type)` -> сборка `wa::Message` (`ImageMessage`, `VideoMessage`, `AudioMessage` с `ptt: true/false`, `DocumentMessage`, `StickerMessage`).

### 3.6. Scoped Tokens: гранулярные права и доступ к сессии (`auth.rs` + `engine/ratelimit.rs`)
В отличие от `wuzapi` (где один мастер-токен даёт полный доступ), на одну WhatsApp-сессию в `awapi-server` можно выпустить **множество независимых API-ключей** (`SessionTokenRecord`), хранящихся в виде SHA-256 хэшей:
- **`scopes: Vec<Scope>`:** `session:read`, `session:manage`, `messages:read`, `messages:send`, `media:read`, `media:send`, `groups:read`, `groups:manage`, `contacts:read`, `contacts:manage`, `calls:manage`, `*`.
- **`allowed_jids: Option<Vec<String>>` и `denied_jids: Vec<String>`:** белый/чёрный список чатов и групп. Бот с таким ключом физически не сможет отправить сообщение в чужой чат и не получит оттуда события в `/ws`.
- **`rate_limit_per_min: Option<u32>`:** персональный token-bucket лимитер на ключ (защита от циклов и бана).
- **`expires_at` / `revoked_at`:** срок жизни и мгновенный отзыв ключа без перезапуска WhatsApp-сессии.

---

## 4. Обратное давление (Backpressure), WebSocket и Вебхуки

1. **WebSocket (`/ws`):**
   - У каждой `SessionInstance` есть `broadcast::Sender<AwapiEvent>` (буфер например 1024 события).
   - Если медленный клиент не успевает читать и получает `RecvError::Lagged(skipped)`, сервер отправляет служебное событие `AwapiEvent::Lagged { skipped }` (или закрывает сокет с кодом `1008`, чтобы клиент переподключился).
   - Сервер шлёт WebSocket `Ping` каждые 20с и закрывает мёртвое соединение при отсутствии `Pong`.
2. **Очередь вебхуков (`webhook/mod.rs`):**
   - Нельзя делать `tokio::spawn` на каждый запрос без ограничений.
   - Ограниченный `mpsc::channel` + воркеры (например, 4-8 воркеров) с `reqwest::Client` (таймаут 10с), экспоненциальными ретраями (1с, 5с, 30с, 2м) и заголовками `X-Awapi-Event`, `X-Awapi-Session`, `X-Awapi-Signature: sha256=<hmac>`.
   - При перезапуске сервера критичные или незавершённые вебхуки можно персистить в таблицу `webhook_outbox` в `SessionStore`.
3. **Анти-бан / очередь отправки (по желанию на сессию):**
   - Сериализация исходящих отправок через `tokio::sync::Semaphore` / rate-limiter на сессию, чтобы при массовой рассылке бота не словить мгновенный бан или рассинхрон Signal-ключей.

---

## 5. Control-Plane БД (`SessionStore`) и путь к MongoDB

Разделяем **два слоя данных**:
1. **Crypto/Protocol Store** (`whatsapp-rust-sqlite-storage`): полностью управляется `whatsapp-rust` в `/app/data/sessions/<session_id>/wa.db`.
2. **Control-Plane Store** (`SessionStore` trait): управляется `awapi-server` (в `/app/data/awapi.db` на SQLite сейчас, и в коллекции `sessions` на MongoDB в будущем).

Чтобы миграция на `mongodb` не требовала переписывания бизнес-логики:
- В `SessionStore` **запрещены** SQL-специфичные типы (`sqlx::Error`, `Row`, raw SQL). Используются только нейтральные структуры `SessionRecord`, `SessionPatch` и `StoreError` (`NotFound`, `AlreadyExists`, `Backend(anyhow::Error)`).
- В SQLite создаются уникальные индексы на `id` и `token` (в MongoDB — аналогичные `unique: true` индексы).

---

## 6. Синхронизация контракта с `awapi-client`

Так как `awapi-server` и `awapi-client` — раздельные Cargo-проекты без общего workspace:
- Источником истины выступает схема `api/dto.rs` в `awapi-server` (размеченная `utoipa::ToSchema`), которая генерирует `/openapi.json`.
- Все события `AwapiEvent` версионируются полем `type` (`#[serde(tag = "type", rename_all = "snake_case")]`) без ломающих изменений существующих полей.
- Для проверки совместимости используются golden JSON-фикстуры (одинаковые входные/выходные JSON-файлы в тестах сериализации `awapi-server` и десериализации `awapi-client`).

---

## 7. Docker и сборка с локальным `whatsapp-rust`

Поскольку `whatsapp-rust` находится локально в `F:\project\whatsapp-rust` и содержит 20+ крейтов workspace + кодогенерацию `waproto`:
- **Контекст сборки (`docker-compose.yml`):** `context: ..` (корень `F:\project`), `dockerfile: awapi/awapi-server/Dockerfile`.
- **`.dockerignore` в корне контекста:** жёстко отсекает `**/target`, `**/.git`, `**/.idea`, `whatsapp-rust/tests`, `whatsapp-rust/tools/oracle-*` (кроме нужных для сборки workspace).
- **Кэширование слоёв:** `Dockerfile` использует `cargo-chef` (или двухшаговую сборку с фиктивным `src/main.rs`) на базе `rust:1.95-slim-bookworm` → финальный образ `debian:bookworm-slim` с `ca-certificates` и `tini`.
- **Том данных:** `/app/data` монтируется как named volume, чтобы при пересборке образа не терялись `awapi.db` и `wa.db` всех сессий.

---

## 8. Карта эндпоинтов (паритет с `wuzapi` + Scoped Tokens)

- **Admin (`/admin/*`, `AdminAuth`):**
  - `POST/GET/PATCH/DELETE /admin/sessions` — управление инстансами
  - `POST/GET/DELETE /admin/sessions/{id}/tokens` — выпуск и отзыв scoped-токенов
  - `GET/POST/DELETE /admin/proxy-pool` — пул прокси с проверкой живости
- **Session (`/session/*`):** `connect`, `disconnect`, `logout`, `status`, `qr`, `pair`, `tokens/me`, `s3/config`, `webhook`, `proxy`
- **Chat (`/chat/*`):** `send/text`, `send/poll`, `poll/vote`, `send/location`, `send/contact`, `react`, `edit`, `delete`, `markread`, `presence`
- **Media (`/media/*`):** `send` (`multipart`/`base64`/`url`), `download` (по `media_handle`), опциональная выгрузка в S3/MinIO
- **Groups, Users & Calls (`/group/*`, `/user/*`, `/call/*`):** `group/create`, `group/list`, `group/{jid}`, `group/{jid}/invitelink`, `group/{jid}/participants`, `group/{jid}/settings`, `user/check`, `user/info`, `user/{jid}/avatar`, `user/contacts`, `user/block`, `user/unblock`, `user/blocklist`, `user/privacy`, `call/reject`
- **Events:** `GET /ws` (с фильтрацией по `scopes` и `allowed_jids` токена) + HTTP Webhook с HMAC-SHA256.
