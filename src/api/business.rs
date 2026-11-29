use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::Utc;
use whatsapp_rust::SendRequest;
use whatsapp_rust::features::{
    BusinessHourMode, BusinessHoursConfig, BusinessHoursUpdate, BusinessProfileUpdate,
    CatalogOptions, CollectionOptions, CoverPhotoUpload, DayOfWeek, Product, ProductImage,
};
use whatsapp_rust::waproto::whatsapp as wa;

use crate::api::dto::{
    BusinessCatalogQuery, BusinessCatalogResponse, BusinessCollectionDto,
    BusinessCollectionsQuery, BusinessCollectionsResponse, BusinessOrderItemDto,
    BusinessOrderQuery, BusinessOrderResponse, BusinessPriceDto, BusinessProductDto,
    BusinessProductImageDto, MessageSentResponse, OkResponse, SendCatalogMessageRequest,
    SendProductMessageRequest, SetBusinessCoverPhotoRequest, SetQuickReplyRequest,
    UpdateBusinessProfileRequest,
};
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;

fn map_image(img: ProductImage) -> BusinessProductImageDto {
    BusinessProductImageDto {
        id: img.id,
        request_image_url: img.request_image_url,
        original_image_url: img.original_image_url,
    }
}

fn map_product(p: Product) -> BusinessProductDto {
    BusinessProductDto {
        id: p.id,
        retailer_id: p.retailer_id,
        name: p.name,
        description: p.description,
        url: p.url,
        price: p.price.map(|pr| BusinessPriceDto {
            amount_1000: pr.amount_1000,
            currency: pr.currency,
        }),
        is_hidden: p.is_hidden,
        availability: p.availability.map(|a| format!("{a:?}")),
        review_status: p.review_status,
        max_available: p.max_available,
        images: p.images.into_iter().map(map_image).collect(),
    }
}

fn parse_day_of_week(raw: &str) -> Result<DayOfWeek, ApiError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "sun" | "sunday" => Ok(DayOfWeek::Sunday),
        "mon" | "monday" => Ok(DayOfWeek::Monday),
        "tue" | "tuesday" => Ok(DayOfWeek::Tuesday),
        "wed" | "wednesday" => Ok(DayOfWeek::Wednesday),
        "thu" | "thursday" => Ok(DayOfWeek::Thursday),
        "fri" | "friday" => Ok(DayOfWeek::Friday),
        "sat" | "saturday" => Ok(DayOfWeek::Saturday),
        _ => Err(ApiError::BadRequest(format!("invalid day_of_week: {raw}"))),
    }
}

fn parse_hour_mode(raw: &str) -> Result<BusinessHourMode, ApiError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "open_24h" => Ok(BusinessHourMode::Open24H),
        "specific_hours" => Ok(BusinessHourMode::SpecificHours),
        "appointment_only" => Ok(BusinessHourMode::AppointmentOnly),
        _ => Err(ApiError::BadRequest(format!(
            "invalid business hour mode: {raw}"
        ))),
    }
}

async fn resolve_business_jid(
    client: &whatsapp_rust::Client,
    raw: Option<&str>,
) -> Result<whatsapp_rust::Jid, ApiError> {
    match raw {
        Some(j) => parse_target_jid(j),
        None => client
            .pn()
            .ok_or_else(|| ApiError::Conflict("session is not logged in".into())),
    }
}

/// Fetch a page of products from a WhatsApp Business catalog.
///
/// Requires the `business:read` scope. If `jid` is omitted, defaults to the session's own account.
/// Supports `limit` (default `10`), `after` cursor, `image_width`, `image_height` (default `100`),
/// and `allow_shop_source` query parameters. Returns `BusinessCatalogResponse`.
///
/// # Example
///
/// ```http
/// GET /business/catalog?jid=15551234567@s.whatsapp.net&limit=10
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/business/catalog",
    params(
        ("jid" = Option<String>, Query, description = "Business JID or phone; defaults to own account"),
        ("limit" = Option<u32>, Query, description = "Products per page"),
        ("after" = Option<String>, Query, description = "Pagination cursor"),
        ("image_width" = Option<u32>, Query, description = "Thumbnail width"),
        ("image_height" = Option<u32>, Query, description = "Thumbnail height"),
        ("allow_shop_source" = Option<bool>, Query, description = "Allow shop source")
    ),
    responses((status = 200, description = "Business catalog page", body = BusinessCatalogResponse)),
    security(("session_bearer" = []))
)]
pub async fn get_catalog(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Query(q): Query<BusinessCatalogQuery>,
) -> Result<Json<BusinessCatalogResponse>, ApiError> {
    auth.require_scope(Scope::BusinessRead)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let jid = resolve_business_jid(&client, q.jid.as_deref()).await?;

    let mut opts = CatalogOptions::default()
        .with_limit(q.limit)
        .with_image_dimensions(q.image_width, q.image_height);
    if let Some(after) = q.after {
        opts = opts.with_after(after);
    }
    if let Some(allow) = q.allow_shop_source {
        opts = opts.with_allow_shop_source(allow);
    }

    let catalog = client
        .business()
        .get_catalog(&jid, &opts)
        .await
        .map_err(|e| ApiError::Internal(format!("get_catalog failed: {e}")))?;

    Ok(Json(BusinessCatalogResponse {
        products: catalog.products.into_iter().map(map_product).collect(),
        after_cursor: catalog.after_cursor,
        before_cursor: catalog.before_cursor,
    }))
}

