use serde::{Deserialize, Serialize};
use utoipa::ToSchema;


// User & Call Requests / Responses
// ============================================================================

#[derive(Debug, Deserialize, ToSchema)]
pub struct CheckUsersRequest {
    pub phones: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CheckUserResult {
    pub jid: String,
    pub lid: Option<String>,
    pub pn_jid: Option<String>,
    pub is_registered: bool,
    pub is_business: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UserInfoRequest {
    pub jids: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UserInfoItem {
    pub jid: String,
    pub pn_jid: Option<String>,
    pub lid: Option<String>,
    pub status: Option<String>,
    pub picture_id: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AvatarResponse {
    pub jid: String,
    pub found: bool,
    pub id: Option<String>,
    pub url: Option<String>,
    pub direct_path: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BlockUserRequest {
    pub jid: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BlocklistResponse {
    pub jids: Vec<String>,
}

// Extended User, Privacy & Business Profile DTOs
// ============================================================================

#[derive(Debug, Serialize, ToSchema)]
pub struct UserPrivacyItemDto {
    pub category: String,
    pub value: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UserPrivacyResponse {
    pub settings: Vec<UserPrivacyItemDto>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetUserPrivacyRequest {
    pub category: String,
    pub value: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UserPresenceSubscribeRequest {
    pub jid: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BusinessProfileRequest {
    pub jid: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BusinessProfileResponse {
    pub jid: String,
    pub found: bool,
    pub description: Option<String>,
    pub email: Option<String>,
    pub websites: Vec<String>,
    pub categories: Vec<String>,
    pub address: Option<String>,
    pub timezone: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ContactItemDto {
    pub jid: String,
    pub phone: Option<String>,
    pub lid: Option<String>,
}

// ============================================================================

#[derive(Debug, Serialize, ToSchema)]
pub struct LidMappingDto {
    pub lid: String,
    pub phone_number: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SaveContactRequest {
    pub jid: String,
    #[serde(default)]
    pub full_name: Option<String>,
    #[serde(default)]
    pub first_name: Option<String>,
    #[serde(default = "default_true_val")]
    pub save_on_primary_addressbook: bool,
}

fn default_true_val() -> bool {
    true
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UserStatusMuteRequest {
    pub jid: String,
    pub muted: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UsernameLookupQuery {
    #[serde(default)]
    pub username_key: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UsernameLookupResponse {
    pub status: String,
    pub jid: Option<String>,
    pub pn_jid: Option<String>,
    pub username: Option<String>,
    pub is_business: bool,
    pub verified_name: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OwnUsernameResponse {
    pub username: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BotDirectoryResponse {
    pub directory: serde_json::Value,
}
