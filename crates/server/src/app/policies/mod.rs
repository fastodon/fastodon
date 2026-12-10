use crate::models::user_role::{Privilege, UserRole};

pub mod status_policy;

pub struct Actor<'a> {
    pub role: &'a UserRole,
    pub everyone_permissions: i64,
    pub current_account_id: Option<i64>,
    pub current_user_id: Option<i64>,
}

impl Actor<'_> {
    fn can(&self, privileges: &[Privilege]) -> bool {
        self.role.can(privileges, self.everyone_permissions)
    }

    fn overrides(&self, other: Option<&UserRole>) -> bool {
        self.role.overrides(other)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Record<'a> {
    pub role: Option<&'a UserRole>,
    pub account_role: Option<&'a UserRole>,
    pub account_id: Option<i64>,
    pub user_id: Option<i64>,
    pub target_account_id: Option<i64>,
    pub quoted_account_id: Option<i64>,
    pub published: bool,
    pub notification_sent: bool,
    pub pending: bool,
    pub confirmed: bool,
    pub approved: bool,
    pub instance_actor: bool,
    pub suspended_temporarily: bool,
    pub suspension_origin_local: bool,
    pub appeal_eligible: bool,
    pub distributable: bool,
    pub reported: bool,
    pub viewable_through_normal_policy: bool,
    pub required_permissions: Vec<Privilege>,
}

use Privilege as P;

macro_rules! can_policies {
    ($($module:ident { $($method:ident => [$($privilege:expr),+];)+ })+) => {
        $(pub mod $module {
            use super::*;
            $(pub fn $method(actor: &Actor) -> bool {
                actor.can(&[$($privilege),+])
            })+
        })+
    };
}

can_policies! {
    account_warning_preset { index => [P::ManageSettings]; create => [P::ManageSettings];
                             update => [P::ManageSettings]; destroy => [P::ManageSettings]; }
    audit_log { index => [P::ViewAuditLog]; }
    canonical_email_block { index => [P::ManageBlocks]; show => [P::ManageBlocks];
                            test => [P::ManageBlocks]; create => [P::ManageBlocks];
                            destroy => [P::ManageBlocks]; }
    custom_emoji { index => [P::ManageCustomEmojis]; create => [P::ManageCustomEmojis];
                   update => [P::ManageCustomEmojis]; copy => [P::ManageCustomEmojis];
                   enable => [P::ManageCustomEmojis]; disable => [P::ManageCustomEmojis];
                   destroy => [P::ManageCustomEmojis]; }
    dashboard { index => [P::ViewDashboard]; }
    delivery { clear_delivery_errors => [P::ManageFederation];
               restart_delivery => [P::ManageFederation];
               stop_delivery => [P::ManageFederation]; }
    fasp_provider { index => [P::ManageFederation]; show => [P::ManageFederation];
                    create => [P::ManageFederation]; update => [P::ManageFederation];
                    destroy => [P::ManageFederation]; }
    domain_allow { index => [P::ManageFederation]; show => [P::ManageFederation];
                   create => [P::ManageFederation]; destroy => [P::ManageFederation]; }
    domain_block { index => [P::ManageFederation]; show => [P::ManageFederation];
                   create => [P::ManageFederation]; update => [P::ManageFederation];
                   destroy => [P::ManageFederation]; }
    email_domain_block { index => [P::ManageBlocks]; show => [P::ManageBlocks];
                         create => [P::ManageBlocks]; destroy => [P::ManageBlocks]; }
    email_subscription { index => [P::ManageSettings]; show => [P::ManageSettings];
                         enable => [P::ManageSettings]; disable => [P::ManageSettings];
                         purge => [P::ManageSettings]; destroy => [P::ManageSettings]; }
    follow_recommendation { show => [P::ManageTaxonomies]; suppress => [P::ManageTaxonomies];
                            unsuppress => [P::ManageTaxonomies]; }
    instance { index => [P::ManageFederation]; show => [P::ManageFederation];
               destroy => [P::ManageFederation]; }
    ip_block { index => [P::ManageBlocks]; show => [P::ManageBlocks];
               create => [P::ManageBlocks]; update => [P::ManageBlocks];
               destroy => [P::ManageBlocks]; }
    admin_collection { index => [P::ManageReports, P::ManageUsers];
                       show => [P::ManageReports, P::ManageUsers];
                       update => [P::ManageReports]; destroy => [P::ManageReports]; }
    moderation_subscription { index => [P::ManageFederation]; show => [P::ManageFederation];
                              create => [P::ManageFederation]; update => [P::ManageFederation];
                              destroy => [P::ManageFederation]; }
    moderation_suggestion { index => [P::ManageFederation]; show => [P::ManageFederation];
                            dismiss => [P::ManageFederation]; apply => [P::ManageFederation]; }
    preview_card { index => [P::ManageTaxonomies]; review => [P::ManageTaxonomies]; }
    preview_card_provider { index => [P::ManageTaxonomies]; review => [P::ManageTaxonomies]; }
    relay { update => [P::ManageFederation]; }
    report { update => [P::ManageReports]; index => [P::ManageReports]; show => [P::ManageReports]; }
    rule { index => [P::ManageRules]; create => [P::ManageRules];
           update => [P::ManageRules]; destroy => [P::ManageRules]; }
    server_check { index => [P::ViewDashboard]; }
    settings { update => [P::ManageSettings]; show => [P::ManageSettings];
               destroy => [P::ManageSettings]; }
    software_update { index => [P::ViewDevops]; }
    tag { index => [P::ManageTaxonomies]; show => [P::ManageTaxonomies];
          update => [P::ManageTaxonomies]; review => [P::ManageTaxonomies]; }
    username_block { index => [P::ManageBlocks]; create => [P::ManageBlocks];
                     update => [P::ManageBlocks]; destroy => [P::ManageBlocks]; }
}

