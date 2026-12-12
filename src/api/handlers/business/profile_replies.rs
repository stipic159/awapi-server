use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use whatsapp_rust::features::{
    BusinessHourMode, BusinessHoursConfig, BusinessHoursUpdate, BusinessProfileUpdate, CoverPhotoUpload, DayOfWeek,
};

use crate::api::dto::{
    OkResponse, SetBusinessCoverPhotoRequest, SetQuickReplyRequest,
    UpdateBusinessProfileRequest,
};
use crate::api::common::guards::SessionGuard;
use crate::auth::SessionAuth;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;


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
    let guard = SessionGuard::new(&auth, &state);
    guard.check_scoped(Scope::BusinessManage, |s| s.allow_business_manage, "allow_business_manage").await?;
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
    let guard = SessionGuard::new(&auth, &state);
    guard.check_scoped(Scope::BusinessManage, |s| s.allow_business_manage, "allow_business_manage").await?;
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
    let guard = SessionGuard::new(&auth, &state);
    guard.check_scoped(Scope::BusinessManage, |s| s.allow_business_manage, "allow_business_manage").await?;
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
    let guard = SessionGuard::new(&auth, &state);
    guard.check_scoped(Scope::BusinessManage, |s| s.allow_business_manage, "allow_business_manage").await?;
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
    let guard = SessionGuard::new(&auth, &state);
    guard.check_scoped(Scope::BusinessManage, |s| s.allow_business_manage, "allow_business_manage").await?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .quick_replies()
        .delete_quick_reply(&id)
        .await
        .map_err(|e| ApiError::Internal(format!("delete_quick_reply failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

