#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Privilege {
    Administrator,
    ViewDevops,
    ViewAuditLog,
    ViewDashboard,
    ManageReports,
    ManageFederation,
    ManageSettings,
    ManageBlocks,
    ManageTaxonomies,
    ManageAppeals,
    ManageUsers,
    ManageInvites,
    ManageRules,
    ManageAnnouncements,
    ManageCustomEmojis,
    ManageWebhooks,
    InviteUsers,
    ManageRoles,
    ManageUserAccess,
    DeleteUserData,
    ViewFeeds,
    InviteBypassApproval,
    ManageEmailSubscriptions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Invites,
    Email,
    Moderation,
    Administration,
    Devops,
    Special,
}

impl Privilege {
    pub const ALL: [Privilege; 23] = [
        Privilege::Administrator,
        Privilege::ViewDevops,
        Privilege::ViewAuditLog,
        Privilege::ViewDashboard,
        Privilege::ManageReports,
        Privilege::ManageFederation,
        Privilege::ManageSettings,
        Privilege::ManageBlocks,
        Privilege::ManageTaxonomies,
        Privilege::ManageAppeals,
        Privilege::ManageUsers,
        Privilege::ManageInvites,
        Privilege::ManageRules,
        Privilege::ManageAnnouncements,
        Privilege::ManageCustomEmojis,
        Privilege::ManageWebhooks,
        Privilege::InviteUsers,
        Privilege::ManageRoles,
        Privilege::ManageUserAccess,
        Privilege::DeleteUserData,
        Privilege::ViewFeeds,
        Privilege::InviteBypassApproval,
        Privilege::ManageEmailSubscriptions,
    ];

    pub fn bit(self) -> i64 {
        1 << (Privilege::ALL
            .iter()
            .position(|privilege| *privilege == self)
            .expect("every variant is in ALL"))
    }

    pub fn name(self) -> &'static str {
        match self {
            Privilege::Administrator => "administrator",
            Privilege::ViewDevops => "view_devops",
            Privilege::ViewAuditLog => "view_audit_log",
            Privilege::ViewDashboard => "view_dashboard",
            Privilege::ManageReports => "manage_reports",
            Privilege::ManageFederation => "manage_federation",
            Privilege::ManageSettings => "manage_settings",
            Privilege::ManageBlocks => "manage_blocks",
            Privilege::ManageTaxonomies => "manage_taxonomies",
            Privilege::ManageAppeals => "manage_appeals",
            Privilege::ManageUsers => "manage_users",
            Privilege::ManageInvites => "manage_invites",
            Privilege::ManageRules => "manage_rules",
            Privilege::ManageAnnouncements => "manage_announcements",
            Privilege::ManageCustomEmojis => "manage_custom_emojis",
            Privilege::ManageWebhooks => "manage_webhooks",
            Privilege::InviteUsers => "invite_users",
            Privilege::ManageRoles => "manage_roles",
            Privilege::ManageUserAccess => "manage_user_access",
            Privilege::DeleteUserData => "delete_user_data",
            Privilege::ViewFeeds => "view_feeds",
            Privilege::InviteBypassApproval => "invite_bypass_approval",
            Privilege::ManageEmailSubscriptions => "manage_email_subscriptions",
        }
    }

    pub fn from_name(name: &str) -> Option<Privilege> {
        Privilege::ALL
            .into_iter()
            .find(|privilege| privilege.name() == name)
    }

    pub fn category(self) -> Category {
        match self {
            Privilege::InviteUsers | Privilege::InviteBypassApproval => Category::Invites,
            Privilege::ManageEmailSubscriptions => Category::Email,
            Privilege::ViewDashboard
            | Privilege::ViewAuditLog
            | Privilege::ManageUsers
            | Privilege::ManageUserAccess
            | Privilege::DeleteUserData
            | Privilege::ManageReports
            | Privilege::ManageAppeals
            | Privilege::ManageFederation
            | Privilege::ManageBlocks
            | Privilege::ManageTaxonomies
            | Privilege::ManageInvites
            | Privilege::ViewFeeds => Category::Moderation,
            Privilege::ManageSettings
            | Privilege::ManageRules
            | Privilege::ManageRoles
            | Privilege::ManageWebhooks
            | Privilege::ManageCustomEmojis
            | Privilege::ManageAnnouncements => Category::Administration,
            Privilege::ViewDevops => Category::Devops,
            Privilege::Administrator => Category::Special,
        }
    }
}