pub mod admin_base {
    use super::*;
    use crate::models::user_role::Category;

    pub fn access(actor: &Actor) -> bool {
        actor.role.administrator()
            || actor.role.computed_permissions(actor.everyone_permissions)
                & (Category::Moderation.bits()
                    | Category::Administration.bits()
                    | Category::Devops.bits())
                != 0
    }
}

pub mod admin_status {
    use super::*;

    pub fn index(actor: &Actor) -> bool {
        actor.can(&[P::ManageReports, P::ManageUsers])
    }

    pub fn show(actor: &Actor, record: &Record) -> bool {
        index(actor)
            && (record.distributable || record.reported || record.viewable_through_normal_policy)
    }

    pub fn destroy(actor: &Actor) -> bool {
        actor.can(&[P::ManageReports])
    }

    pub fn update(actor: &Actor) -> bool {
        actor.can(&[P::ManageReports])
    }

    pub fn review(actor: &Actor) -> bool {
        actor.can(&[P::ManageTaxonomies])
    }
}

pub mod announcement {
    use super::*;

    pub fn index(actor: &Actor) -> bool {
        actor.can(&[P::ManageAnnouncements])
    }
    pub fn create(actor: &Actor) -> bool {
        actor.can(&[P::ManageAnnouncements])
    }
    pub fn update(actor: &Actor) -> bool {
        actor.can(&[P::ManageAnnouncements])
    }
    pub fn destroy(actor: &Actor) -> bool {
        actor.can(&[P::ManageAnnouncements])
    }

    pub fn distribute(actor: &Actor, record: &Record) -> bool {
        record.published && !record.notification_sent && actor.can(&[P::ManageSettings])
    }
}

pub mod appeal {
    use super::*;

    pub fn index(actor: &Actor) -> bool {
        actor.can(&[P::ManageAppeals])
    }
    pub fn show(actor: &Actor) -> bool {
        actor.can(&[P::ManageAppeals])
    }
    pub fn approve(actor: &Actor, record: &Record) -> bool {
        record.pending && actor.can(&[P::ManageAppeals])
    }
    pub fn reject(actor: &Actor, record: &Record) -> bool {
        record.pending && actor.can(&[P::ManageAppeals])
    }
}

pub mod invite {
    use super::*;

