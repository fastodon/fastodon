pub fn requires_review(reviewed_at: Option<i64>) -> bool {
    reviewed_at.is_none()
}

pub fn is_reviewed(reviewed_at: Option<i64>) -> bool {
    reviewed_at.is_some()
}

pub fn requested_review(requested_review_at: Option<i64>) -> bool {
    requested_review_at.is_some()
}

pub fn requires_review_notification(
    reviewed_at: Option<i64>,
    requested_review_at: Option<i64>,
) -> bool {
    requires_review(reviewed_at) && !requested_review(requested_review_at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_needs_review_pending_and_not_yet_requested() {
        assert!(requires_review_notification(None, None));
        assert!(!requires_review_notification(None, Some(1)));
        assert!(!requires_review_notification(Some(1), None));
    }
}
