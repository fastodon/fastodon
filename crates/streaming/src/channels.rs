use crate::errors::StreamingError;
use crate::utils::normalize_hashtag;

pub const PERMISSION_VIEW_FEEDS: u64 = 0x0000_0000_0010_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    System,
    User,
    UserNotification,
    List,
    Direct,
    Public,
    PublicMedia,
    PublicLocal,
    PublicLocalMedia,
    PublicRemote,
    PublicRemoteMedia,
    Hashtag,
    HashtagLocal,
}

impl Channel {
    pub const ALL: [Self; 13] = [
        Self::System,
        Self::User,
        Self::UserNotification,
        Self::List,
        Self::Direct,
        Self::Public,
        Self::PublicMedia,
        Self::PublicLocal,
        Self::PublicLocalMedia,
        Self::PublicRemote,
        Self::PublicRemoteMedia,
        Self::Hashtag,
        Self::HashtagLocal,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::UserNotification => "user:notification",
            Self::List => "list",
            Self::Direct => "direct",
            Self::Public => "public",
            Self::PublicMedia => "public:media",
            Self::PublicLocal => "public:local",
            Self::PublicLocalMedia => "public:local:media",
            Self::PublicRemote => "public:remote",
            Self::PublicRemoteMedia => "public:remote:media",
            Self::Hashtag => "hashtag",
            Self::HashtagLocal => "hashtag:local",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|channel| channel.as_str() == name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedKind {
    Hashtag,
    Public,
}

impl FeedKind {
    pub fn setting_vars(self) -> (&'static str, &'static str) {
        match self {
            Self::Hashtag => ("local_topic_feed_access", "remote_topic_feed_access"),
            Self::Public => ("local_live_feed_access", "remote_live_feed_access"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeedAccess {
    pub local_access: bool,
    pub remote_access: bool,
}

impl Default for FeedAccess {
    fn default() -> Self {
        Self {
            local_access: true,
            remote_access: true,
        }
    }
}

pub const DISABLED_SETTING_VALUE: &str = "--- disabled\n";

pub fn feed_access_from_rows(kind: FeedKind, rows: &[(String, String)]) -> FeedAccess {
    let (local_var, remote_var) = kind.setting_vars();
    let mut access = FeedAccess::default();

    for (var, value) in rows {
        if var == local_var {
            access.local_access = value != DISABLED_SETTING_VALUE;
        } else if var == remote_var {
            access.remote_access = value != DISABLED_SETTING_VALUE;
        }
    }

    access
}

pub trait ChannelBackend {
    fn feed_access(
        &self,
        kind: FeedKind,
        permissions: u64,
    ) -> impl std::future::Future<Output = Result<FeedAccess, String>>;

    fn authorize_list_access(
        &self,
        list_id: &str,
        account_id: &str,
    ) -> impl std::future::Future<Output = Result<(), StreamingError>>;
}

pub fn can_view_all_feeds(permissions: u64) -> bool {
    permissions & PERMISSION_VIEW_FEEDS != 0
}

pub fn is_in_scope(scopes: &[String], necessary_scopes: &[&str]) -> bool {
    scopes
        .iter()
        .any(|scope| necessary_scopes.contains(&scope.as_str()))
}

pub fn required_scopes(channel: Option<Channel>) -> [&'static str; 2] {
    if channel == Some(Channel::UserNotification) {
        ["read", "read:notifications"]
    } else {
        ["read", "read:statuses"]
    }
}

pub fn check_scopes(scopes: &[String], channel: Option<Channel>) -> Result<(), StreamingError> {
    if is_in_scope(scopes, &required_scopes(channel)) {
        Ok(())
    } else {
        Err(StreamingError::Authentication(
            "Access token does not have the required scopes".to_string(),
        ))
    }
}

pub fn channel_from_path(path: &str, only_media: bool) -> Option<Channel> {
    let media = |plain, media| Some(if only_media { media } else { plain });

    match path {
        "/api/v1/streaming/user" => Some(Channel::User),
        "/api/v1/streaming/user/notification" => Some(Channel::UserNotification),
        "/api/v1/streaming/public" => media(Channel::Public, Channel::PublicMedia),
        "/api/v1/streaming/public/local" => media(Channel::PublicLocal, Channel::PublicLocalMedia),
        "/api/v1/streaming/public/remote" => {
            media(Channel::PublicRemote, Channel::PublicRemoteMedia)
        }
        "/api/v1/streaming/hashtag" => Some(Channel::Hashtag),
        "/api/v1/streaming/hashtag/local" => Some(Channel::HashtagLocal),
        "/api/v1/streaming/direct" => Some(Channel::Direct),
        "/api/v1/streaming/list" => Some(Channel::List),
        _ => None,
    }
}

pub fn placeholders(len: usize, shift: usize) -> String {
    (0..len)
        .map(|i| format!("${}", i + 1 + shift))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn channels_for_user_stream(account_id: &str, scopes: &[String]) -> Vec<String> {
    let mut arr = vec![format!("timeline:{account_id}")];

    if is_in_scope(scopes, &["read", "read:notifications"]) {
        arr.push(format!("timeline:{account_id}:notifications"));
    }

    arr
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StreamParams {
    pub list: Option<String>,
    pub tag: Option<String>,
}

impl StreamParams {
    fn list(&self) -> Option<&str> {
        self.list.as_deref().filter(|list| !list.is_empty())
    }

    fn tag(&self) -> Option<&str> {
        self.tag.as_deref().filter(|tag| !tag.is_empty())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StreamOptions {
    pub needs_filtering: bool,
    pub filter_local: bool,
    pub filter_remote: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedChannel {
    pub channel: Channel,
    pub channel_ids: Vec<String>,
    pub options: StreamOptions,
}

async fn resolve_feed<B: ChannelBackend>(
    backend: &B,
    permissions: u64,
    channel: Channel,
    kind: FeedKind,
    channel_id: String,
) -> Result<ResolvedChannel, StreamingError> {
    let access = backend
        .feed_access(kind, permissions)
        .await
        .map_err(|err| {
            StreamingError::Internal(format!("Error getting feed access settings: {err}"))
        })?;

    Ok(ResolvedChannel {
        channel,
        channel_ids: vec![channel_id],
        options: StreamOptions {
            needs_filtering: true,
            filter_local: !access.local_access,
            filter_remote: !access.remote_access,
        },
    })
}

pub async fn channel_name_to_ids<B: ChannelBackend>(
    backend: &B,
    account_id: &str,
    scopes: &[String],
    permissions: u64,
    channel: Option<Channel>,
    params: &StreamParams,
) -> Result<ResolvedChannel, StreamingError> {
    let unknown = || StreamingError::Request("Unknown stream type".to_string());
    let channel = channel.ok_or_else(unknown)?;
    let resolve_feed = |kind: FeedKind, channel_id: String| {
        resolve_feed(backend, permissions, channel, kind, channel_id)
    };

    let simple = |channel_ids: Vec<String>| ResolvedChannel {
        channel,
        channel_ids,
        options: StreamOptions {
            needs_filtering: false,
            filter_local: false,
            filter_remote: false,
        },
    };

    match channel {
        Channel::User => Ok(simple(channels_for_user_stream(account_id, scopes))),
        Channel::UserNotification => {
            Ok(simple(vec![format!("timeline:{account_id}:notifications")]))
        }
        Channel::Public => resolve_feed(FeedKind::Public, "timeline:public".to_string()).await,
        Channel::PublicLocal => {
            resolve_feed(FeedKind::Public, "timeline:public:local".to_string()).await
        }
        Channel::PublicRemote => {
            resolve_feed(FeedKind::Public, "timeline:public:remote".to_string()).await
        }
        Channel::PublicMedia => {
            resolve_feed(FeedKind::Public, "timeline:public:media".to_string()).await
        }
        Channel::PublicLocalMedia => {
            resolve_feed(FeedKind::Public, "timeline:public:local:media".to_string()).await
        }
        Channel::PublicRemoteMedia => {
            resolve_feed(FeedKind::Public, "timeline:public:remote:media".to_string()).await
        }
        Channel::Direct => Ok(simple(vec![format!("timeline:direct:{account_id}")])),
        Channel::Hashtag => {
            let tag = params
                .tag()
                .ok_or_else(|| StreamingError::Request("Missing tag name parameter".to_string()))?;
            resolve_feed(
                FeedKind::Hashtag,
                format!("timeline:hashtag:{}", normalize_hashtag(tag)),
            )
            .await
        }
        Channel::HashtagLocal => {
            let tag = params
                .tag()
                .ok_or_else(|| StreamingError::Request("Missing tag name parameter".to_string()))?;
            resolve_feed(
                FeedKind::Hashtag,
                format!("timeline:hashtag:{}:local", normalize_hashtag(tag)),
            )
            .await
        }
        Channel::List => {
            let list = params.list().ok_or_else(|| {
                StreamingError::Request("Missing list name parameter".to_string())
            })?;

            backend
                .authorize_list_access(list, account_id)
                .await
                .map_err(|err| match err {
                    StreamingError::Authentication(_) => StreamingError::Authentication(
                        "Not authorized to stream this list".to_string(),
                    ),
                    other => other,
                })?;

            Ok(simple(vec![format!("timeline:list:{list}")]))
        }
        Channel::System => Err(unknown()),
    }
}

pub fn stream_name(channel: Channel, params: &StreamParams) -> Vec<String> {
    let parameter = match channel {
        Channel::List => params.list(),
        Channel::Hashtag | Channel::HashtagLocal => params.tag(),
        _ => None,
    };
    std::iter::once(channel.as_str())
        .chain(parameter)
        .map(str::to_string)
        .collect()
}

pub fn token_from_request(
    authorization: Option<&str>,
    query_access_token: Option<&str>,
    websocket_protocol: Option<&str>,
) -> Result<String, StreamingError> {
    let authorization = authorization.filter(|value| !value.is_empty());
    let access_token = query_access_token
        .filter(|value| !value.is_empty())
        .or(websocket_protocol.filter(|value| !value.is_empty()));

    match (authorization, access_token) {
        (None, None) => Err(StreamingError::Authentication(
            "Missing access token".to_string(),
        )),
        (Some(authorization), _) => Ok(authorization
            .strip_prefix("Bearer ")
            .unwrap_or(authorization)
            .to_string()),
        (None, Some(access_token)) => Ok(access_token.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestBackend {
        access: FeedAccess,
        authorized_list: Option<String>,
    }

    impl Default for TestBackend {
        fn default() -> Self {
            Self {
                access: FeedAccess::default(),
                authorized_list: Some("42".to_string()),
            }
        }
    }

    impl ChannelBackend for TestBackend {
        async fn feed_access(
            &self,
            _kind: FeedKind,
            permissions: u64,
        ) -> Result<FeedAccess, String> {
            if can_view_all_feeds(permissions) {
                return Ok(FeedAccess::default());
            }
            Ok(self.access)
        }

        async fn authorize_list_access(
            &self,
            list_id: &str,
            _account_id: &str,
        ) -> Result<(), StreamingError> {
            let requested = list_id.trim().parse::<i64>().ok();
            let authorized = self
                .authorized_list
                .as_deref()
                .and_then(|list| list.parse::<i64>().ok());
            if requested.is_some() && requested == authorized {
                Ok(())
            } else {
                Err(StreamingError::Authentication("List not found".to_string()))
            }
        }
    }

    fn scopes(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    async fn resolve(name: &str, params: &StreamParams) -> Result<ResolvedChannel, StreamingError> {
        channel_name_to_ids(
            &TestBackend::default(),
            "1234",
            &scopes(&["read"]),
            0,
            Channel::parse(name),
            params,
        )
        .await
    }

    #[test]
    fn maps_paths_to_channel_names() {
        assert_eq!(
            channel_from_path("/api/v1/streaming/user", false),
            Some(Channel::User)
        );
        assert_eq!(
            channel_from_path("/api/v1/streaming/user/notification", false),
            Some(Channel::UserNotification)
        );
        assert_eq!(
            channel_from_path("/api/v1/streaming/public", false),
            Some(Channel::Public)
        );
        assert_eq!(
            channel_from_path("/api/v1/streaming/public", true),
            Some(Channel::PublicMedia)
        );
        assert_eq!(
            channel_from_path("/api/v1/streaming/public/local", true),
            Some(Channel::PublicLocalMedia)
        );
        assert_eq!(
            channel_from_path("/api/v1/streaming/public/remote", false),
            Some(Channel::PublicRemote)
        );
        assert_eq!(channel_from_path("/api/v1/streaming/nope", false), None);
    }

    #[test]
    fn required_scopes_depend_on_the_channel() {
        assert_eq!(
            required_scopes(Some(Channel::UserNotification)),
            ["read", "read:notifications"]
        );
        assert_eq!(
            required_scopes(Some(Channel::User)),
            ["read", "read:statuses"]
        );
        assert_eq!(
            required_scopes(Some(Channel::Public)),
            ["read", "read:statuses"]
        );
        assert_eq!(required_scopes(None), ["read", "read:statuses"]);
    }

    #[test]
    fn check_scopes_accepts_read() {
        let user = Some(Channel::User);
        let notification = Some(Channel::UserNotification);
        assert!(check_scopes(&scopes(&["read"]), user).is_ok());
        assert!(check_scopes(&scopes(&["read:statuses"]), user).is_ok());
        assert!(check_scopes(&scopes(&["read:notifications"]), notification).is_ok());
        assert!(check_scopes(&scopes(&["read:statuses"]), notification).is_err());
        assert!(check_scopes(&scopes(&["write"]), user).is_err());
        assert!(check_scopes(&[], user).is_err());
    }

    #[test]
    fn user_stream_includes_notifications_only_with_scope() {
        assert_eq!(
            channels_for_user_stream("7", &scopes(&["read"])),
            vec!["timeline:7", "timeline:7:notifications"]
        );
        assert_eq!(
            channels_for_user_stream("7", &scopes(&["read:notifications"])),
            vec!["timeline:7", "timeline:7:notifications"]
        );
        assert_eq!(
            channels_for_user_stream("7", &scopes(&["read:statuses"])),
            vec!["timeline:7"]
        );
    }

    #[test]
    fn placeholders_are_one_indexed_and_shiftable() {
        assert_eq!(placeholders(3, 0), "$1, $2, $3");
        assert_eq!(placeholders(2, 2), "$3, $4");
        assert_eq!(placeholders(0, 0), "");
    }

    #[tokio::test]
    async fn resolves_simple_channels() {
        assert_eq!(
            resolve("user:notification", &StreamParams::default())
                .await
                .unwrap(),
            ResolvedChannel {
                channel: Channel::UserNotification,
                channel_ids: vec!["timeline:1234:notifications".to_string()],
                options: StreamOptions::default(),
            }
        );
        assert_eq!(
            resolve("direct", &StreamParams::default())
                .await
                .unwrap()
                .channel_ids,
            vec!["timeline:direct:1234"]
        );
    }

    #[tokio::test]
    async fn public_channels_need_filtering() {
        let resolved = resolve("public:local:media", &StreamParams::default())
            .await
            .unwrap();
        assert_eq!(resolved.channel_ids, vec!["timeline:public:local:media"]);
        assert!(resolved.options.needs_filtering);
        assert!(!resolved.options.filter_local);
        assert!(!resolved.options.filter_remote);
    }

    #[tokio::test]
    async fn disabled_feed_access_becomes_a_filter() {
        let backend = TestBackend {
            access: FeedAccess {
                local_access: false,
                remote_access: true,
            },
            ..Default::default()
        };
        let resolved = channel_name_to_ids(
            &backend,
            "1234",
            &scopes(&["read"]),
            0,
            Some(Channel::Public),
            &StreamParams::default(),
        )
        .await
        .unwrap();

        assert!(resolved.options.filter_local);
        assert!(!resolved.options.filter_remote);
    }

    #[tokio::test]
    async fn view_feeds_permission_bypasses_the_settings() {
        let backend = TestBackend {
            access: FeedAccess {
                local_access: false,
                remote_access: false,
            },
            ..Default::default()
        };
        let resolved = channel_name_to_ids(
            &backend,
            "1234",
            &scopes(&["read"]),
            PERMISSION_VIEW_FEEDS,
            Some(Channel::Public),
            &StreamParams::default(),
        )
        .await
        .unwrap();

        assert!(!resolved.options.filter_local);
        assert!(!resolved.options.filter_remote);
    }

    #[tokio::test]
    async fn hashtag_channels_normalize_the_tag() {
        let params = StreamParams {
            tag: Some("CaFé".to_string()),
            ..Default::default()
        };
        assert_eq!(
            resolve("hashtag", &params).await.unwrap().channel_ids,
            vec!["timeline:hashtag:cafe"]
        );
        assert_eq!(
            resolve("hashtag:local", &params).await.unwrap().channel_ids,
            vec!["timeline:hashtag:cafe:local"]
        );
    }

    #[tokio::test]
    async fn missing_parameters_are_request_errors() {
        assert_eq!(
            resolve("hashtag", &StreamParams::default())
                .await
                .unwrap_err(),
            StreamingError::Request("Missing tag name parameter".to_string())
        );
        assert_eq!(
            resolve("list", &StreamParams::default()).await.unwrap_err(),
            StreamingError::Request("Missing list name parameter".to_string())
        );
        let empty = StreamParams {
            tag: Some(String::new()),
            ..Default::default()
        };
        assert_eq!(
            resolve("hashtag", &empty).await.unwrap_err(),
            StreamingError::Request("Missing tag name parameter".to_string())
        );
    }

    #[tokio::test]
    async fn unknown_channels_are_request_errors() {
        assert_eq!(
            resolve("firehose", &StreamParams::default())
                .await
                .unwrap_err(),
            StreamingError::Request("Unknown stream type".to_string())
        );
    }

    #[tokio::test]
    async fn list_access_is_authorized() {
        let params = StreamParams {
            list: Some("42".to_string()),
            ..Default::default()
        };
        assert_eq!(
            resolve("list", &params).await.unwrap().channel_ids,
            vec!["timeline:list:42"]
        );

        let params = StreamParams {
            list: Some("0042".to_string()),
            ..Default::default()
        };
        assert_eq!(
            resolve("list", &params).await.unwrap().channel_ids,
            vec!["timeline:list:0042"]
        );

        let params = StreamParams {
            list: Some("99".to_string()),
            ..Default::default()
        };
        assert_eq!(
            resolve("list", &params).await.unwrap_err(),
            StreamingError::Authentication("Not authorized to stream this list".to_string())
        );
    }

    #[test]
    fn stream_names_carry_their_parameter() {
        let list = StreamParams {
            list: Some("42".to_string()),
            ..Default::default()
        };
        let tag = StreamParams {
            tag: Some("rust".to_string()),
            ..Default::default()
        };

        assert_eq!(stream_name(Channel::List, &list), vec!["list", "42"]);
        assert_eq!(stream_name(Channel::Hashtag, &tag), vec!["hashtag", "rust"]);
        assert_eq!(
            stream_name(Channel::HashtagLocal, &tag),
            vec!["hashtag:local", "rust"]
        );

        let mixed_case = StreamParams {
            tag: Some("CaFé".to_string()),
            ..Default::default()
        };
        assert_eq!(
            stream_name(Channel::Hashtag, &mixed_case),
            vec!["hashtag", "CaFé"]
        );

        assert_eq!(stream_name(Channel::User, &tag), vec!["user"]);
        assert_eq!(
            stream_name(Channel::List, &StreamParams::default()),
            vec!["list"]
        );
    }

    #[test]
    fn feed_access_rows_are_folded() {
        let rows = vec![
            (
                "local_live_feed_access".to_string(),
                DISABLED_SETTING_VALUE.to_string(),
            ),
            (
                "remote_live_feed_access".to_string(),
                "--- enabled\n".to_string(),
            ),
        ];
        assert_eq!(
            feed_access_from_rows(FeedKind::Public, &rows),
            FeedAccess {
                local_access: false,
                remote_access: true,
            }
        );
    }

    #[test]
    fn extracts_tokens_in_priority_order() {
        assert_eq!(
            token_from_request(Some("Bearer abc"), None, None).unwrap(),
            "abc"
        );
        assert_eq!(
            token_from_request(Some("Bearer abc"), Some("query"), None).unwrap(),
            "abc"
        );
        assert_eq!(
            token_from_request(None, Some("query"), None).unwrap(),
            "query"
        );
        assert_eq!(
            token_from_request(None, None, Some("proto")).unwrap(),
            "proto"
        );
        assert_eq!(
            token_from_request(None, Some("query"), Some("proto")).unwrap(),
            "query"
        );
    }

    #[test]
    fn only_a_leading_bearer_prefix_is_stripped() {
        assert_eq!(
            token_from_request(Some("Bearer Bearer abc"), None, None).unwrap(),
            "Bearer abc"
        );
        assert_eq!(
            token_from_request(Some("token Bearer abc"), None, None).unwrap(),
            "token Bearer abc"
        );
        assert_eq!(
            token_from_request(Some("bearer abc"), None, None).unwrap(),
            "bearer abc"
        );
    }

    #[test]
    fn a_missing_token_is_an_authentication_error() {
        assert_eq!(
            token_from_request(None, None, None).unwrap_err(),
            StreamingError::Authentication("Missing access token".to_string())
        );
    }
}