impl Category {
    pub const ALL: [Category; 6] = [
        Category::Invites,
        Category::Email,
        Category::Moderation,
        Category::Administration,
        Category::Devops,
        Category::Special,
    ];

    pub fn bits(self) -> i64 {
        Privilege::ALL
            .into_iter()
            .filter(|privilege| privilege.category() == self)
            .fold(0, |bits, privilege| bits | privilege.bit())
    }
}

pub mod flags {
    use super::Privilege;

    pub const NONE: i64 = 0;

    pub fn all() -> i64 {
        Privilege::ALL
            .into_iter()
            .fold(0, |bits, privilege| bits | privilege.bit())
    }

    pub fn default() -> i64 {
        Privilege::InviteUsers.bit()
    }

    pub fn safe() -> i64 {
        Privilege::InviteUsers.bit() | Privilege::InviteBypassApproval.bit()
    }
}

pub const EVERYONE_ROLE_ID: i64 = -99;
pub const NOBODY_POSITION: i32 = -1;
pub const POSITION_LIMIT: i32 = i32::MAX;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownPrivilege(pub String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserRole {
    pub id: Option<i64>,
    pub name: String,
    pub permissions: i64,
    pub position: i32,
    pub highlighted: bool,
    pub color: String,
    pub collection_limit: i32,
    pub require_2fa: bool,
}

pub static NOBODY: UserRole = UserRole {
    id: None,
    name: String::new(),
    permissions: flags::NONE,
    position: NOBODY_POSITION,
    highlighted: false,
    color: String::new(),
    collection_limit: 10,
    require_2fa: false,
};

impl Default for UserRole {
    fn default() -> Self {
        NOBODY.clone()
    }
}

impl UserRole {
    pub fn nobody() -> Self {
        UserRole::default()
    }

    pub fn is_everyone(&self) -> bool {
        self.id == Some(EVERYONE_ROLE_ID)
    }

    pub fn is_nobody(&self) -> bool {
        self.id.is_none()
    }

    pub fn administrator(&self) -> bool {
        self.permissions & Privilege::Administrator.bit() == Privilege::Administrator.bit()
    }

    pub fn computed_permissions(&self, everyone_permissions: i64) -> i64 {
        if self.is_everyone() {
            return self.permissions;
        }

        if self.is_nobody() {
            return flags::NONE;
        }

        if self.administrator() {
            return flags::all();
        }

        everyone_permissions | self.permissions
    }

    pub fn has(&self, privilege: Privilege, everyone_permissions: i64) -> bool {
        let bit = privilege.bit();

        self.computed_permissions(everyone_permissions) & bit == bit
    }

    pub fn can(&self, privileges: &[Privilege], everyone_permissions: i64) -> bool {
        privileges
            .iter()
            .any(|privilege| self.has(*privilege, everyone_permissions))
    }

    pub fn can_by_name(
        &self,
        names: &[&str],
        everyone_permissions: i64,
    ) -> Result<bool, UnknownPrivilege> {
        for name in names {
            match Privilege::from_name(name) {
                Some(privilege) => {
                    if self.has(privilege, everyone_permissions) {
                        return Ok(true);
                    }
                }
                None => return Err(UnknownPrivilege((*name).to_owned())),
            }
        }

        Ok(false)
    }

    pub fn overrides(&self, other: Option<&UserRole>) -> bool {
        match other {
            None => true,
            Some(other) => self.position > other.position,
        }
    }

    pub fn bypass_block(&self, other: Option<&UserRole>, everyone_permissions: i64) -> bool {
        if !self.overrides(other) || !self.highlighted {
            return false;
        }

        Privilege::ALL
            .into_iter()
            .filter(|privilege| privilege.category() == Category::Moderation)
            .any(|privilege| self.has(privilege, everyone_permissions))
    }

    pub fn permissions_as_keys(&self) -> Vec<&'static str> {
        Privilege::ALL
            .into_iter()
            .filter(|privilege| self.permissions & privilege.bit() == privilege.bit())
            .map(Privilege::name)
            .collect()
    }

    pub fn set_permissions_as_keys<S: AsRef<str>>(&mut self, values: &[S]) {
        self.permissions = values
            .iter()
            .map(AsRef::as_ref)
            .filter(|value| !is_blank(value))
            .fold(flags::NONE, |bits, value| {
                match Privilege::from_name(value) {
                    Some(privilege) => bits | privilege.bit(),
                    None => bits,
                }
            });
    }

    pub fn set_position(&mut self) {
        if self.is_everyone() {
            self.position = NOBODY_POSITION;
        }
    }

    pub fn to_log_human_identifier(&self) -> &str {
        &self.name
    }

    pub fn validate(&self, current: Option<&UserRole>, everyone_permissions: i64) -> Vec<Error> {
        let mut errors = Vec::new();

        if !self.is_everyone() && is_blank(&self.name) {
            errors.push(Error::NameBlank);
        }

        if !self.color.is_empty() && !is_css_color(&self.color) {
            errors.push(Error::ColorFormat);
        }

        if self.position < -POSITION_LIMIT {
            errors.push(Error::PositionRange);
        }

        if self.collection_limit < 0 {
            errors.push(Error::CollectionLimitRange);
        }

        if let Some(current) = current {
            if current.computed_permissions(everyone_permissions) & self.permissions
                != self.permissions
            {
                errors.push(Error::PermissionsElevated);
            }

            if current.position < self.position {
                errors.push(Error::PositionElevated);
            }
        }

        if self.is_everyone() && flags::safe() & self.permissions != self.permissions {
            errors.push(Error::PermissionsDangerous);
        }

        errors
    }
}

