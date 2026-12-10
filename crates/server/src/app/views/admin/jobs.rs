//! The Jobs admin page: the native worker's queues and its scheduled, retry and dead sets.
//!
//! Deviation: upstream mounts Sidekiq's web UI at `/sidekiq`. Fastodon's worker is its own, so its
//! page is an admin page built from Mastodon's admin markup: heading tabs, dashboard counters, a
//! table and batch tables. Its text is English only, as Sidekiq's web UI is not in Mastodon's
//! locale files.

use crate::app::helpers::application_helper::material_symbol;
use crate::app::helpers::statuses_helper::nothing_here;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub const PATH: &str = "/admin/jobs";

/// The page's tabs: the queues overview and the three job sets.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Queues,
    Scheduled,
    Retries,
    Dead,
}

impl Tab {
    pub const ALL: [Self; 4] = [Self::Queues, Self::Scheduled, Self::Retries, Self::Dead];

    fn key(self) -> &'static str {
        match self {
            Self::Queues => "queues",
            Self::Scheduled => "scheduled",
            Self::Retries => "retries",
            Self::Dead => "dead",
        }
    }

    pub fn path(self) -> &'static str {
        match self {
            Self::Queues => PATH,
            Self::Scheduled => "/admin/jobs/scheduled",
            Self::Retries => "/admin/jobs/retries",
            Self::Dead => "/admin/jobs/dead",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Queues => "Queues",
            Self::Scheduled => "Scheduled",
            Self::Retries => "Retries",
            Self::Dead => "Dead",
        }
    }

    pub fn page_title(self) -> &'static str {
        match self {
            Self::Queues => "Jobs",
            Self::Scheduled => "Scheduled jobs",
            Self::Retries => "Retries",
            Self::Dead => "Dead jobs",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Queues => "list",
            Self::Scheduled => "hourglass",
            Self::Retries => "refresh",
            Self::Dead => "dangerous",
        }
    }

    /// The column a set's entries are dated by.
    fn when(self) -> &'static str {
        match self {
            Self::Queues | Self::Scheduled => "Runs",
            Self::Retries => "Next retry",
            Self::Dead => "Died",
        }
    }

    /// The action that puts a set's jobs back in their queues.
    pub fn requeue_label(self) -> &'static str {
        match self {
            Self::Queues | Self::Scheduled => "Run now",
            Self::Retries | Self::Dead => "Retry now",
        }
    }
}

/// The heading: the title, any actions beside it, and the tabs.
pub fn heading(assets: &Assets, current: Tab, actions: Option<&str>) -> String {
    let actions = actions
        .map(|actions| format!("<div class=\"content__heading__actions\">\n{actions}\n</div>\n"))
        .unwrap_or_default();
    let links: String = Tab::ALL
        .iter()
        .map(|tab| {
            let mut attributes = vec![("id".to_owned(), AttrValue::str(tab.key()))];
            if *tab == current {
                attributes.push((
                    "class".to_owned(),
                    AttrValue::str("selected simple-navigation-active-leaf"),
                ));
            }
            let name = format!(
                "{}{}",
                material_symbol(assets, tab.icon()),
                escape_once_html(tab.label())
            );
            action_view::link_to(Some(&Content::safe(name)), tab.path(), &attributes)
        })
        .collect();
    format!(
        "<div class=\"content__heading__row\">\n<h1>Jobs</h1>\n{actions}</div>\n\
         <div class=\"content__heading__tabs\">\n<div>{links}</div></div>\n"
    )
}

/// One queue's row in the overview table.
pub struct QueueRow<'a> {
    pub name: &'a str,
    pub size: &'a str,
    pub latency_seconds: f64,
}

pub struct Overview<'a> {
    pub worker_running: bool,
    pub processed: &'a str,
    pub failed: &'a str,
    pub enqueued: &'a str,
    /// The sizes of the scheduled, retry and dead sets.
    pub sets: [(Tab, &'a str); 3],
    pub queues: &'a [QueueRow<'a>],
}

fn counter(content: &str, label: &str, href: Option<&str>) -> String {
    let inner = format!(
        "{content}\n<div class=\"dashboard__counters__label\">{}</div>\n",
        escape_once_html(label)
    );
    match href {
        Some(href) => format!(
            "<div>\n<a href=\"{}\">\n{inner}</a>\n</div>\n",
            escape_once_html(href)
        ),
        None => format!("<div>\n<div>\n{inner}</div>\n</div>\n"),
    }
}