/// Fetch a page of product collections from a WhatsApp Business account.
///
/// Requires the `business:read` scope. If `jid` is omitted, defaults to the session's own account.
/// Supports `collection_limit` (default `20`), `item_limit` (default `10`), `after` cursor,
/// `image_width`, and `image_height` (default `100`). Returns `BusinessCollectionsResponse`.
///
/// # Example
///
/// ```http
/// GET /business/collections?jid=15551234567@s.whatsapp.net&collection_limit=20&item_limit=10
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/business/collections",
    params(
        ("jid" = Option<String>, Query, description = "Business JID or phone; defaults to own account"),
        ("collection_limit" = Option<u32>, Query, description = "Collections per page"),
        ("item_limit" = Option<u32>, Query, description = "Items per collection"),
        ("after" = Option<String>, Query, description = "Pagination cursor"),
        ("image_width" = Option<u32>, Query, description = "Thumbnail width"),
        ("image_height" = Option<u32>, Query, description = "Thumbnail height")
    ),
    responses((status = 200, description = "Business collections page", body = BusinessCollectionsResponse)),
    security(("session_bearer" = []))
)]
pub async fn get_collections(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Query(q): Query<BusinessCollectionsQuery>,
) -> Result<Json<BusinessCollectionsResponse>, ApiError> {
    auth.require_scope(Scope::BusinessRead)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let jid = resolve_business_jid(&client, q.jid.as_deref()).await?;

    let mut opts = CollectionOptions::default()
        .with_collection_limit(q.collection_limit)
        .with_item_limit(q.item_limit)
        .with_image_dimensions(q.image_width, q.image_height);
    if let Some(after) = q.after {
        opts = opts.with_after(after);
    }

    let collections = client
        .business()
        .get_collections(&jid, &opts)
        .await
        .map_err(|e| ApiError::Internal(format!("get_collections failed: {e}")))?;

    Ok(Json(BusinessCollectionsResponse {
        collections: collections
            .collections
            .into_iter()
            .map(|c| BusinessCollectionDto {
                id: c.id,
                name: c.name,
                review_status: c.review_status,
                products: c.products.into_iter().map(map_product).collect(),
            })
            .collect(),
        after_cursor: collections.after_cursor,
    }))
}

/// Fetch details of a WhatsApp Business order by order ID and token.
///
/// Requires the `business:read` scope. `token` is required; `jid` defaults to the session's own
/// account if omitted. Returns `BusinessOrderResponse`.
///
/// # Example
///
/// ```http
/// GET /business/orders/ORD123456?token=order_token_here&jid=15551234567@s.whatsapp.net
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/business/orders/{order_id}",
    params(
        ("order_id" = String, Path, description = "WhatsApp order ID"),
        ("jid" = Option<String>, Query, description = "Business JID; defaults to own account"),
        ("token" = String, Query, description = "Order token from order message")
    ),
    responses((status = 200, description = "Order details", body = BusinessOrderResponse)),
    security(("session_bearer" = []))
)]
pub async fn get_order(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(order_id): Path<String>,
    Query(q): Query<BusinessOrderQuery>,
) -> Result<Json<BusinessOrderResponse>, ApiError> {
    auth.require_scope(Scope::BusinessRead)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let jid = resolve_business_jid(&client, q.jid.as_deref()).await?;

    let order = client
        .business()
        .get_order(&jid, &order_id, &q.token)
        .await
        .map_err(|e| ApiError::Internal(format!("get_order failed: {e}")))?;

    Ok(Json(BusinessOrderResponse {
        order_id,
        creation_timestamp: order.creation_timestamp,
        products: order
            .products
            .into_iter()
            .map(|p| BusinessOrderItemDto {
                id: p.id,
                name: p.name,
                price: p.price.map(|pr| BusinessPriceDto {
                    amount_1000: pr.amount_1000,
                    currency: pr.currency,
                }),
                quantity: p.quantity,
                images: p.images.into_iter().map(map_image).collect(),
            })
            .collect(),
    }))
}