    pub fn index(actor: &Actor) -> bool {
        actor.can(&[P::ManageInvites])
    }
    pub fn create(actor: &Actor) -> bool {
        actor.can(&[P::InviteUsers])
    }
    pub fn deactivate_all(actor: &Actor) -> bool {
        actor.can(&[P::ManageInvites])
    }
    pub fn destroy(actor: &Actor, record: &Record) -> bool {
        let owner = record.user_id == actor.current_user_id;

        owner || actor.can(&[P::ManageInvites])
    }
}

pub mod terms_of_service {
    use super::*;

    pub fn index(actor: &Actor) -> bool {
        actor.can(&[P::ManageSettings])
    }
    pub fn create(actor: &Actor) -> bool {
        actor.can(&[P::ManageSettings])
    }
    pub fn distribute(actor: &Actor, record: &Record) -> bool {
        record.published && !record.notification_sent && actor.can(&[P::ManageSettings])
    }
    pub fn update(actor: &Actor, record: &Record) -> bool {
        !record.published && actor.can(&[P::ManageSettings])
    }
    pub fn destroy(actor: &Actor, record: &Record) -> bool {
        !record.published && actor.can(&[P::ManageSettings])
    }
}

pub mod user {
    use super::*;

    pub fn reset_password(actor: &Actor, record: &Record) -> bool {
        actor.can(&[P::ManageUserAccess]) && actor.overrides(record.role)
    }
    pub fn change_email(actor: &Actor, record: &Record) -> bool {
        actor.can(&[P::ManageUserAccess]) && actor.overrides(record.role)
    }
    pub fn disable_2fa(actor: &Actor, record: &Record) -> bool {
        actor.can(&[P::ManageUserAccess]) && actor.overrides(record.role)
    }
    pub fn disable_sign_in_token(actor: &Actor, record: &Record) -> bool {
        actor.can(&[P::ManageUserAccess]) && actor.overrides(record.role)
    }
    pub fn enable_sign_in_token(actor: &Actor, record: &Record) -> bool {
        actor.can(&[P::ManageUserAccess]) && actor.overrides(record.role)
    }
    pub fn change_role(actor: &Actor, record: &Record) -> bool {
        actor.can(&[P::ManageRoles]) && actor.overrides(record.role)
    }
    pub fn confirm(actor: &Actor, record: &Record) -> bool {
        actor.can(&[P::ManageUserAccess]) && !record.confirmed
    }
    pub fn enable(actor: &Actor) -> bool {
        actor.can(&[P::ManageUsers])
    }
    pub fn approve(actor: &Actor, record: &Record) -> bool {
        actor.can(&[P::ManageUsers]) && !record.approved
    }
    pub fn reject(actor: &Actor, record: &Record) -> bool {
        actor.can(&[P::ManageUsers]) && !record.approved
    }
    pub fn disable(actor: &Actor, record: &Record) -> bool {
        actor.can(&[P::ManageUsers]) && actor.overrides(record.role)
    }
}

pub mod account {
    use super::*;

    fn moderate(actor: &Actor, record: &Record) -> bool {
        actor.can(&[P::ManageUsers, P::ManageReports]) && actor.overrides(record.role)
    }

    pub fn index(actor: &Actor) -> bool {
        actor.can(&[P::ManageUsers])
    }
    pub fn show(actor: &Actor) -> bool {
        actor.can(&[P::ManageUsers])
    }
    pub fn warn(actor: &Actor, record: &Record) -> bool {
        moderate(actor, record)
    }
    pub fn sensitive(actor: &Actor, record: &Record) -> bool {
        moderate(actor, record)
    }
    pub fn silence(actor: &Actor, record: &Record) -> bool {
        moderate(actor, record)
    }
    pub fn remove_avatar(actor: &Actor, record: &Record) -> bool {
        moderate(actor, record)
    }
    pub fn remove_header(actor: &Actor, record: &Record) -> bool {
        moderate(actor, record)
    }
    pub fn suspend(actor: &Actor, record: &Record) -> bool {
        moderate(actor, record) && !record.instance_actor
    }
    pub fn destroy(actor: &Actor, record: &Record) -> bool {
        record.suspended_temporarily && actor.can(&[P::DeleteUserData])
    }
    pub fn unsuspend(actor: &Actor, record: &Record) -> bool {
        actor.can(&[P::ManageUsers]) && record.suspension_origin_local
    }
    pub fn unsensitive(actor: &Actor) -> bool {
        actor.can(&[P::ManageUsers])
    }
    pub fn unsilence(actor: &Actor) -> bool {
        actor.can(&[P::ManageUsers])
    }
    pub fn redownload(actor: &Actor) -> bool {
        actor.can(&[P::ManageFederation])
    }
    pub fn memorialize(actor: &Actor, record: &Record) -> bool {
        actor.can(&[P::DeleteUserData]) && actor.overrides(record.role) && !record.instance_actor
    }
    pub fn unblock_email(actor: &Actor) -> bool {
        actor.can(&[P::ManageUsers])
    }
    pub fn review(actor: &Actor) -> bool {
        actor.can(&[P::ManageTaxonomies])
    }
}