use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize)]
pub struct UserRoleRow {
    pub id: i64,
    pub collection_limit: i32,
    pub color: String,
    pub created_at: NaiveDateTime,
    pub highlighted: bool,
    pub name: String,
    pub permissions: i64,
    pub position: i32,
    pub require_2fa: bool,
    pub updated_at: NaiveDateTime,
}

const COLUMNS: &str = "id, collection_limit, color, created_at, highlighted, \
    name, permissions, position, require_2fa, updated_at";

#[derive(Debug, Clone)]
pub struct NewUserRole {
    pub name: String,
    pub permissions: i64,
    pub position: i32,
    pub highlighted: bool,
    pub color: String,
    pub collection_limit: i32,
    pub require_2fa: bool,
}

impl Default for NewUserRole {
    fn default() -> Self {
        Self {
            name: String::new(),
            permissions: flags::NONE,
            position: 0,
            highlighted: false,
            color: String::new(),
            collection_limit: 10,
            require_2fa: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct UserRoleChanges {
    pub name: Option<String>,
    pub permissions: Option<i64>,
    pub position: Option<i32>,
    pub highlighted: Option<bool>,
    pub color: Option<String>,
    pub collection_limit: Option<i32>,
    pub require_2fa: Option<bool>,
}

impl UserRoleRow {
    pub fn as_role(&self) -> UserRole {
        UserRole {
            id: Some(self.id),
            name: self.name.clone(),
            permissions: self.permissions,
            position: self.position,
            highlighted: self.highlighted,
            color: self.color.clone(),
            collection_limit: self.collection_limit,
            require_2fa: self.require_2fa,
        }
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM user_roles WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn everyone(pool: &PgPool) -> AppResult<Self> {
        sqlx::query(
            "INSERT INTO user_roles \
                (id, name, permissions, position, collection_limit, color, \
                 highlighted, require_2fa, created_at, updated_at) \
             VALUES ($1, '', $2, $3, 10, '', false, false, now(), now()) \
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(EVERYONE_ROLE_ID)
        .bind(flags::default())
        .bind(NOBODY_POSITION)
        .execute(pool)
        .await?;
        Self::find(pool, EVERYONE_ROLE_ID).await
    }

    pub async fn assignable(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM user_roles WHERE id <> $1 ORDER BY position ASC"
        )))
        .bind(EVERYONE_ROLE_ID)
        .fetch_all(pool)
        .await?)
    }

    pub async fn that_can(pool: &PgPool, privileges: &[Privilege]) -> AppResult<Vec<Self>> {
        let everyone = Self::everyone(pool).await?;
        let rows = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM user_roles"
        )))
        .fetch_all(pool)
        .await?;
        Ok(rows
            .into_iter()
            .filter(|row| row.as_role().can(privileges, everyone.permissions))
            .collect())
    }

    pub async fn for_account(pool: &PgPool, account_id: i64) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM user_roles \
             WHERE id = (SELECT role_id FROM users WHERE account_id = $1)"
        )))
        .bind(account_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn user_ids(&self, pool: &PgPool) -> AppResult<Vec<i64>> {
        Ok(
            sqlx::query_scalar("SELECT id FROM users WHERE role_id = $1")
                .bind(self.id)
                .fetch_all(pool)
                .await?,
        )
    }

    pub async fn ordered(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM user_roles ORDER BY position DESC, id DESC"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn user_count(&self, pool: &PgPool) -> AppResult<i64> {
        Ok(
            sqlx::query_scalar("SELECT count(*) FROM users WHERE role_id = $1")
                .bind(self.id)
                .fetch_one(pool)
                .await?,
        )
    }

    pub async fn create_errors(
        pool: &PgPool,
        role: &NewUserRole,
        current_role: Option<&UserRole>,
    ) -> AppResult<Vec<String>> {
        let everyone = Self::everyone(pool).await?;
        Ok(validation_messages(
            &candidate_for_create(role),
            current_role,
            everyone.permissions,
            Dirty::default(),
        ))
    }

    pub async fn update_errors(
        &self,
        pool: &PgPool,
        changes: &UserRoleChanges,
        current_role: Option<&UserRole>,
    ) -> AppResult<Vec<String>> {
        let everyone = Self::everyone(pool).await?;
        let (candidate, dirty) = self.candidate_for_update(changes.clone());
        Ok(validation_messages(
            &candidate,
            current_role,
            everyone.permissions,
            dirty,
        ))
    }

    fn candidate_for_update(&self, changes: UserRoleChanges) -> (UserRole, Dirty) {
        let mut candidate = self.as_role();
        if let Some(value) = changes.name {
            candidate.name = value;
        }
        if let Some(value) = changes.permissions {
            candidate.permissions = value;
        }
        if let Some(value) = changes.position {
            candidate.position = value;
        }
        if let Some(value) = changes.highlighted {
            candidate.highlighted = value;
        }
        if let Some(value) = changes.color {
            candidate.color = value;
        }
        if let Some(value) = changes.collection_limit {
            candidate.collection_limit = value;
        }
        if let Some(value) = changes.require_2fa {
            candidate.require_2fa = value;
        }
        candidate.set_position();

        let dirty = Dirty {
            permissions: candidate.permissions != self.permissions,
            position: candidate.position != self.position,
            require_2fa: candidate.require_2fa != self.require_2fa,
        };
        (candidate, dirty)
    }

    pub async fn create(
        pool: &PgPool,
        mut role: NewUserRole,
        current_role: Option<&UserRole>,
    ) -> AppResult<Self> {
        let everyone = Self::everyone(pool).await?;
        let candidate = candidate_for_create(&role);
        validate_for_save(
            &candidate,
            current_role,
            everyone.permissions,
            Dirty::default(),
        )?;

        role.position = candidate.position;
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO user_roles \
                (name, permissions, position, highlighted, color, collection_limit, \
                 require_2fa, created_at, updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,now(),now()) RETURNING {COLUMNS}"
        )))
        .bind(role.name)
        .bind(role.permissions)
        .bind(role.position)
        .bind(role.highlighted)
        .bind(role.color)
        .bind(role.collection_limit)
        .bind(role.require_2fa)
        .fetch_one(pool)
        .await?)
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        changes: UserRoleChanges,
        current_role: Option<&UserRole>,
    ) -> AppResult<Self> {
        let everyone = Self::everyone(pool).await?;
        let (candidate, dirty) = self.candidate_for_update(changes);
        validate_for_save(&candidate, current_role, everyone.permissions, dirty)?;

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE user_roles SET name=$2, permissions=$3, position=$4, \
                highlighted=$5, color=$6, collection_limit=$7, require_2fa=$8, \
                updated_at=now() WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(candidate.name)
        .bind(candidate.permissions)
        .bind(candidate.position)
        .bind(candidate.highlighted)
        .bind(candidate.color)
        .bind(candidate.collection_limit)
        .bind(candidate.require_2fa)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM user_roles WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Dirty {
    permissions: bool,
    position: bool,
    require_2fa: bool,
}

fn candidate_for_create(role: &NewUserRole) -> UserRole {
    UserRole {
        id: None,
        name: role.name.clone(),
        permissions: role.permissions,
        position: role.position,
        highlighted: role.highlighted,
        color: role.color.clone(),
        collection_limit: role.collection_limit,
        require_2fa: role.require_2fa,
    }
}

pub const MODEL_NAME: &str = "user_role";

fn validate_for_save(
    candidate: &UserRole,
    current_role: Option<&UserRole>,
    everyone_permissions: i64,
    dirty: Dirty,
) -> AppResult<()> {
    let errors = validation_entries(candidate, current_role, everyone_permissions, dirty);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(crate::app::lib::validation_error_formatter::validation(
            &errors,
        ))
    }
}

