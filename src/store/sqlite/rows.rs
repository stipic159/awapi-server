use diesel::prelude::*;
use diesel::sql_types::{BigInt, Binary, Integer, Nullable, Text};

use super::parse_rfc3339;
use crate::store::{
    CachedChatRecord, CachedLabelRecord, CachedMessageRecord, ProxyRecord, S3Config, Scope,
    SessionRecord, SessionSettings, SessionTokenRecord, StoreError, WebhookOutboxRecord,
};

#[derive(QueryableByName)]
pub(super) struct SessionRow {
    #[diesel(sql_type = Text)]
    pub(super) id: String,
    #[diesel(sql_type = Text)]
    pub(super) name: String,
    #[diesel(sql_type = Nullable<Text>)]
    pub(super) phone_jid: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    pub(super) proxy_url: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    pub(super) webhook_url: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    pub(super) webhook_secret: Option<String>,
    #[diesel(sql_type = Text)]
    pub(super) webhook_events_json: String,
    #[diesel(sql_type = Text)]
    pub(super) webhook_headers_json: String,
    #[diesel(sql_type = BigInt)]
    pub(super) emit_offline_history: i64,
    #[diesel(sql_type = BigInt)]
    pub(super) ignore_from_me: i64,
    #[diesel(sql_type = BigInt)]
    pub(super) auto_connect: i64,
    #[diesel(sql_type = Nullable<Text>)]
    pub(super) settings_json: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    pub(super) s3_config_json: Option<String>,
    #[diesel(sql_type = Text)]
    pub(super) created_at: String,
    #[diesel(sql_type = Text)]
    pub(super) updated_at: String,
}

impl TryFrom<SessionRow> for SessionRecord {
    type Error = StoreError;

    fn try_from(row: SessionRow) -> Result<Self, Self::Error> {
        let webhook_events: Vec<String> = serde_json::from_str(&row.webhook_events_json)
            .map_err(|e| StoreError::Backend(e.to_string()))?;
        let webhook_headers: std::collections::HashMap<String, String> =
            serde_json::from_str(&row.webhook_headers_json)
                .map_err(|e| StoreError::Backend(e.to_string()))?;
        let s3_config: Option<S3Config> = row
            .s3_config_json
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|e| StoreError::Backend(e.to_string()))?;
        let settings: SessionSettings = match row.settings_json.as_deref() {
            Some(raw) => {
                serde_json::from_str(raw).map_err(|e| StoreError::Backend(e.to_string()))?
            }
            None => SessionSettings {
                emit_offline_history: row.emit_offline_history != 0,
                ignore_from_me: row.ignore_from_me != 0,
                auto_connect: row.auto_connect != 0,
                ..SessionSettings::default()
            },
        };
        Ok(Self {
            id: row.id,
            name: row.name,
            phone_jid: row.phone_jid,
            proxy_url: row.proxy_url,
            webhook_url: row.webhook_url,
            webhook_secret: row.webhook_secret,
            webhook_events,
            webhook_headers,
            settings,
            s3_config,
            created_at: parse_rfc3339(&row.created_at)?,
            updated_at: parse_rfc3339(&row.updated_at)?,
        })
    }
}

#[derive(QueryableByName)]
pub(super) struct TokenRow {
    #[diesel(sql_type = Text)]
    pub(super) id: String,
    #[diesel(sql_type = Text)]
    pub(super) session_id: String,
    #[diesel(sql_type = Text)]
    pub(super) name: String,
    #[diesel(sql_type = Text)]
    pub(super) token_hash: String,
    #[diesel(sql_type = Text)]
    pub(super) token_prefix: String,
    #[diesel(sql_type = Text)]
    pub(super) scopes_json: String,
    #[diesel(sql_type = Nullable<Text>)]
    pub(super) allowed_jids_json: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    pub(super) denied_jids_json: Option<String>,
    #[diesel(sql_type = Nullable<BigInt>)]
    pub(super) rate_limit_per_min: Option<i64>,
    #[diesel(sql_type = Nullable<Text>)]
    pub(super) expires_at: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    pub(super) revoked_at: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    pub(super) last_used_at: Option<String>,
    #[diesel(sql_type = Text)]
    pub(super) created_at: String,
}