macro_rules! note_policy {
    ($module:ident, $privilege:expr) => {
        pub mod $module {
            use super::*;

            pub fn create(actor: &Actor) -> bool {
                actor.can(&[$privilege])
            }

            pub fn destroy(actor: &Actor, record: &Record) -> bool {
                let owner = record.account_id == actor.current_account_id;

                owner || (actor.can(&[$privilege]) && actor.overrides(record.account_role))
            }
        }
    };
}

note_policy!(account_moderation_note, P::ManageReports);
note_policy!(instance_moderation_note, P::ManageFederation);
note_policy!(report_note, P::ManageReports);

pub mod account_warning {
    use super::*;

    fn target(actor: &Actor, record: &Record) -> bool {
        record.target_account_id == actor.current_account_id
    }

    pub fn show(actor: &Actor, record: &Record) -> bool {
        target(actor, record) || actor.can(&[P::ManageAppeals])
    }

    pub fn appeal(actor: &Actor, record: &Record) -> bool {
        target(actor, record) && record.appeal_eligible
    }
}

pub mod quote {
    use super::*;

    pub fn revoke(actor: &Actor, record: &Record) -> bool {
        record.quoted_account_id.is_some() && record.quoted_account_id == actor.current_account_id
    }
}

pub mod user_role {
    use super::*;

    pub fn index(actor: &Actor) -> bool {
        actor.can(&[P::ManageRoles])
    }
    pub fn create(actor: &Actor) -> bool {
        actor.can(&[P::ManageRoles])
    }

    pub fn update(actor: &Actor, record: &UserRole) -> bool {
        let self_editing = actor.role.id.is_some() && actor.role.id == record.id;

        actor.can(&[P::ManageRoles]) && (actor.overrides(Some(record)) || self_editing)
    }

    pub fn destroy(actor: &Actor, record: &UserRole) -> bool {
        let self_editing = actor.role.id.is_some() && actor.role.id == record.id;

        !record.is_everyone()
            && actor.can(&[P::ManageRoles])
            && actor.overrides(Some(record))
            && !self_editing
    }
}

pub mod backup {
    pub const MIN_AGE_DAYS: i64 = 6;

    pub fn create(user_signed_in: bool, has_recent_backup: bool) -> bool {
        user_signed_in && !has_recent_backup
    }
}

pub mod webhook {
    use super::*;

    pub fn index(actor: &Actor) -> bool {
        actor.can(&[P::ManageWebhooks])
    }
    pub fn create(actor: &Actor) -> bool {
        actor.can(&[P::ManageWebhooks])
    }
    pub fn show(actor: &Actor) -> bool {
        actor.can(&[P::ManageWebhooks])
    }
    pub fn enable(actor: &Actor) -> bool {
        actor.can(&[P::ManageWebhooks])
    }
    pub fn disable(actor: &Actor) -> bool {
        actor.can(&[P::ManageWebhooks])
    }
    pub fn rotate_secret(actor: &Actor) -> bool {
        actor.can(&[P::ManageWebhooks])
    }

    fn holds_all(actor: &Actor, record: &Record) -> bool {
        record
            .required_permissions
            .iter()
            .all(|privilege| actor.can(&[*privilege]))
    }