fn counter_num(number: &str) -> String {
    format!(
        "<div class=\"dashboard__counters__num\">{}</div>",
        escape_once_html(number)
    )
}

pub fn overview(view: &Overview<'_>) -> String {
    let mut counters = counter(
        &format!(
            "<div class=\"dashboard__counters__text\">{}</div>",
            if view.worker_running {
                "Running"
            } else {
                "Not running"
            }
        ),
        "Worker",
        None,
    );
    counters.push_str(&counter(&counter_num(view.processed), "Processed", None));
    counters.push_str(&counter(&counter_num(view.failed), "Failed", None));
    for (tab, size) in view.sets {
        counters.push_str(&counter(&counter_num(size), tab.label(), Some(tab.path())));
    }

    let mut rows = String::new();
    for queue in view.queues {
        rows.push_str(&format!(
            "<tr>\n<td><samp>{}</samp></td>\n<td>{}</td>\n<td>{}</td>\n</tr>\n",
            escape_once_html(queue.name),
            escape_once_html(queue.size),
            latency(queue.latency_seconds)
        ));
    }
    rows.push_str(&format!(
        "<tr>\n<td><strong>All queues</strong></td>\n<td><strong>{}</strong></td>\n<td></td>\n</tr>\n",
        escape_once_html(view.enqueued)
    ));

    format!(
        "<div class=\"dashboard__counters\">\n{counters}</div>\n\
         <div class=\"table-wrapper\">\n<table class=\"table\">\n<thead>\n<tr>\n\
         <th>Queue</th>\n<th>Enqueued</th>\n<th>Latency</th>\n</tr>\n</thead>\n\
         <tbody>\n{rows}</tbody>\n</table>\n</div>\n"
    )
}

/// How long the oldest job in a queue has waited.
fn latency(seconds: f64) -> String {
    if seconds <= 0.0 {
        "–".to_owned()
    } else if seconds < 60.0 {
        format!("{seconds:.1} s")
    } else if seconds < 3600.0 {
        format!("{} min", (seconds / 60.0).round() as u64)
    } else {
        format!("{:.1} h", seconds / 3600.0)
    }
}

/// One job in a set, as its batch-table row shows it.
pub struct JobRow<'a> {
    pub key: &'a str,
    pub class: &'a str,
    pub queue: &'a str,
    /// When the job runs, or died, as an ISO 8601 time and as the page shows it.
    pub at: Option<(&'a str, &'a str)>,
    pub retry_count: Option<i64>,
    pub error: Option<&'a str>,
    pub arguments: &'a str,
}

pub fn job_row(tab: Tab, row: &JobRow<'_>) -> String {
    let mut header = format!(
        "<samp>{}</samp>\n· {}",
        escape_once_html(row.class),
        escape_once_html(row.queue)
    );
    if let Some((iso8601, label)) = row.at {
        header.push_str(&format!(
            "\n· {} <time class=\"formatted\" datetime=\"{}\" title=\"{}\">{}</time>",
            escape_once_html(tab.when()),
            escape_once_html(iso8601),
            escape_once_html(label),
            escape_once_html(label)
        ));
    }
    if let Some(count) = row.retry_count {
        header.push_str(&format!(
            "\n· {count} {}",
            if count == 1 { "retry" } else { "retries" }
        ));
    }
    let error = row
        .error
        .filter(|error| !error.is_empty())
        .map(|error| format!("\n<br>\n{}", escape_once_html(error)))
        .unwrap_or_default();
    format!(
        "<div class=\"batch-table__row\">\n\
         <label class=\"batch-table__row__select batch-table__row__select--aligned batch-checkbox\">\n\
         <input type=\"checkbox\" name=\"key[]\" value=\"{}\" />\n</label>\n\
         <div class=\"batch-table__row__content pending-account\">\n\
         <div class=\"pending-account__header\">\n{header}{error}\n<br>\n<code>{}</code>\n</div>\n\
         </div>\n</div>\n",
        escape_once_html(row.key),
        escape_once_html(row.arguments)
    )
}

