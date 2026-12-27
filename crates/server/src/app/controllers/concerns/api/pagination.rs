use axum::http::HeaderMap;

use crate::error::{AppError, AppResult};
use crate::models::concerns::paginable::Cursor;

pub const DEFAULT_STATUSES_LIMIT: i64 = 20;

pub const DEFAULT_ACCOUNTS_LIMIT: i64 = 40;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Params {
    pub limit: Option<String>,
    pub offset: Option<String>,
    pub max_id: Option<String>,
    pub since_id: Option<String>,
    pub min_id: Option<String>,
}

impl Params {
    pub fn from_query(raw: Option<&str>) -> Self {
        let mut params = Self::default();
        for (key, value) in query_pairs(raw) {
            match key.as_str() {
                "limit" => params.limit = Some(value),
                "offset" => params.offset = Some(value),
                "max_id" => params.max_id = Some(value),
                "since_id" => params.since_id = Some(value),
                "min_id" => params.min_id = Some(value),
                _ => {}
            }
        }
        params
    }

    pub fn limit(&self, default_limit: i64, max_limit: Option<i64>) -> i64 {
        let Some(raw) = self.limit.as_deref() else {
            return default_limit;
        };
        crate::vendor::ruby_coerce::to_i(raw)
            .abs()
            .min(max_limit.unwrap_or(default_limit * 2))
    }

    pub fn cursor(&self) -> Cursor {
        Cursor::new(
            self.max_id.as_deref().map(crate::vendor::ruby_coerce::to_i),
            self.since_id
                .as_deref()
                .map(crate::vendor::ruby_coerce::to_i),
            self.min_id.as_deref().map(crate::vendor::ruby_coerce::to_i),
        )
    }

    pub fn is_invalid(&self) -> bool {
        [self.limit.as_deref(), self.offset.as_deref()]
            .into_iter()
            .flatten()
            .any(|value| crate::vendor::ruby_coerce::to_i(value) < 0)
    }

    pub fn require_valid(&self) -> AppResult<()> {
        if self.is_invalid() {
            return Err(AppError::InvalidParameter(
                "Pagination values for `offset` and `limit` must be positive".to_owned(),
            ));
        }
        Ok(())
    }

    pub fn carried(&self) -> Vec<(String, String)> {
        self.limit
            .as_deref()
            .map(|limit| vec![("limit".to_owned(), limit.to_owned())])
            .unwrap_or_default()
    }
}

pub fn query_pairs(raw: Option<&str>) -> Vec<(String, String)> {
    raw.unwrap_or_default()
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let mut parts = pair.splitn(2, '=');
            (
                crate::vendor::rack::unescape(parts.next().unwrap_or_default()),
                crate::vendor::rack::unescape(parts.next().unwrap_or_default()),
            )
        })
        .collect()
}

/// The pairs of `raw` whose key is one of `keys`, in order.
pub fn carried(raw: Option<&str>, keys: &[&str]) -> Vec<(String, String)> {
    query_pairs(raw)
        .into_iter()
        .filter(|(key, _)| keys.contains(&key.as_str()))
        .collect()
}

pub fn param<'a>(pairs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// Every `name` or `name[]` value, in order.
pub fn list_param(pairs: &[(String, String)], name: &str) -> Vec<String> {
    let bracketed = format!("{name}[]");
    pairs
        .iter()
        .filter(|(key, _)| key == name || *key == bracketed)
        .map(|(_, value)| value.clone())
        .collect()
}