    pub fn update(actor: &Actor, record: &Record) -> bool {
        actor.can(&[P::ManageWebhooks]) && holds_all(actor, record)
    }
    pub fn destroy(actor: &Actor, record: &Record) -> bool {
        actor.can(&[P::ManageWebhooks]) && holds_all(actor, record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::user_role::flags;

    fn role(permissions: i64, position: i32, id: Option<i64>) -> UserRole {
        UserRole {
            id,
            permissions,
            position,
            ..UserRole::default()
        }
    }

    fn actor<'a>(role: &'a UserRole) -> Actor<'a> {
        Actor {
            role,
            everyone_permissions: 0,
            current_account_id: Some(99),
            current_user_id: Some(77),
        }
    }

    #[test]
    fn a_nobody_role_can_do_nothing() {
        let nobody = UserRole::nobody();
        let actor = actor(&nobody);

        assert!(!dashboard::index(&actor));
        assert!(!account::index(&actor));
        assert!(!user_role::index(&actor));
    }

    #[test]
    fn an_administrator_can_do_everything() {
        let admin = role(flags::all(), 100, Some(2));
        let actor = actor(&admin);

        assert!(dashboard::index(&actor));
        assert!(account::index(&actor));
        assert!(webhook::index(&actor));
    }

    #[test]
    fn moderation_requires_outranking_the_target() {
        let acting = role(flags::all(), 30, Some(1));
        let actor = actor(&acting);

        let lower = role(0, 10, Some(10));
        let equal = role(0, 30, Some(11));
        let higher = role(0, 50, Some(12));

        assert!(account::warn(
            &actor,
            &Record {
                role: Some(&lower),
                ..Record::default()
            }
        ));
        assert!(!account::warn(
            &actor,
            &Record {
                role: Some(&equal),
                ..Record::default()
            }
        ));
        assert!(!account::warn(
            &actor,
            &Record {
                role: Some(&higher),
                ..Record::default()
            }
        ));
        assert!(account::warn(&actor, &Record::default()));
    }

    #[test]
    fn self_editing_is_allowed_for_update_only() {
        let acting = role(flags::all(), 30, Some(7));
        let actor = actor(&acting);
        let same = role(0, 30, Some(7));

        assert!(user_role::update(&actor, &same));
        assert!(!user_role::destroy(&actor, &same));
    }

    #[test]
    fn the_everyone_role_cannot_be_destroyed() {
        let acting = role(flags::all(), 100, Some(1));
        let actor = actor(&acting);
        let everyone = role(0, -1, Some(crate::models::user_role::EVERYONE_ROLE_ID));

        assert!(!user_role::destroy(&actor, &everyone));
    }

    #[test]
    fn webhook_editing_needs_all_required_permissions() {
        let acting = role(P::ManageWebhooks.bit() | P::ManageUsers.bit(), 50, Some(1));
        let actor = actor(&acting);

        let one = Record {
            required_permissions: vec![P::ManageUsers],
            ..Record::default()
        };
        let both = Record {
            required_permissions: vec![P::ManageUsers, P::ManageReports],
            ..Record::default()
        };

        assert!(webhook::update(&actor, &one));
        assert!(!webhook::update(&actor, &both));
        assert!(webhook::update(&actor, &Record::default()));
    }

    #[test]
    fn a_note_author_may_always_delete_it() {
        let nobody = UserRole::nobody();
        let actor = actor(&nobody);

        let own = Record {
            account_id: Some(99),
            ..Record::default()
        };
        let other = Record {
            account_id: Some(1),
            ..Record::default()
        };

        assert!(report_note::destroy(&actor, &own));
        assert!(!report_note::destroy(&actor, &other));
    }

    #[test]
    fn announcement_distribute_needs_manage_settings() {
        let announcements = role(P::ManageAnnouncements.bit(), 10, Some(1));
        let settings = role(P::ManageSettings.bit(), 10, Some(1));

        let record = Record {
            published: true,
            notification_sent: false,
            ..Record::default()
        };

        assert!(announcement::index(&actor(&announcements)));
        assert!(!announcement::distribute(&actor(&announcements), &record));
        assert!(announcement::distribute(&actor(&settings), &record));
    }
}
