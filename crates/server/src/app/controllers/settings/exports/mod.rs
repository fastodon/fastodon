//! `Settings::Exports::*Controller`: each serves one export through `ExportControllerConcern`.

macro_rules! export_controller {
    ($module:ident, $name:literal, $path:literal, $format:ident, $extension:literal,
     |$exported:ident, $state:ident| $data:expr) => {
        pub mod $module {
            use axum::extract::{ConnectInfo, State};
            use axum::http::HeaderMap;
            use axum::response::Response;
            use axum::routing::get;
            use axum::{Extension, Router};

            use crate::app::controllers::concerns::settings::export_controller_concern::{
                index as export, Format,
            };
            use crate::AppState;

            pub const CONTROLLER_NAME: &str = $name;

            pub fn routes() -> Router<AppState> {
                Router::new()
                    .route($path, get(index))
                    .route(concat!($path, ".", $extension), get(index))
            }

            pub async fn index(
                State(state): State<AppState>,
                peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
                headers: HeaderMap,
                env: crate::support::action_dispatch::request::RequestEnv,
            ) -> Response {
                let inner = state.clone();
                export(
                    &state,
                    peer.map(|Extension(ConnectInfo(peer))| peer),
                    &headers,
                    &env,
                    CONTROLLER_NAME,
                    Format::$format,
                    move |$exported| async move {
                        let $state = &inner;
                        $data.await
                    },
                )
                .await
            }
        }
    };
}

export_controller!(
    blocked_accounts_controller,
    "blocked_accounts",
    "/settings/exports/blocks",
    Csv,
    "csv",
    |exported, state| exported.to_blocked_accounts_csv(state.reading())
);
export_controller!(
    blocked_domains_controller,
    "blocked_domains",
    "/settings/exports/domain_blocks",
    Csv,
    "csv",
    |exported, state| exported.to_blocked_domains_csv(state.reading())
);
export_controller!(
    bookmarks_controller,
    "bookmarks",
    "/settings/exports/bookmarks",
    Csv,
    "csv",
    |exported, state| exported.to_bookmarks_csv(state.reading(), &state.runtime.renderer.ctx.uris)
);
export_controller!(
    custom_filters_controller,
    "custom_filters",
    "/settings/exports/custom_filters",
    Json,
    "json",
    |exported, state| exported
        .to_custom_filters_json(state.reading(), &state.runtime.renderer.ctx.uris)
);
export_controller!(
    following_accounts_controller,
    "following_accounts",
    "/settings/exports/follows",
    Csv,
    "csv",
    |exported, state| exported.to_following_accounts_csv(state.reading())
);
export_controller!(
    lists_controller,
    "lists",
    "/settings/exports/lists",
    Csv,
    "csv",
    |exported, state| exported.to_lists_csv(state.reading())
);
export_controller!(
    muted_accounts_controller,
    "muted_accounts",
    "/settings/exports/mutes",
    Csv,
    "csv",
    |exported, state| exported.to_muted_accounts_csv(state.reading())
);