fn validation_entries(
    candidate: &UserRole,
    current_role: Option<&UserRole>,
    everyone_permissions: i64,
    dirty: Dirty,
) -> Vec<crate::app::lib::validation_error_formatter::Entry> {
    let mut errors: Vec<crate::app::lib::validation_error_formatter::Entry> = candidate
        .validate(current_role, everyone_permissions)
        .into_iter()
        .map(|error| match error {
            Error::NameBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "name", "blank")
            }
            Error::ColorFormat => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "color", "invalid",
            ),
            Error::PositionRange => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "position", "in",
            )
            .with("count", format!("{}..{}", -POSITION_LIMIT, POSITION_LIMIT)),
            Error::CollectionLimitRange => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "collection_limit",
                "greater_than_or_equal_to",
            )
            .with("count", "0"),
            Error::PermissionsElevated => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "permissions_as_keys",
                "elevated",
            ),
            Error::PositionElevated => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "position", "elevated",
            ),
            Error::PermissionsDangerous => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "permissions_as_keys",
                "dangerous",
            ),
        })
        .collect();

    if let Some(current) = current_role {
        if current.id == candidate.id {
            if dirty.permissions {
                errors.push(crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "permissions_as_keys",
                    "own_role",
                ));
            }
            if dirty.position {
                errors.push(crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME, "position", "own_role",
                ));
            }
            if dirty.require_2fa && !candidate.administrator() {
                errors.push(crate::app::lib::validation_error_formatter::Entry::literal(
                    MODEL_NAME,
                    "require_2fa",
                    "own_role",
                    "cannot be changed with your current role",
                ));
            }
        }
    }

    errors
}

