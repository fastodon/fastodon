use crate::app::helpers::routing_helper::{self, AssetConfig};
use crate::app::lib::cache_buster::{self, CacheBuster};
use crate::app::lib::request::Environment;
use crate::app::lib::request_pool::RequestPool;
use crate::config::routes::Routes;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Asset(routing_helper::Error),
    Bust(cache_buster::Error),
}

pub async fn perform(
    cache_buster: CacheBuster,
    pool: &'static RequestPool,
    environment: &Environment,
    assets: &AssetConfig,
    routes: &Routes,
    date: &str,
    path: &str,
) -> Result<u16, Error> {
    let url = routing_helper::full_asset_url(path, assets, routes).map_err(Error::Asset)?;
    let environment = environment.clone();
    let date = date.to_owned();
    crate::app::lib::request::detached(move || cache_buster.bust(pool, &environment, &date, &url))
        .await
        .map_err(Error::Bust)
}
