use crate::app::lib::tag_manager::TagManager;
use crate::config::route_recognition::{self, Params};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Routing,
    NotAShowAction,
    NotLocal,
    NotAStatus,
}

pub fn status_id(url: &str, tag_manager: &TagManager) -> Result<String, Error> {
    let params: Params = route_recognition::recognize_path(url, "GET").ok_or(Error::Routing)?;

    if params.get("action").map(String::as_str) != Some("show") {
        return Err(Error::NotAShowAction);
    }
    if !tag_manager.local_url(url) {
        return Err(Error::NotLocal);
    }
    if params.get("controller").map(String::as_str) != Some("statuses") {
        return Err(Error::NotAStatus);
    }
    params.get("id").cloned().ok_or(Error::NotAStatus)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag_manager() -> TagManager {
        TagManager::new("cb6e6126.ngrok.io", "cb6e6126.ngrok.io")
    }

    #[test]
    fn a_local_status_url_yields_its_id() {
        assert_eq!(
            status_id(
                "https://cb6e6126.ngrok.io/@alice/109252090389951942",
                &tag_manager()
            ),
            Ok("109252090389951942".to_owned())
        );
        assert_eq!(
            status_id(
                "https://cb6e6126.ngrok.io/users/alice/statuses/12345",
                &tag_manager()
            ),
            Ok("12345".to_owned())
        );
    }

    #[test]
    fn a_remote_url_is_rejected() {
        assert_eq!(
            status_id("https://other.example/@alice/12345", &tag_manager()),
            Err(Error::NotLocal)
        );
    }

    #[test]
    fn a_non_numeric_id_is_passed_through() {
        assert_eq!(
            status_id(
                "https://cb6e6126.ngrok.io/@alice/notanumber",
                &tag_manager()
            ),
            Ok("notanumber".to_owned())
        );
    }

    #[test]
    fn an_unrecognized_path_fails_the_action_guard_first() {
        assert_eq!(
            status_id("https://cb6e6126.ngrok.io/nope/nope/nope", &tag_manager()),
            Err(Error::NotAShowAction)
        );
        assert_eq!(status_id("not a url", &tag_manager()), Err(Error::Routing));
    }

    #[test]
    fn another_controllers_show_is_not_a_status() {
        assert_eq!(
            status_id("https://cb6e6126.ngrok.io/@alice", &tag_manager()),
            Err(Error::NotAStatus)
        );
    }
}