fn validation_messages(
    candidate: &UserRole,
    current_role: Option<&UserRole>,
    everyone_permissions: i64,
    dirty: Dirty,
) -> Vec<String> {
    let locale = crate::app::lib::validation_error_formatter::current_locale();
    validation_entries(candidate, current_role, everyone_permissions, dirty)
        .iter()
        .map(|entry| entry.full_message(&locale))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    NameBlank,
    ColorFormat,
    PositionRange,
    CollectionLimitRange,
    PermissionsElevated,
    PositionElevated,
    PermissionsDangerous,
}

fn is_css_color(value: &str) -> bool {
    let digits = value.strip_prefix('#').unwrap_or(value);

    matches!(digits.len(), 3 | 6) && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bits_are_distinct_powers_of_two_in_declaration_order() {
        let mut seen = 0i64;

        for (index, privilege) in Privilege::ALL.into_iter().enumerate() {
            assert_eq!(privilege.bit(), 1 << index, "{}", privilege.name());
            assert_eq!(
                seen & privilege.bit(),
                0,
                "duplicate bit for {}",
                privilege.name()
            );
            seen |= privilege.bit();
        }

        assert_eq!(seen, flags::all());
        assert_eq!(flags::all(), (1 << 23) - 1);
    }

    #[test]
    fn every_flag_belongs_to_exactly_one_category() {
        let mut covered = 0i64;

        for category in Category::ALL {
            assert_eq!(
                covered & category.bits(),
                0,
                "{category:?} overlaps another"
            );
            covered |= category.bits();
        }

        assert_eq!(covered, flags::all());
    }

    #[test]
    fn names_round_trip() {
        for privilege in Privilege::ALL {
            assert_eq!(Privilege::from_name(privilege.name()), Some(privilege));
        }

        assert_eq!(Privilege::from_name("INVITE_USERS"), None);
        assert_eq!(Privilege::from_name(" invite_users"), None);
        assert_eq!(Privilege::from_name("not_a_real_flag"), None);
    }

    fn role(id: Option<i64>, permissions: i64) -> UserRole {
        UserRole {
            id,
            permissions,
            ..UserRole::default()
        }
    }

    #[test]
    fn an_administrator_gets_every_permission() {
        let admin = role(Some(1), Privilege::Administrator.bit());

        assert_eq!(admin.computed_permissions(flags::NONE), flags::all());
        assert!(admin.can(&[Privilege::ManageUsers], flags::NONE));
    }

    #[test]
    fn the_admin_expansion_drops_bits_outside_the_known_range() {
        let exotic = role(Some(1), Privilege::Administrator.bit() | (1 << 62));
        assert_eq!(exotic.computed_permissions(flags::NONE), flags::all());

        let plain = role(Some(1), 1 << 62);
        assert_eq!(plain.computed_permissions(flags::NONE), 1 << 62);
    }

    #[test]
    fn the_nobody_role_has_nothing_even_with_the_admin_bit() {
        let nobody = role(None, flags::all());

        assert_eq!(nobody.computed_permissions(flags::all()), flags::NONE);
        assert!(!nobody.can(&[Privilege::Administrator], flags::all()));
        assert!(nobody.administrator());
    }

    #[test]
    fn the_everyone_role_is_not_expanded_but_is_inherited() {
        let everyone = role(Some(EVERYONE_ROLE_ID), Privilege::Administrator.bit());
        assert_eq!(
            everyone.computed_permissions(flags::NONE),
            Privilege::Administrator.bit()
        );

        let member = role(Some(1), Privilege::ViewFeeds.bit());
        assert_eq!(
            member.computed_permissions(Privilege::ManageUsers.bit()),
            Privilege::ViewFeeds.bit() | Privilege::ManageUsers.bit()
        );
    }

    #[test]
    fn an_unknown_privilege_only_raises_when_the_earlier_one_does_not_match() {
        let has = role(Some(1), Privilege::ManageReports.bit());
        let lacks = role(Some(1), flags::NONE);

        assert_eq!(
            has.can_by_name(&["manage_reports", "typo"], flags::NONE),
            Ok(true)
        );
        assert_eq!(
            lacks.can_by_name(&["manage_reports", "typo"], flags::NONE),
            Err(UnknownPrivilege("typo".to_owned()))
        );
        assert_eq!(
            has.can_by_name(&["typo", "manage_reports"], flags::NONE),
            Err(UnknownPrivilege("typo".to_owned()))
        );
        assert_eq!(has.can_by_name(&[], flags::NONE), Ok(false));
    }

    #[test]
    fn bypass_block_needs_position_highlight_and_moderation() {
        let lower = role(Some(2), flags::NONE);
        let mut moderator = UserRole {
            id: Some(1),
            position: 10,
            highlighted: true,
            permissions: Privilege::ManageReports.bit(),
            ..UserRole::default()
        };

        assert!(moderator.bypass_block(Some(&lower), flags::NONE));

        moderator.highlighted = false;
        assert!(!moderator.bypass_block(Some(&lower), flags::NONE));

        moderator.highlighted = true;
        moderator.permissions = Privilege::ManageSettings.bit();
        assert!(!moderator.bypass_block(Some(&lower), flags::NONE));

        moderator.permissions = Privilege::ManageReports.bit();
        moderator.position = -5;
        assert!(!moderator.bypass_block(Some(&lower), flags::NONE));

        moderator.position = 10;
        assert!(moderator.bypass_block(None, flags::NONE));
    }

    #[test]
    fn setting_keys_ignores_blanks_and_unknown_names() {
        let mut role = role(Some(1), flags::all());

        role.set_permissions_as_keys(&["invite_users", "", "   ", "not_a_real_flag"]);
        assert_eq!(role.permissions, Privilege::InviteUsers.bit());
        assert_eq!(role.permissions_as_keys(), vec!["invite_users"]);

        role.set_permissions_as_keys(&["\u{a0}"]);
        assert_eq!(role.permissions, flags::NONE);
    }

    #[test]
    fn css_colors_take_three_or_six_hex_digits() {
        for good in ["#fff", "fff", "#FFFFFF", "abc123", "#AbC"] {
            assert!(is_css_color(good), "{good}");
        }
        for bad in ["#ffff", "#fffff", "#ffffffff", "#gggggg", "#", "", "12"] {
            assert!(!is_css_color(bad), "{bad}");
        }
    }
}