/// Update the session's WhatsApp Business profile details and operating hours.
///
/// Requires the `business:manage` scope and the `allow_business_manage` session capability.
/// All fields in `UpdateBusinessProfileRequest` are optional. Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// PATCH /business/profile
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "description": "Artisan coffee roasters",
///   "email": "hello@example.com",
///   "websites": ["https://example.com"],
///   "business_hours": {
///     "timezone": "America/New_York",
///     "config": [
///       {
///         "day_of_week": "mon",
///         "mode": "specific_hours",
///         "open_time": 540,
///         "close_time": 1080
///       }
///     ]
///   }
/// }
/// ```
#[utoipa::path(
    patch,
    path = "/business/profile",
    request_body = UpdateBusinessProfileRequest,
    responses((status = 200, description = "Business profile updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn update_business_profile(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<UpdateBusinessProfileRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::BusinessManage)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_business_manage,
            "allow_business_manage",
        )
        .await?;
    let client = state.manager.client(&auth.token.session_id).await?;

    let business_hours = match req.business_hours {
        Some(bh) => {
            let mut config = Vec::with_capacity(bh.config.len());
            for item in bh.config {
                let day = parse_day_of_week(&item.day_of_week)?;
                let mode = parse_hour_mode(&item.mode)?;
                let mut cfg = BusinessHoursConfig::new(day, mode);
                cfg.open_time = item.open_time;
                cfg.close_time = item.close_time;
                config.push(cfg);
            }
            Some(BusinessHoursUpdate {
                timezone: bh.timezone,
                note: bh.note,
                config,
            })
        }
        None => None,
    };

    let update = BusinessProfileUpdate {
        address: req.address,
        latitude: req.latitude,
        longitude: req.longitude,
        description: req.description,
        email: req.email,
        websites: req.websites,
        categories: req.categories,
        business_hours,
    };

    client
        .business()
        .update_profile(&update)
        .await
        .map_err(|e| ApiError::BadRequest(format!("update_business_profile failed: {e}")))?;

    Ok(Json(OkResponse { ok: true }))
}

