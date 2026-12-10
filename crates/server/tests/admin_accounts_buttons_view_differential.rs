use std::collections::HashMap;

use mastodon::app::views::admin::accounts::buttons;

#[derive(serde::Deserialize)]
struct Case {
    body: String,
}

fn oracle() -> HashMap<String, Case> {
    serde_json::from_str(include_str!("fixtures/admin_accounts.json")).expect("fixture parses")
}

fn base() -> buttons::Buttons<'static> {
    buttons::Buttons {
        locale: "en",
        account_id: 4,
        local: true,
        suspended: false,
        deleted: false,
        suspension_origin_remote: false,
        deletion_date: None,
        user_approved: true,
        user_disabled: false,
        user_pending: false,
        user_confirmed: true,
        sensitized: false,
        silenced: false,
        memorial: false,
        can_unsuspend: true,
        can_redownload: true,
        can_destroy: true,
        can_warn: true,
        can_enable: true,
        can_disable: true,
        can_unsensitive: true,
        can_sensitive: true,
        can_unsilence: true,
        can_silence: true,
        can_approve: true,
        can_reject: true,
        can_confirm: true,
        can_suspend: true,
        can_memorialize: true,
    }
}

#[test]
fn account_buttons_match_the_haml_oracle() {
    let cases = oracle();
    assert_eq!(buttons::render(&base()), cases["buttons_local_active"].body);

    let mut pending = base();
    pending.account_id = 6;
    pending.user_approved = false;
    pending.user_pending = true;
    pending.user_confirmed = false;
    assert_eq!(
        buttons::render(&pending),
        cases["buttons_local_pending"].body
    );

    let mut remote = base();
    remote.account_id = 5;
    remote.local = false;
    assert_eq!(
        buttons::render(&remote),
        cases["buttons_remote_active"].body
    );

    let mut suspended = base();
    suspended.suspended = true;
    suspended.deletion_date = Some("Dec 14, 2023");
    assert_eq!(
        buttons::render(&suspended),
        cases["buttons_local_suspended"].body
    );

    let mut disabled = base();
    disabled.user_disabled = true;
    assert_eq!(
        buttons::render(&disabled),
        cases["buttons_local_disabled"].body
    );

    disabled.user_confirmed = false;
    assert_eq!(
        buttons::render(&disabled),
        cases["buttons_local_disabled_unconfirmed"].body
    );
}