/// `Array(params[:id]).uniq.map(&:to_i)`: the distinct `id`/`id[]` values.
pub fn ids_param(raw: Option<&str>) -> Vec<i64> {
    let mut ids = Vec::new();
    for value in list_param(&query_pairs(raw), "id") {
        let id = crate::vendor::ruby_coerce::to_i(&value);
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

pub fn query_param(raw: Option<&str>, name: &str) -> Option<String> {
    query_pairs(raw)
        .into_iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

pub fn offset_param(raw: Option<&str>) -> i64 {
    query_param(raw, "offset").map_or(0, |value| crate::vendor::ruby_coerce::to_i(&value))
}

pub fn param_truthy(pairs: &[(String, String)], name: &str) -> bool {
    crate::vendor::active_model::truthy(param(pairs, name))
}

pub fn url_with(base: &str, params: &[(String, String)]) -> String {
    if params.is_empty() {
        return base.to_owned();
    }
    let mut pairs = params
        .iter()
        .map(|(key, value)| {
            format!(
                "{}={}",
                crate::vendor::hex::www_form_component(key),
                crate::vendor::hex::www_form_component(value)
            )
        })
        .collect::<Vec<_>>();
    pairs.sort();
    format!("{base}?{}", pairs.join("&"))
}

pub fn link_header(next_path: Option<&str>, prev_path: Option<&str>) -> Option<String> {
    let mut links = Vec::new();
    if let Some(next) = next_path {
        links.push(format!("<{next}>; rel=\"next\""));
    }
    if let Some(prev) = prev_path {
        links.push(format!("<{prev}>; rel=\"prev\""));
    }
    (!links.is_empty()).then(|| links.join(", "))
}

pub fn headers(next_path: Option<&str>, prev_path: Option<&str>) -> HeaderMap {
    let mut map = HeaderMap::new();
    if let Some(value) = link_header(next_path, prev_path) {
        if let Ok(value) = value.parse() {
            map.insert(axum::http::header::LINK, value);
        }
    }
    map
}

pub struct Window {
    pub next_path: Option<String>,
    pub prev_path: Option<String>,
}

impl Window {
    /// The `Link` header of this page.
    pub fn headers(&self) -> HeaderMap {
        headers(self.next_path.as_deref(), self.prev_path.as_deref())
    }
}

pub fn window(
    base_url: &str,
    params: &Params,
    ids: &[i64],
    limit: i64,
    min_id_for_prev: bool,
) -> Window {
    window_with(base_url, &params.carried(), ids, limit, min_id_for_prev)
}

pub fn window_with(
    base_url: &str,
    carried: &[(String, String)],
    ids: &[i64],
    limit: i64,
    min_id_for_prev: bool,
) -> Window {
    if ids.is_empty() {
        return Window {
            next_path: None,
            prev_path: None,
        };
    }

    let continues = ids.len() as i64 == limit;
    let next_path = continues.then(|| {
        let mut params = carried.to_vec();
        params.push(("max_id".to_owned(), ids[ids.len() - 1].to_string()));
        url_with(base_url, &params)
    });

    let mut prev = carried.to_vec();
    prev.push((
        if min_id_for_prev {
            "min_id"
        } else {
            "since_id"
        }
        .to_owned(),
        ids[0].to_string(),
    ));

    Window {
        next_path,
        prev_path: Some(url_with(base_url, &prev)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_is_clamped_to_twice_the_default() {
        let params = Params {
            limit: Some("500".to_owned()),
            ..Params::default()
        };
        assert_eq!(params.limit(20, None), 40);
        assert_eq!(params.limit(20, Some(80)), 80);
    }

    #[test]
    fn a_negative_limit_is_read_as_its_absolute_value_but_still_rejected() {
        let params = Params {
            limit: Some("-5".to_owned()),
            ..Params::default()
        };
        assert_eq!(params.limit(20, None), 5);
        assert!(params.is_invalid());
    }

    #[test]
    fn the_next_link_is_only_offered_on_a_full_page() {
        let params = Params::default();
        let full = window("https://x/api/v1/blocks", &params, &[9, 8, 7], 3, false);
        assert_eq!(
            full.next_path.as_deref(),
            Some("https://x/api/v1/blocks?max_id=7")
        );
        assert_eq!(
            full.prev_path.as_deref(),
            Some("https://x/api/v1/blocks?since_id=9")
        );

        let partial = window("https://x/api/v1/blocks", &params, &[9, 8], 3, false);
        assert!(partial.next_path.is_none());
        assert!(partial.prev_path.is_some());
    }

    #[test]
    fn an_empty_page_carries_no_links() {
        let empty = window("https://x/api/v1/blocks", &Params::default(), &[], 3, false);
        assert!(empty.next_path.is_none());
        assert!(empty.prev_path.is_none());
        assert!(link_header(None, None).is_none());
    }
}