impl TryFrom<TokenRow> for SessionTokenRecord {
    type Error = StoreError;

    fn try_from(row: TokenRow) -> Result<Self, Self::Error> {
        let scopes: Vec<Scope> = serde_json::from_str(&row.scopes_json)
            .map_err(|e| StoreError::Backend(e.to_string()))?;
        let allowed_jids = row
            .allowed_jids_json
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|e| StoreError::Backend(e.to_string()))?;
        let denied_jids = row
            .denied_jids_json
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|e| StoreError::Backend(e.to_string()))?;

        Ok(Self {
            id: row.id,
            session_id: row.session_id,
            name: row.name,
            token_hash: row.token_hash,
            token_prefix: row.token_prefix,
            scopes,
            allowed_jids,
            denied_jids,
            rate_limit_per_min: row.rate_limit_per_min.map(|v| v as u32),
            expires_at: row.expires_at.as_deref().map(parse_rfc3339).transpose()?,
            revoked_at: row.revoked_at.as_deref().map(parse_rfc3339).transpose()?,
            last_used_at: row.last_used_at.as_deref().map(parse_rfc3339).transpose()?,
            created_at: parse_rfc3339(&row.created_at)?,
        })
    }
}

#[derive(QueryableByName)]
pub(super) struct ProxyRow {
    #[diesel(sql_type = Text)]
    pub(super) id: String,
    #[diesel(sql_type = Text)]
    pub(super) url: String,
    #[diesel(sql_type = Nullable<Text>)]
    pub(super) label: Option<String>,
    #[diesel(sql_type = BigInt)]
    pub(super) enabled: i64,
    #[diesel(sql_type = Nullable<BigInt>)]
    pub(super) healthy: Option<i64>,
    #[diesel(sql_type = Nullable<Text>)]
    pub(super) last_checked_at: Option<String>,
    #[diesel(sql_type = Text)]
    pub(super) created_at: String,
}

impl TryFrom<ProxyRow> for ProxyRecord {
    type Error = StoreError;

    fn try_from(row: ProxyRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id,
            url: row.url,
            label: row.label,
            enabled: row.enabled != 0,
            healthy: row.healthy.map(|v| v != 0),
            last_checked_at: row
                .last_checked_at
                .as_deref()
                .map(parse_rfc3339)
                .transpose()?,
            created_at: parse_rfc3339(&row.created_at)?,
        })
    }
}

#[derive(QueryableByName)]
pub(super) struct OutboxRow {
    #[diesel(sql_type = Text)]
    pub(super) id: String,
    #[diesel(sql_type = Text)]
    pub(super) session_id: String,
    #[diesel(sql_type = Text)]
    pub(super) url: String,
    #[diesel(sql_type = Nullable<Text>)]
    pub(super) secret: Option<String>,
    #[diesel(sql_type = Text)]
    pub(super) event_type: String,
    #[diesel(sql_type = Text)]
    pub(super) payload_json: String,
    #[diesel(sql_type = BigInt)]
    pub(super) attempts: i64,
    #[diesel(sql_type = Text)]
    pub(super) next_retry_at: String,
    #[diesel(sql_type = Text)]
    pub(super) created_at: String,
}

impl TryFrom<OutboxRow> for WebhookOutboxRecord {
    type Error = StoreError;

    fn try_from(row: OutboxRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id,
            session_id: row.session_id,
            url: row.url,
            secret: row.secret,
            event_type: row.event_type,
            payload_json: row.payload_json,
            attempts: row.attempts.max(0) as u32,
            next_retry_at: parse_rfc3339(&row.next_retry_at)?,
            created_at: parse_rfc3339(&row.created_at)?,
        })
    }
}

