use crate::app::views::application::card::{self, Card};
use crate::error::{AppError, AppResult};
use crate::AppState;

pub async fn render(
    state: &AppState,
    account_id: i64,
    compact: bool,
    autoplay: bool,
) -> AppResult<String> {
    let renderer = &state.runtime.renderer;
    let account = crate::models::account::find_by_id(state.reading(), account_id)
        .await?
        .ok_or(AppError::NotFound)?;

    let hosts = state.hosts();

    let url = renderer
        .ctx
        .uris
        .url_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
            crate::app::lib::inline_renderer::account_ref(&account),
        ))
        .unwrap_or_default();

    let emojis =
        crate::app::helpers::accounts_helper::account_custom_emojis(state, &account).await?;
    let display_name = crate::app::helpers::accounts_helper::custom_emojified_display_name(
        &account, &emojis, autoplay,
    );

    let acct = crate::app::helpers::accounts_helper::acct(
        account.domain.is_none(),
        &account.username,
        &account.pretty_acct(),
        &hosts.local_domain,
    );

    Ok(card::render(&Card {
        url: &url,
        compact,
        header_url: &account.header_original_url(&state.runtime.renderer.paperclip),
        avatar_url: &account.avatar_original_url(&state.runtime.renderer.paperclip),
        display_name: &display_name,
        acct: &acct,
        locked: account.locked,
        assets: &state.web.assets,
    }))
}
