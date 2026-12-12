use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

// Business API DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
pub struct BusinessCatalogQuery {
    /// Target business JID or phone number; defaults to the session's own account.
    #[serde(default)]
    pub jid: Option<String>,
    #[serde(default = "default_catalog_limit")]
    pub limit: u32,
    #[serde(default)]
    pub after: Option<String>,
    #[serde(default = "default_image_dim")]
    pub image_width: u32,
    #[serde(default = "default_image_dim")]
    pub image_height: u32,
    #[serde(default)]
    pub allow_shop_source: Option<bool>,
}

fn default_catalog_limit() -> u32 {
    10
}

fn default_image_dim() -> u32 {
    100
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BusinessCollectionsQuery {
    #[serde(default)]
    pub jid: Option<String>,
    #[serde(default = "default_collection_limit")]
    pub collection_limit: u32,
    #[serde(default = "default_catalog_limit")]
    pub item_limit: u32,
    #[serde(default)]
    pub after: Option<String>,
    #[serde(default = "default_image_dim")]
    pub image_width: u32,
    #[serde(default = "default_image_dim")]
    pub image_height: u32,
}

fn default_collection_limit() -> u32 {
    20
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BusinessOrderQuery {
    /// Business JID associated with the order; defaults to own JID.
    #[serde(default)]
    pub jid: Option<String>,
    pub token: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BusinessPriceDto {
    pub amount_1000: i64,
    pub currency: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BusinessProductImageDto {
    pub id: Option<String>,
    pub request_image_url: Option<String>,
    pub original_image_url: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BusinessProductDto {
    pub id: String,
    pub retailer_id: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub url: Option<String>,
    pub price: Option<BusinessPriceDto>,
    pub is_hidden: Option<bool>,
    pub availability: Option<String>,
    pub review_status: Option<String>,
    pub max_available: Option<i64>,
    pub images: Vec<BusinessProductImageDto>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BusinessCatalogResponse {
    pub products: Vec<BusinessProductDto>,
    pub after_cursor: Option<String>,
    pub before_cursor: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BusinessCollectionDto {
    pub id: Option<String>,
    pub name: Option<String>,
    pub review_status: Option<String>,
    pub products: Vec<BusinessProductDto>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BusinessCollectionsResponse {
    pub collections: Vec<BusinessCollectionDto>,
    pub after_cursor: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BusinessOrderItemDto {
    pub id: Option<String>,
    pub name: Option<String>,
    pub price: Option<BusinessPriceDto>,
    pub quantity: Option<i64>,
    pub images: Vec<BusinessProductImageDto>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BusinessOrderResponse {
    pub order_id: String,
    pub creation_timestamp: Option<i64>,
    pub products: Vec<BusinessOrderItemDto>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BusinessHoursConfigDto {
    /// One of: `sun`, `mon`, `tue`, `wed`, `thu`, `fri`, `sat`.
    pub day_of_week: String,
    /// One of: `open_24h`, `specific_hours`, `appointment_only`.
    pub mode: String,
    #[serde(default)]
    pub open_time: Option<u32>,
    #[serde(default)]
    pub close_time: Option<u32>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BusinessHoursUpdateDto {
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub config: Vec<BusinessHoursConfigDto>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateBusinessProfileRequest {
    #[serde(default)]
    pub address: Option<String>,
    #[serde(default)]
    pub latitude: Option<f64>,
    #[serde(default)]
    pub longitude: Option<f64>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub websites: Option<Vec<String>>,
    #[serde(default)]
    pub categories: Option<Vec<String>>,
    #[serde(default)]
    pub business_hours: Option<BusinessHoursUpdateDto>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetBusinessCoverPhotoRequest {
    pub id: String,
    pub token: String,
    pub timestamp: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetQuickReplyRequest {
    pub id: String,
    pub shortcut: String,
    pub message: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub count: i32,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendProductMessageRequest {
    pub to: String,
    pub business_owner_jid: String,
    pub product_id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub currency_code: Option<String>,
    #[serde(default)]
    pub price_amount_1000: Option<i64>,
    #[serde(default)]
    pub retailer_id: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub footer: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendCatalogMessageRequest {
    pub to: String,
    pub business_owner_jid: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

// ---------------------------------------------------------------------------
