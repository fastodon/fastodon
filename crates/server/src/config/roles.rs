#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefaultRole {
    pub name: &'static str,
    pub position: i32,
    pub permissions: i64,
}

pub const DEFAULT_ROLES: [DefaultRole; 3] = [
    DefaultRole {
        name: "Moderator",
        position: 10,
        permissions: 1_049_884,
    },
    DefaultRole {
        name: "Admin",
        position: 100,
        permissions: 2_031_612,
    },
    DefaultRole {
        name: "Owner",
        position: 1000,
        permissions: 1,
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::user_role::Privilege;

    #[test]
    fn default_role_masks_match_roles_yml() {
        let moderator = [
            Privilege::ViewDashboard,
            Privilege::ViewAuditLog,
            Privilege::ViewFeeds,
            Privilege::ManageUsers,
            Privilege::ManageReports,
            Privilege::ManageTaxonomies,
        ]
        .iter()
        .fold(0, |mask, privilege| mask | privilege.bit());
        let admin = [
            Privilege::ViewDashboard,
            Privilege::ViewAuditLog,
            Privilege::ViewFeeds,
            Privilege::ManageUsers,
            Privilege::ManageUserAccess,
            Privilege::DeleteUserData,
            Privilege::ManageReports,
            Privilege::ManageTaxonomies,
            Privilege::ManageFederation,
            Privilege::ManageSettings,
            Privilege::ManageBlocks,
            Privilege::ManageAppeals,
            Privilege::ManageRules,
            Privilege::ManageInvites,
            Privilege::ManageAnnouncements,
            Privilege::ManageCustomEmojis,
            Privilege::ManageWebhooks,
            Privilege::ManageRoles,
        ]
        .iter()
        .fold(0, |mask, privilege| mask | privilege.bit());
        assert_eq!(DEFAULT_ROLES[0].permissions, moderator);
        assert_eq!(DEFAULT_ROLES[1].permissions, admin);
        assert_eq!(DEFAULT_ROLES[2].permissions, Privilege::Administrator.bit());
    }
}
