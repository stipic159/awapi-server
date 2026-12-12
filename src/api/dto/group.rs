use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

// Group Requests / Responses
// ============================================================================

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateGroupRequest {
    pub subject: String,
    pub participants: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GroupParticipantDto {
    pub jid: String,
    pub phone_number: Option<String>,
    pub is_admin: bool,
    pub is_super_admin: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GroupOverviewDto {
    pub jid: String,
    pub subject: String,
    pub participant_count: usize,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GroupInfoResponse {
    pub jid: String,
    pub subject: String,
    pub description: Option<String>,
    pub owner_jid: Option<String>,
    pub is_locked: bool,
    pub is_announce: bool,
    pub ephemeral_seconds: Option<u32>,
    pub participants: Vec<GroupParticipantDto>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GroupInviteLinkResponse {
    pub jid: String,
    pub invite_link: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum GroupParticipantAction {
    Add,
    Remove,
    Promote,
    Demote,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct GroupParticipantsRequest {
    pub action: GroupParticipantAction,
    pub participants: Vec<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct GroupSettingsRequest {
    #[serde(default)]
    pub subject: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub locked: Option<bool>,
    #[serde(default)]
    pub announce: Option<bool>,
    #[serde(default)]
    pub ephemeral_seconds: Option<u32>,
}

// Extended Group Admin DTOs
// ============================================================================

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateGroupNameRequest {
    pub name: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetGroupPhotoRequest {
    pub image_base64: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetGroupLockedRequest {
    pub locked: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetGroupMemberAddModeRequest {
    /// "all_member_add" | "admin_add"
    pub mode: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetGroupEphemeralRequest {
    /// 0 (off), 86400 (24h), 604800 (7d), 7776000 (90d)
    pub duration_seconds: u32,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MembershipRequestItem {
    pub jid: String,
    pub requested_at: Option<i64>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateMembershipRequestsRequest {
    pub participants: Vec<String>,
    /// "approve" | "reject"
    pub action: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetGroupJoinApprovalRequest {
    pub enabled: bool,
}

// ============================================================================

#[derive(Debug, Deserialize, ToSchema)]
pub struct JoinGroupRequest {
    pub invite_code: String,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct GroupJoinInfoQuery {
    pub invite_code: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetGroupDescriptionRequest {
    pub description: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetGroupMemberLabelRequest {
    pub label: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetGroupShareHistoryModeRequest {
    /// One of `"all"` or `"admins"`.
    pub mode: String,
}
