use sqlx::PgPool;

use crate::app::lib::text_formatter::{Account, Context};
use crate::error::AppResult;

pub struct PreloadedContext<'a> {
    routes: &'a crate::config::Routes,
    tag_manager: &'a crate::app::lib::tag_manager::TagManager,
    accounts: Vec<Account>,
}

impl<'a> PreloadedContext<'a> {
    pub fn new(
        routes: &'a crate::config::Routes,
        tag_manager: &'a crate::app::lib::tag_manager::TagManager,
        accounts: Vec<Account>,
    ) -> Self {
        Self {
            routes,
            tag_manager,
            accounts,
        }
    }

    pub async fn load(
        pool: &PgPool,
        routes: &'a crate::config::Routes,
        tag_manager: &'a crate::app::lib::tag_manager::TagManager,
        text: &str,
    ) -> AppResult<Self> {
        let mut accounts = Vec::new();
        for acct in crate::models::account::scan_mentions(text) {
            let (username, domain) = match acct.split_once('@') {
                Some((username, domain)) => (username.to_owned(), Some(domain.to_owned())),
                None => (acct.clone(), None),
            };
            let domain = domain.filter(|domain| !tag_manager.local_domain(Some(domain)));
            let Some(row) =
                crate::models::account::find_remote(pool, &username, domain.as_deref()).await?
            else {
                continue;
            };
            accounts.push(account_from_row(&row, routes));
        }
        Ok(Self::new(routes, tag_manager, accounts))
    }
}

pub fn account_from_row(
    row: &crate::models::account::AccountRow,
    routes: &crate::config::Routes,
) -> Account {
    Account {
        username: row.username.clone(),
        domain: row.domain.clone(),
        pretty_acct: match &row.domain {
            Some(domain) => format!(
                "{}@{}",
                row.username,
                crate::vendor::idna2003::to_unicode(domain)
            ),
            None => row.username.clone(),
        },
        url: row
            .url
            .clone()
            .unwrap_or_else(|| routes.account_url(&row.username)),
    }
}

impl Context for PreloadedContext<'_> {
    fn tag_url(&self, hashtag: &str) -> String {
        self.routes.tag_url(hashtag)
    }

    fn is_local_domain(&self, domain: Option<&str>) -> bool {
        self.tag_manager.local_domain(domain)
    }

    fn find_mention(&self, username: &str, domain: Option<&str>) -> Option<Account> {
        self.accounts
            .iter()
            .find(|account| {
                account.username.eq_ignore_ascii_case(username)
                    && match (&account.domain, domain) {
                        (None, None) => true,
                        (Some(left), Some(right)) => left.eq_ignore_ascii_case(right),
                        _ => self.tag_manager.local_domain(domain) && account.domain.is_none(),
                    }
            })
            .cloned()
    }
}