#[derive(QueryableByName)]
pub(super) struct CachedChatRow {
    #[diesel(sql_type = Text)]
    pub(super) session_id: String,
    #[diesel(sql_type = Text)]
    pub(super) chat_jid: String,
    #[diesel(sql_type = Nullable<Text>)]
    pub(super) name: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    pub(super) last_message_id: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    pub(super) last_message_preview: Option<String>,
    #[diesel(sql_type = Nullable<BigInt>)]
    pub(super) last_message_ts: Option<i64>,
    #[diesel(sql_type = BigInt)]
    pub(super) unread_count: i64,
    #[diesel(sql_type = BigInt)]
    pub(super) archived: i64,
    #[diesel(sql_type = BigInt)]
    pub(super) pinned: i64,
    #[diesel(sql_type = Nullable<BigInt>)]
    pub(super) muted_until: Option<i64>,
    #[diesel(sql_type = Text)]
    pub(super) updated_at: String,
}

impl TryFrom<CachedChatRow> for CachedChatRecord {
    type Error = StoreError;

    fn try_from(r: CachedChatRow) -> Result<Self, Self::Error> {
        Ok(Self {
            session_id: r.session_id,
            chat_jid: r.chat_jid,
            name: r.name,
            last_message_id: r.last_message_id,
            last_message_preview: r.last_message_preview,
            last_message_ts: r.last_message_ts,
            unread_count: r.unread_count,
            archived: r.archived != 0,
            pinned: r.pinned != 0,
            muted_until: r.muted_until,
            updated_at: parse_rfc3339(&r.updated_at)?,
        })
    }
}

#[derive(QueryableByName)]
pub(super) struct CachedMessageRow {
    #[diesel(sql_type = Text)]
    pub(super) session_id: String,
    #[diesel(sql_type = Text)]
    pub(super) chat_jid: String,
    #[diesel(sql_type = Text)]
    pub(super) message_id: String,
    #[diesel(sql_type = Nullable<Text>)]
    pub(super) sender_jid: Option<String>,
    #[diesel(sql_type = BigInt)]
    pub(super) from_me: i64,
    #[diesel(sql_type = BigInt)]
    pub(super) timestamp: i64,
    #[diesel(sql_type = Text)]
    pub(super) kind: String,
    #[diesel(sql_type = Nullable<Text>)]
    pub(super) text: Option<String>,
    #[diesel(sql_type = Text)]
    pub(super) payload_json: String,
    #[diesel(sql_type = Nullable<Binary>)]
    pub(super) raw_proto: Option<Vec<u8>>,
}

impl From<CachedMessageRow> for CachedMessageRecord {
    fn from(r: CachedMessageRow) -> Self {
        Self {
            session_id: r.session_id,
            chat_jid: r.chat_jid,
            message_id: r.message_id,
            sender_jid: r.sender_jid,
            from_me: r.from_me != 0,
            timestamp: r.timestamp,
            kind: r.kind,
            text: r.text,
            payload_json: r.payload_json,
            raw_proto: r.raw_proto,
        }
    }
}

#[derive(QueryableByName)]
pub(super) struct CachedLabelRow {
    #[diesel(sql_type = Text)]
    pub(super) session_id: String,
    #[diesel(sql_type = Text)]
    pub(super) label_id: String,
    #[diesel(sql_type = Text)]
    pub(super) name: String,
    #[diesel(sql_type = Integer)]
    pub(super) color: i32,
    #[diesel(sql_type = Text)]
    pub(super) updated_at: String,
}

impl TryFrom<CachedLabelRow> for CachedLabelRecord {
    type Error = StoreError;

    fn try_from(r: CachedLabelRow) -> Result<Self, Self::Error> {
        Ok(Self {
            session_id: r.session_id,
            label_id: r.label_id,
            name: r.name,
            color: r.color,
            updated_at: parse_rfc3339(&r.updated_at)?,
        })
    }
}
