#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub target_status: Option<i64>,
    pub sample_accounts: Vec<i64>,
}

#[derive(Debug, Clone, Copy)]
pub struct Presenter<'a> {
    grouped_notifications: &'a [Group],
    expand_accounts: Option<&'a str>,
}

impl<'a> Presenter<'a> {
    pub fn new(grouped_notifications: &'a [Group], expand_accounts: Option<&'a str>) -> Self {
        Self {
            grouped_notifications,
            expand_accounts,
        }
    }

    pub fn notification_groups(&self) -> &'a [Group] {
        self.grouped_notifications
    }

    pub fn statuses(&self) -> Vec<i64> {
        statuses(self.grouped_notifications)
    }

    pub fn accounts(&self) -> Vec<i64> {
        accounts(self.grouped_notifications, self.expand_accounts)
    }

    pub fn partial_accounts(&self) -> Vec<i64> {
        partial_accounts(self.grouped_notifications, self.expand_accounts)
    }
}

pub fn partial_avatars(expand_accounts: Option<&str>) -> bool {
    expand_accounts == Some("partial_avatars")
}

fn uniq(ids: impl IntoIterator<Item = i64>) -> Vec<i64> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for id in ids {
        if seen.insert(id) {
            out.push(id);
        }
    }
    out
}

pub fn statuses(groups: &[Group]) -> Vec<i64> {
    uniq(groups.iter().filter_map(|g| g.target_status))
}

pub fn accounts(groups: &[Group], expand_accounts: Option<&str>) -> Vec<i64> {
    if partial_avatars(expand_accounts) {
        uniq(
            groups
                .iter()
                .filter_map(|g| g.sample_accounts.first().copied()),
        )
    } else {
        uniq(
            groups
                .iter()
                .flat_map(|g| g.sample_accounts.iter().copied()),
        )
    }
}

pub fn partial_accounts(groups: &[Group], expand_accounts: Option<&str>) -> Vec<i64> {
    if !partial_avatars(expand_accounts) {
        return Vec::new();
    }
    let main = accounts(groups, expand_accounts);
    uniq(
        groups
            .iter()
            .flat_map(|g| g.sample_accounts.iter().skip(1).copied()),
    )
    .into_iter()
    .filter(|a| !main.contains(a))
    .collect()
}