fn authenticity_token(token: &str) -> String {
    action_view::self_closing(
        "input",
        &[
            ("type".to_owned(), AttrValue::str("hidden")),
            ("name".to_owned(), AttrValue::str("authenticity_token")),
            ("value".to_owned(), AttrValue::str(token)),
        ],
    )
}

fn action_button(
    assets: &Assets,
    icon: &str,
    label: &str,
    commit: &str,
    confirm: Option<&str>,
) -> String {
    let mut attributes = vec![
        ("name".to_owned(), AttrValue::str("commit")),
        ("value".to_owned(), AttrValue::str(commit)),
        ("type".to_owned(), AttrValue::str("submit")),
        ("class".to_owned(), AttrValue::str("table-action-link")),
    ];
    if let Some(confirm) = confirm {
        attributes.push(("data-confirm".to_owned(), AttrValue::str(confirm)));
    }
    action_view::tag(
        "button",
        Some(&Content::safe(format!(
            "{}{}",
            material_symbol(assets, icon),
            escape_once_html(label)
        ))),
        &attributes,
    )
}

pub struct JobSet<'a> {
    pub tab: Tab,
    pub assets: &'a Assets,
    pub authenticity_token: &'a str,
    pub page: usize,
    pub rows: &'a [String],
    pub pagination: &'a str,
}

/// A set's jobs in a batch table, with the actions on the selected ones.
pub fn job_set(view: &JobSet<'_>) -> String {
    let actions = format!(
        "{}\n{}\n",
        action_button(
            view.assets,
            "refresh",
            view.tab.requeue_label(),
            "requeue",
            None
        ),
        action_button(
            view.assets,
            "close",
            "Delete",
            "delete",
            Some("Delete the selected jobs? This can't be undone.")
        ),
    );
    let body = if view.rows.is_empty() {
        format!(
            "{}\n",
            nothing_here(Some("nothing-here--under-tabs"), "There are no jobs here.")
        )
    } else {
        view.rows.concat()
    };
    format!(
        "<form action=\"{}\" accept-charset=\"UTF-8\" method=\"post\">{}{}\n\
         <div class=\"batch-table\">\n<div class=\"batch-table__toolbar\">\n\
         <label class=\"batch-table__toolbar__select batch-checkbox-all\">\n\
         <input type=\"checkbox\" name=\"batch_checkbox_all\" id=\"batch_checkbox_all\" />\n\
         </label>\n<div class=\"batch-table__toolbar__actions\">\n{actions}</div>\n</div>\n\
         <div class=\"batch-table__body\">\n{body}</div>\n</div>\n</form>\n{}\n",
        escape_once_html(view.tab.path()),
        authenticity_token(view.authenticity_token),
        action_view::hidden_field_tag("page", Some(&view.page.to_string())),
        view.pagination
    )
}

/// The heading's actions on every job in a set: one form each, as each asks its own question.
pub fn bulk_actions(tab: Tab, total: &str, token: &str) -> String {
    let form = |commit: &str, label: String, class: &str, confirm: String| {
        format!(
            "<form action=\"{}\" accept-charset=\"UTF-8\" method=\"post\">{}{}\n\
             <button name=\"commit\" value=\"{commit}\" type=\"submit\" class=\"{class}\" \
             data-confirm=\"{}\">{}</button>\n</form>",
            escape_once_html(tab.path()),
            authenticity_token(token),
            action_view::hidden_field_tag("confirm", Some("1")),
            escape_once_html(&confirm),
            escape_once_html(&label)
        )
    };
    let requeue = match tab {
        Tab::Retries | Tab::Dead => "Retry all",
        Tab::Queues | Tab::Scheduled => "Run all",
    };
    format!(
        "{}\n{}",
        form(
            "requeue_all",
            requeue.to_owned(),
            "button",
            format!("{requeue} {total} jobs now?")
        ),
        form(
            "delete_all",
            "Delete all".to_owned(),
            "button button-secondary button--destructive",
            format!("Delete all {total} jobs? This can't be undone.")
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latency_reads_in_the_largest_whole_unit() {
        assert_eq!(latency(0.0), "–");
        assert_eq!(latency(1.34), "1.3 s");
        assert_eq!(latency(150.0), "3 min");
        assert_eq!(latency(5400.0), "1.5 h");
    }
}
