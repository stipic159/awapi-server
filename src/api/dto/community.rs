use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

// Community API DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateCommunityRequest {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default = "default_true")]
    pub closed: bool,
    #[serde(default)]
    pub allow_non_admin_sub_group_creation: bool,
    #[serde(default = "default_true")]
    pub create_general_chat: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CommunityJidRequest {
    pub community_jid: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CommunitySubgroupsQuery {
    pub community_jid: String,
    #[serde(default)]
    pub include_counts: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateCommunitySubgroupRequest {
    pub community_jid: String,
    pub name: String,
    #[serde(default)]
    pub participants: Vec<String>,
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LinkSubgroupItemDto {
    pub jid: String,
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LinkCommunitySubgroupsRequest {
    pub community_jid: String,
    pub subgroups: Vec<LinkSubgroupItemDto>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UnlinkCommunitySubgroupsRequest {
    pub community_jid: String,
    pub subgroup_jids: Vec<String>,
    #[serde(default)]
    pub remove_orphan_members: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct JoinCommunitySubgroupRequest {
    pub community_jid: String,
    pub subgroup_jid: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CommunityRemoveParticipantsRequest {
    pub community_jid: String,
    pub participants: Vec<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendCommunityCommentRequest {
    /// Announcement group JID (`@g.us`).
    pub chat: String,
    /// Parent announcement message ID.
    pub parent_message_id: String,
    /// Author JID of the parent announcement post.
    pub parent_participant: String,
    pub text: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CommunityOverviewDto {
    pub id: String,
    pub subject: Option<String>,
    pub participant_count: Option<u32>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CommunitySubgroupDto {
    pub id: String,
    pub subject: String,
    pub participant_count: Option<u32>,
    pub creation: Option<u64>,
    pub owner: Option<String>,
    pub is_default_sub_group: bool,
    pub is_general_chat: bool,
    pub is_hidden_group: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SubgroupFailureDto {
    pub jid: String,
    pub code: u32,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LinkSubgroupsResponse {
    pub linked_jids: Vec<String>,
    pub failed_groups: Vec<SubgroupFailureDto>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UnlinkSubgroupsResponse {
    pub unlinked_jids: Vec<String>,
    pub failed_groups: Vec<SubgroupFailureDto>,
}

// ---------------------------------------------------------------------------
