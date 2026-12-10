pub const DEFAULT_LIMIT: i64 = 10;

pub const BASE_ACCOUNT_SCOPE: &str = "SELECT accounts.id FROM accounts \
     LEFT JOIN users ON users.account_id = accounts.id \
     WHERE (accounts.domain IS NOT NULL OR \
            (users.approved = TRUE AND users.confirmed_at IS NOT NULL)) \
       AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL \
       AND accounts.moved_to_account_id IS NULL \
       AND accounts.discoverable = TRUE \
       AND accounts.silenced_at IS NULL \
       AND accounts.memorial = FALSE \
       AND NOT EXISTS (SELECT 1 FROM follows \
             WHERE follows.target_account_id = accounts.id \
               AND follows.account_id = $1) \
       AND NOT EXISTS (SELECT 1 FROM follow_requests \
             WHERE follow_requests.target_account_id = accounts.id \
               AND follow_requests.account_id = $1) \
       AND accounts.id <> $1 \
       AND NOT EXISTS (SELECT 1 FROM follow_recommendation_mutes \
             WHERE follow_recommendation_mutes.target_account_id = accounts.id \
               AND follow_recommendation_mutes.account_id = $1) \
       AND accounts.id <> ALL($2) \
       AND (accounts.domain IS NULL OR accounts.domain <> ALL($3))";
