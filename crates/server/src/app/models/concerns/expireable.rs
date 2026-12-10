use crate::vendor::ruby_string::is_blank;

pub fn expires(expires_at: Option<f64>) -> bool {
    expires_at.is_some()
}

pub fn expired(expires_at: Option<f64>, now: f64) -> bool {
    matches!(expires_at, Some(at) if at < now)
}

pub fn expires_in(expires_at: Option<f64>, created_at: f64) -> Option<i64> {
    expires_at.map(|at| (at - created_at) as i64)
}

pub fn expires_at_from_interval(interval: Option<&str>, now: f64) -> Option<f64> {
    match interval {
        Some(value) if !is_blank(value) => {
            Some(now + crate::vendor::ruby_coerce::to_i(value) as f64)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expires_at_from_interval_matches_present_semantics() {
        let now = 1_000.0;
        assert_eq!(expires_at_from_interval(None, now), None);
        assert_eq!(expires_at_from_interval(Some(""), now), None);
        assert_eq!(expires_at_from_interval(Some("   "), now), None);
        assert_eq!(expires_at_from_interval(Some("3600"), now), Some(4_600.0));
        assert_eq!(expires_at_from_interval(Some("x"), now), Some(now));
    }

    #[test]
    fn expired_and_expires_track_the_boundary() {
        assert!(!expires(None));
        assert!(expires(Some(5.0)));
        assert!(!expired(None, 10.0));
        assert!(expired(Some(9.0), 10.0));
        assert!(!expired(Some(10.0), 10.0));
    }
}
