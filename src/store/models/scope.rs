use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Fine-grained permission scopes for session API tokens.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
pub enum Scope {
    #[serde(rename = "*")]
    All,
    #[serde(rename = "session:read")]
    SessionRead,
    #[serde(rename = "session:manage")]
    SessionManage,
    #[serde(rename = "messages:read")]
    MessagesRead,
    #[serde(rename = "messages:send")]
    MessagesSend,
    #[serde(rename = "messages:modify")]
    MessagesModify,
    #[serde(rename = "media:read")]
    MediaRead,
    #[serde(rename = "media:upload")]
    MediaUpload,
    #[serde(rename = "groups:read")]
    GroupsRead,
    #[serde(rename = "groups:manage")]
    GroupsManage,
    #[serde(rename = "contacts:read")]
    ContactsRead,
    #[serde(rename = "contacts:manage")]
    ContactsManage,
    #[serde(rename = "calls:manage")]
    CallsManage,
    #[serde(rename = "labels:read")]
    LabelsRead,
    #[serde(rename = "labels:manage")]
    LabelsManage,
    #[serde(rename = "channels:read")]
    ChannelsRead,
    #[serde(rename = "channels:manage")]
    ChannelsManage,
    #[serde(rename = "status:send")]
    StatusSend,
    #[serde(rename = "profile:manage")]
    ProfileManage,
    #[serde(rename = "business:read")]
    BusinessRead,
    #[serde(rename = "business:manage")]
    BusinessManage,
    #[serde(rename = "community:read")]
    CommunityRead,
    #[serde(rename = "community:manage")]
    CommunityManage,
}

impl Scope {
    /// Returns true if `granted` scopes satisfy `required`.
    pub fn is_satisfied_by(required: &Scope, granted: &[Scope]) -> bool {
        granted.iter().any(|s| s == &Scope::All || s == required)
    }

    /// Default full-access scope list used for initial session owner tokens.
    pub fn full_access() -> Vec<Scope> {
        vec![Scope::All]
    }
}