/// Set the cover photo on the session's WhatsApp Business profile.
///
/// Requires the `business:manage` scope and the `allow_business_manage` session capability.
/// Accepts the uploaded cover photo `id`, `token`, and `timestamp`. Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// PUT /business/profile/cover
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "id": "123456789012345",
///   "token": "cover_upload_token",
///   "timestamp": 1730000000
/// }
/// ```
#[utoipa::path(
    put,
    path = "/business/profile/cover",
    request_body = SetBusinessCoverPhotoRequest,
    responses((status = 200, description = "Cover photo set", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn set_cover_photo(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SetBusinessCoverPhotoRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::BusinessManage)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_business_manage,
            "allow_business_manage",
        )
        .await?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let upload = CoverPhotoUpload {
        id: req.id,
        token: req.token,
        timestamp: req.timestamp,
    };
    client
        .business()
        .set_cover_photo(upload)
        .await
        .map_err(|e| ApiError::Internal(format!("set_cover_photo failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Remove a cover photo from the session's WhatsApp Business profile.
///
/// Requires the `business:manage` scope and the `allow_business_manage` session capability.
/// Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// DELETE /business/profile/cover/123456789012345
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    delete,
    path = "/business/profile/cover/{id}",
    params(("id" = String, Path, description = "Cover photo FBID")),
    responses((status = 200, description = "Cover photo removed", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn remove_cover_photo(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::BusinessManage)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_business_manage,
            "allow_business_manage",
        )
        .await?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .business()
        .remove_cover_photo(&id)
        .await
        .map_err(|e| ApiError::Internal(format!("remove_cover_photo failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Create or update a WhatsApp Business quick reply.
///
/// Requires the `business:manage` scope and the `allow_business_manage` session capability.
/// Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// PUT /business/quick-replies
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "id": "qr_thanks",
///   "shortcut": "thanks",
///   "message": "Thank you for your order!",
///   "keywords": ["thank", "order"],
///   "count": 0
/// }
/// ```
#[utoipa::path(
    put,
    path = "/business/quick-replies",
    request_body = SetQuickReplyRequest,
    responses((status = 200, description = "Quick reply saved", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn set_quick_reply(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SetQuickReplyRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::BusinessManage)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_business_manage,
            "allow_business_manage",
        )
        .await?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .quick_replies()
        .set_quick_reply(&req.id, &req.shortcut, &req.message, req.keywords, req.count)
        .await
        .map_err(|e| ApiError::BadRequest(format!("set_quick_reply failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Delete a WhatsApp Business quick reply by ID.
///
/// Requires the `business:manage` scope and the `allow_business_manage` session capability.
/// Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// DELETE /business/quick-replies/qr_thanks
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    delete,
    path = "/business/quick-replies/{id}",
    params(("id" = String, Path, description = "Quick reply ID")),
    responses((status = 200, description = "Quick reply deleted", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn delete_quick_reply(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::BusinessManage)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_business_manage,
            "allow_business_manage",
        )
        .await?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .quick_replies()
        .delete_quick_reply(&id)
        .await
        .map_err(|e| ApiError::Internal(format!("delete_quick_reply failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Send a product message referencing a WhatsApp Business catalog item.
///
/// Requires the `messages:send` scope, the `allow_send_messages` session capability, JID access
/// for `to`, and respects the token rate limit. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /business/send/product
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15559876543@s.whatsapp.net",
///   "business_owner_jid": "15551234567@s.whatsapp.net",
///   "product_id": "9876543210",
///   "title": "Espresso Blend",
///   "currency_code": "USD",
///   "price_amount_1000": 15000,
///   "body": "Check out our latest roast"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/business/send/product",
    request_body = SendProductMessageRequest,
    responses((status = 200, description = "Product message sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_product(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SendProductMessageRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MessagesSend)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    state
        .rate_limiter
        .check_and_consume(&auth.token.id, auth.token.rate_limit_per_min)
        .await?;

    let chat_jid = parse_target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;
    let owner_jid = parse_target_jid(&req.business_owner_jid)?;

    let mut snap = wa::message::product_message::ProductSnapshot::default();
    snap.product_id = Some(req.product_id);
    snap.title = req.title;
    snap.description = req.description;
    snap.currency_code = req.currency_code;
    snap.price_amount1000 = req.price_amount_1000;
    snap.retailer_id = req.retailer_id;
    snap.url = req.url;

    let mut pm = wa::message::ProductMessage::default();
    pm.product = Some(snap).into();
    pm.business_owner_jid = Some(owner_jid.to_string());
    pm.body = req.body;
    pm.footer = req.footer;

    let mut msg = wa::Message::default();
    msg.product_message = Some(pm).into();

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .send(SendRequest::new(&chat_jid, msg))
        .await
        .map_err(|e| ApiError::Internal(format!("send_product failed: {e}")))?;

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: chat_str,
        timestamp: Utc::now(),
        message_secret: None,
    }))
}

/// Send a catalog preview message to a WhatsApp chat.
///
/// Requires the `messages:send` scope, the `allow_send_messages` session capability, JID access
/// for `to`, and respects the token rate limit. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /business/send/catalog
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15559876543@s.whatsapp.net",
///   "business_owner_jid": "15551234567@s.whatsapp.net",
///   "title": "Spring Catalog",
///   "description": "Browse all available items"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/business/send/catalog",
    request_body = SendCatalogMessageRequest,
    responses((status = 200, description = "Catalog message sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_catalog(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SendCatalogMessageRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MessagesSend)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    state
        .rate_limiter
        .check_and_consume(&auth.token.id, auth.token.rate_limit_per_min)
        .await?;

    let chat_jid = parse_target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;
    let owner_jid = parse_target_jid(&req.business_owner_jid)?;

    let mut cat = wa::message::product_message::CatalogSnapshot::default();
    cat.title = req.title;
    cat.description = req.description;

    let mut pm = wa::message::ProductMessage::default();
    pm.catalog = Some(cat).into();
    pm.business_owner_jid = Some(owner_jid.to_string());

    let mut msg = wa::Message::default();
    msg.product_message = Some(pm).into();

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .send(SendRequest::new(&chat_jid, msg))
        .await
        .map_err(|e| ApiError::Internal(format!("send_catalog failed: {e}")))?;

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: chat_str,
        timestamp: Utc::now(),
        message_secret: None,
    }))
}
