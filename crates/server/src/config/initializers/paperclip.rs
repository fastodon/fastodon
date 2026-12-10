use crate::config::env::{self, Env, RailsEnv};
use crate::support::paperclip::attachment::{Options, Storage};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Client {
    Filesystem,
    S3(S3Client),
    Swift(SwiftClient),
    Azure(AzureClient),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct S3Client {
    pub region: String,
    pub bucket: Option<String>,
    pub access_key_id: Option<String>,
    pub secret_access_key: Option<String>,
    pub permission: Option<String>,
    pub endpoint: Option<String>,
    pub force_path_style: bool,
    pub multipart_threshold: i64,
    pub storage_class: Option<String>,
    pub open_timeout: i64,
    pub read_timeout: i64,
    pub retry_limit: i64,
    pub force_single_request: bool,
    pub checksum_mode: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwiftClient {
    pub username: Option<String>,
    pub project_id: Option<String>,
    pub tenant: Option<String>,
    pub password: Option<String>,
    pub auth_url: Option<String>,
    pub domain_name: String,
    pub region: Option<String>,
    pub temp_url_key: Option<String>,
    pub container: Option<String>,
    pub object_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AzureClient {
    pub account_name: Option<String>,
    pub access_key: Option<String>,
    pub container: Option<String>,
}

pub fn resolve_client(env: &Env) -> Client {
    fn integer(env: &Env, name: &str, default: &str) -> i64 {
        let raw = env::fetch(env, name, default);
        let sign = raw.starts_with('-');
        let digits = raw
            .trim_start_matches(['+', '-'])
            .chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>();
        let value = digits.parse::<i64>().unwrap_or(0);
        if sign {
            -value
        } else {
            value
        }
    }
    let get = |name| env::get(env, name).map(str::to_owned);

    if env::is_true(env, "S3_ENABLED") {
        let permission = env::fetch(env, "S3_PERMISSION", "public-read");
        Client::S3(S3Client {
            region: env::fetch(env, "S3_REGION", "us-east-1").to_owned(),
            bucket: get("S3_BUCKET"),
            access_key_id: get("AWS_ACCESS_KEY_ID"),
            secret_access_key: get("AWS_SECRET_ACCESS_KEY"),
            permission: (!permission.is_empty()).then(|| permission.to_owned()),
            endpoint: get("S3_ENDPOINT"),
            force_path_style: env::get(env, "S3_ENDPOINT").is_some()
                && !env::is_true(env, "S3_OVERRIDE_PATH_STYLE"),
            multipart_threshold: integer(env, "S3_MULTIPART_THRESHOLD", "15728640"),
            storage_class: get("S3_STORAGE_CLASS"),
            open_timeout: integer(env, "S3_OPEN_TIMEOUT", "5"),
            read_timeout: integer(env, "S3_READ_TIMEOUT", "5"),
            retry_limit: integer(env, "S3_RETRY_LIMIT", "0"),
            force_single_request: env::is_true(env, "S3_FORCE_SINGLE_REQUEST"),
            checksum_mode: env::is_true(env, "S3_ENABLE_CHECKSUM_MODE"),
        })
    } else if env::is_true(env, "SWIFT_ENABLED") {
        Client::Swift(SwiftClient {
            username: get("SWIFT_USERNAME"),
            project_id: get("SWIFT_PROJECT_ID"),
            tenant: get("SWIFT_TENANT"),
            password: get("SWIFT_PASSWORD"),
            auth_url: get("SWIFT_AUTH_URL"),
            domain_name: env::fetch(env, "SWIFT_DOMAIN_NAME", "default").to_owned(),
            region: get("SWIFT_REGION"),
            temp_url_key: get("SWIFT_TEMP_URL_KEY"),
            container: get("SWIFT_CONTAINER"),
            object_url: get("SWIFT_OBJECT_URL"),
        })
    } else if env::is_true(env, "AZURE_ENABLED") {
        Client::Azure(AzureClient {
            account_name: get("AZURE_STORAGE_ACCOUNT"),
            access_key: get("AZURE_STORAGE_ACCESS_KEY"),
            container: get("AZURE_CONTAINER_NAME"),
        })
    } else {
        Client::Filesystem
    }
}

pub const CSV_CONTENT_TYPES: [&str; 3] = ["text/plain", "text/csv", "application/csv"];

pub const IO_ADAPTERS: [&str; 9] = [
    "Paperclip::EmptyStringAdapter",
    "Paperclip::IdentityAdapter",
    "Paperclip::FileAdapter",
    "Paperclip::StringioAdapter",
    "Paperclip::NilAdapter",
    "Paperclip::AttachmentAdapter",
    "Paperclip::UploadedFileAdapter",
    "Paperclip::DataUriAdapter",
    "Paperclip::ResponseWithLimitAdapter",
];

const PATH: &str = ":prefix_url:class/:attachment/:id_partition/:style/:filename";

const GEM_URL: &str = "/system/:class/:attachment/:id_partition/:style/:filename";

const GEM_DEFAULT_URL: &str = "/:attachment/:style/missing.png";

const AZURE_GLOBAL_SUFFIX: &str = "core.windows.net";

pub fn resolve(env: &Env, rails_env: RailsEnv, rails_root: &str) -> Options {
    let mut options = Options {
        storage: Storage::Fog,
        path: PATH.to_owned(),
        url: GEM_URL.to_owned(),
        default_url: GEM_DEFAULT_URL.to_owned(),
        use_timestamp: false,
        escape_url: true,
        rails_root: rails_root.to_owned(),
        rails_env: rails_env.name().to_owned(),

        s3_protocol: String::new(),
        s3_host_name: String::new(),
        s3_host_alias: None,
        s3_bucket: None,
        s3_prefixes_in_alias: 0,

        fog_host: None,
        fog_storage_url: None,

        azure_protocol: String::new(),
        azure_host_alias: None,
        azure_prefixes_in_alias: 0,
        azure_account_name: None,
        azure_container: None,
        azure_host_suffix: AZURE_GLOBAL_SUFFIX.to_owned(),
    };

    if env::is_true(env, "S3_ENABLED") {
        let region = env::fetch(env, "S3_REGION", "us-east-1").to_owned();
        options.storage = Storage::S3;
        options.s3_protocol = env::fetch(env, "S3_PROTOCOL", "https").to_owned();
        options.s3_host_name = env::get(env, "S3_HOSTNAME")
            .map(str::to_owned)
            .unwrap_or_else(|| format!("s3-{region}.amazonaws.com"));
        options.s3_bucket = env::get(env, "S3_BUCKET").map(str::to_owned);

        if let Some(prefix) = env::get(env, "S3_KEY_PREFIX") {
            options.path = format!("{prefix}/{PATH}");
        }

        if env::get(env, "S3_ENDPOINT").is_some() {
            options.url = ":s3_path_url".to_owned();
        }
        if let Some(alias) =
            env::get(env, "S3_ALIAS_HOST").or_else(|| env::get(env, "S3_CLOUDFRONT_HOST"))
        {
            options.url = ":s3_alias_url".to_owned();
            options.s3_host_alias = Some(alias.to_owned());
        }
    } else if env::is_true(env, "SWIFT_ENABLED") {
        options.fog_host = env::get(env, "SWIFT_OBJECT_URL").map(str::to_owned);
    } else if env::is_true(env, "AZURE_ENABLED") {
        options.storage = Storage::Azure;
        options.azure_protocol = "https".to_owned();
        options.azure_account_name = env::get(env, "AZURE_STORAGE_ACCOUNT").map(str::to_owned);
        options.azure_container = env::get(env, "AZURE_CONTAINER_NAME").map(str::to_owned);
        if let Some(alias) = env::get(env, "AZURE_ALIAS_HOST") {
            options.url = ":azure_alias_url".to_owned();
            options.azure_host_alias = Some(alias.to_owned());
        }
    } else {
        let root = file_storage_root_path(env);
        options.storage = Storage::Filesystem;
        options.path = join_path(
            &root,
            ":prefix_path:class/:attachment/:id_partition/:style/:filename",
        );
        options.url = format!(
            "{}/{PATH}",
            env::fetch(env, "PAPERCLIP_ROOT_URL", "/system")
        );
    }

    apply_storage_rewrite(&mut options);
    options
}

fn join_path(root: &str, rest: &str) -> String {
    format!("{}/{}", root.trim_end_matches('/'), rest)
}

fn apply_storage_rewrite(options: &mut Options) {
    match options.storage {
        Storage::Filesystem => {}
        Storage::S3 => {
            if !(is_backend_url(&options.url, ":s3") || options.url == ":asset_host") {
                options.path =
                    strip_public_system_prefix(&options.path.replace(":url", &options.url), false);
                options.url = ":s3_path_url".to_owned();
            }
        }
        Storage::Fog => {
            if !is_backend_url(&options.url, ":fog") {
                options.path =
                    strip_public_system_prefix(&options.path.replace(":url", &options.url), true);
                options.url = ":fog_public_url".to_owned();
            }
        }
        Storage::Azure => {
            if !(is_backend_url(&options.url, ":azure") || options.url == ":asset_host") {
                options.path =
                    strip_public_system_prefix(&options.path.replace(":url", &options.url), false);
                options.url = ":azure_path_url".to_owned();
            }
        }
    }
}

fn is_backend_url(url: &str, prefix: &str) -> bool {
    url.starts_with(prefix) && url.ends_with("url") && !url.contains('\n')
}

fn strip_public_system_prefix(path: &str, with_trailing_slash: bool) -> String {
    let prefix = if with_trailing_slash {
        ":rails_root/public/system/"
    } else {
        ":rails_root/public/system"
    };
    path.strip_prefix(prefix).unwrap_or(path).to_owned()
}

pub fn gem_default_options() -> serde_json::Value {
    serde_json::json!({
        "convert_options": {},
        "default_style": ":original",
        "default_url": GEM_DEFAULT_URL,
        "escape_url": true,
        "restricted_characters": "#<Regexp>",
        "filename_cleaner": null,
        "hash_data": ":class/:attachment/:id/:style/:updated_at",
        "hash_digest": "SHA1",
        "interpolator": "#<Class Paperclip::Interpolations>",
        "only_process": [],
        "path": ":rails_root/public:url",
        "preserve_files": false,
        "processors": [":thumbnail"],
        "source_file_options": {},
        "storage": ":filesystem",
        "styles": {},
        "url": GEM_URL,
        "url_generator": "#<Class Paperclip::UrlGenerator>",
        "use_default_time_zone": true,
        "use_timestamp": true,
        "whiny": true,
        "validate_media_type": true,
        "adapter_options": { "hash_digest": "#<Class Digest::MD5>" },
        "check_validity_before_processing": true,
        "return_file_attributes_on_destroy": false,
    })
}

pub fn default_options(env: &Env) -> serde_json::Value {
    let mut options = gem_default_options();
    let map = options.as_object_mut().expect("object");
    let set = |map: &mut serde_json::Map<String, serde_json::Value>, key: &str, value| {
        map.insert(key.to_owned(), value);
    };

    set(map, "use_timestamp", serde_json::json!(false));
    set(map, "path", serde_json::json!(PATH));
    set(map, "storage", serde_json::json!(":fog"));

    if env::is_true(env, "S3_ENABLED") {
        let region = env::fetch(env, "S3_REGION", "us-east-1").to_owned();
        let protocol = env::fetch(env, "S3_PROTOCOL", "https").to_owned();
        let hostname = env::get(env, "S3_HOSTNAME")
            .map(str::to_owned)
            .unwrap_or_else(|| format!("s3-{region}.amazonaws.com"));

        if let Some(prefix) = env::get(env, "S3_KEY_PREFIX") {
            set(map, "path", serde_json::json!(format!("{prefix}/{PATH}")));
        }

        set(map, "storage", serde_json::json!(":s3"));
        set(map, "s3_protocol", serde_json::json!(protocol));
        set(map, "s3_host_name", serde_json::json!(hostname));

        let mut headers = serde_json::Map::new();
        headers.insert(
            "X-Amz-Multipart-Threshold".to_owned(),
            serde_json::json!(crate::vendor::ruby_coerce::to_i(env::fetch(
                env,
                "S3_MULTIPART_THRESHOLD",
                "15728640"
            ))),
        );
        headers.insert(
            "Cache-Control".to_owned(),
            serde_json::json!("public, max-age=315576000, immutable"),
        );
        if let Some(storage_class) = env::get(env, "S3_STORAGE_CLASS") {
            headers.insert(
                "X-Amz-Storage-Class".to_owned(),
                serde_json::json!(storage_class),
            );
        }
        set(map, "s3_headers", serde_json::Value::Object(headers));

        let permission = env::fetch(env, "S3_PERMISSION", "public-read");
        set(
            map,
            "s3_permissions",
            if permission.is_empty() {
                serde_json::json!("#<Proc>")
            } else {
                serde_json::json!(permission)
            },
        );
        set(map, "s3_region", serde_json::json!(region));
        set(
            map,
            "s3_credentials",
            serde_json::json!({
                "bucket": env::get(env, "S3_BUCKET"),
                "access_key_id": env::get(env, "AWS_ACCESS_KEY_ID"),
                "secret_access_key": env::get(env, "AWS_SECRET_ACCESS_KEY"),
            }),
        );

        let mut s3_options = serde_json::Map::new();
        s3_options.insert(
            "signature_version".to_owned(),
            serde_json::json!(env::fetch(env, "S3_SIGNATURE_VERSION", "v4")),
        );
        s3_options.insert(
            "http_open_timeout".to_owned(),
            serde_json::json!(crate::vendor::ruby_coerce::to_i(env::fetch(
                env,
                "S3_OPEN_TIMEOUT",
                "5"
            ))),
        );
        s3_options.insert(
            "http_read_timeout".to_owned(),
            serde_json::json!(crate::vendor::ruby_coerce::to_i(env::fetch(
                env,
                "S3_READ_TIMEOUT",
                "5"
            ))),
        );
        s3_options.insert("http_idle_timeout".to_owned(), serde_json::json!(5));
        s3_options.insert(
            "retry_limit".to_owned(),
            serde_json::json!(crate::vendor::ruby_coerce::to_i(env::fetch(
                env,
                "S3_RETRY_LIMIT",
                "0"
            ))),
        );
        if let Some(endpoint) = env::get(env, "S3_ENDPOINT") {
            s3_options.insert("endpoint".to_owned(), serde_json::json!(endpoint));
            s3_options.insert(
                "force_path_style".to_owned(),
                serde_json::json!(!env::is_true(env, "S3_OVERRIDE_PATH_STYLE")),
            );
            set(map, "url", serde_json::json!(":s3_path_url"));
        }
        set(map, "s3_options", serde_json::Value::Object(s3_options));

        if let Some(alias_host) =
            env::get(env, "S3_ALIAS_HOST").or_else(|| env::get(env, "S3_CLOUDFRONT_HOST"))
        {
            set(map, "url", serde_json::json!(":s3_alias_url"));
            set(map, "s3_host_alias", serde_json::json!(alias_host));
        }
    } else if env::is_true(env, "SWIFT_ENABLED") {
        set(
            map,
            "fog_credentials",
            serde_json::json!({
                "provider": "OpenStack",
                "openstack_username": env::get(env, "SWIFT_USERNAME"),
                "openstack_project_id": env::get(env, "SWIFT_PROJECT_ID"),
                "openstack_project_name": env::get(env, "SWIFT_TENANT"),
                "openstack_tenant": env::get(env, "SWIFT_TENANT"),
                "openstack_api_key": env::get(env, "SWIFT_PASSWORD"),
                "openstack_auth_url": env::get(env, "SWIFT_AUTH_URL"),
                "openstack_domain_name": env::fetch(env, "SWIFT_DOMAIN_NAME", "default"),
                "openstack_region": env::get(env, "SWIFT_REGION"),
                "openstack_cache_ttl": match env::get(env, "SWIFT_CACHE_TTL") {
                    Some(ttl) => serde_json::json!(ttl),
                    None => serde_json::json!(60),
                },
                "openstack_temp_url_key": env::get(env, "SWIFT_TEMP_URL_KEY"),
            }),
        );
        set(
            map,
            "fog_file",
            serde_json::json!({ "Cache-Control": "public, max-age=315576000, immutable" }),
        );
        set(
            map,
            "fog_directory",
            serde_json::json!(env::get(env, "SWIFT_CONTAINER")),
        );
        set(
            map,
            "fog_host",
            serde_json::json!(env::get(env, "SWIFT_OBJECT_URL")),
        );
        set(map, "fog_public", serde_json::json!(true));
    } else if env::is_true(env, "AZURE_ENABLED") {
        set(map, "storage", serde_json::json!(":azure"));
        set(
            map,
            "azure_options",
            serde_json::json!({ "protocol": "https" }),
        );
        set(
            map,
            "azure_credentials",
            serde_json::json!({
                "storage_account_name": env::get(env, "AZURE_STORAGE_ACCOUNT"),
                "storage_access_key": env::get(env, "AZURE_STORAGE_ACCESS_KEY"),
                "container": env::get(env, "AZURE_CONTAINER_NAME"),
            }),
        );
        if let Some(alias_host) = env::get(env, "AZURE_ALIAS_HOST") {
            set(map, "url", serde_json::json!(":azure_alias_url"));
            set(map, "azure_host_alias", serde_json::json!(alias_host));
        }
    } else {
        let root = file_storage_root_path(env);
        set(map, "storage", serde_json::json!(":filesystem"));
        set(
            map,
            "path",
            serde_json::json!(join_path(
                &root,
                ":prefix_path:class/:attachment/:id_partition/:style/:filename"
            )),
        );
        set(
            map,
            "url",
            serde_json::json!(format!(
                "{}/{PATH}",
                env::fetch(env, "PAPERCLIP_ROOT_URL", "/system")
            )),
        );
    }

    options
}

pub fn file_storage_root_path(env: &Env) -> String {
    env::get(env, "PAPERCLIP_ROOT_PATH")
        .map(str::to_owned)
        .unwrap_or_else(|| ":rails_root/public/system".to_owned())
}

pub fn asset_host_config(env: &Env, rails_env: RailsEnv) -> Option<String> {
    if rails_env.is_test() {
        return None;
    }
    env::presence(env, "CDN_HOST").map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::env::from_pairs as env;

    fn resolved(pairs: &[(&str, &str)]) -> Options {
        resolve(&env(pairs), RailsEnv::Test, "/srv/mastodon")
    }

    #[test]
    fn the_default_is_filesystem_under_public_system() {
        let options = resolved(&[]);
        assert_eq!(options.storage, Storage::Filesystem);
        assert_eq!(
            options.path,
            ":rails_root/public/system/:prefix_path:class/:attachment/:id_partition/:style/:filename"
        );
        assert_eq!(
            options.url,
            "/system/:prefix_url:class/:attachment/:id_partition/:style/:filename"
        );
        assert!(!options.use_timestamp);
        assert!(options.escape_url);
    }

    #[test]
    fn paperclip_root_env_moves_both_halves_independently() {
        let options = resolved(&[
            ("PAPERCLIP_ROOT_PATH", "/srv/media"),
            ("PAPERCLIP_ROOT_URL", "/media"),
        ]);
        assert_eq!(
            options.path,
            "/srv/media/:prefix_path:class/:attachment/:id_partition/:style/:filename"
        );
        assert_eq!(
            options.url,
            "/media/:prefix_url:class/:attachment/:id_partition/:style/:filename"
        );
    }

    #[test]
    fn s3_rewrites_the_url_to_the_path_builder_and_keeps_the_key_path() {
        let options = resolved(&[("S3_ENABLED", "true"), ("S3_BUCKET", "files.example")]);
        assert_eq!(options.storage, Storage::S3);
        assert_eq!(options.url, ":s3_path_url");
        assert_eq!(options.path, PATH);
        assert_eq!(options.s3_host_name, "s3-us-east-1.amazonaws.com");
    }

    #[test]
    fn an_s3_key_prefix_prepends_to_the_key_only() {
        let options = resolved(&[
            ("S3_ENABLED", "true"),
            ("S3_BUCKET", "files.example"),
            ("S3_KEY_PREFIX", "mastodon"),
        ]);
        assert_eq!(options.path, format!("mastodon/{PATH}"));
    }

    #[test]
    fn an_alias_host_beats_an_endpoint() {
        let options = resolved(&[
            ("S3_ENABLED", "true"),
            ("S3_BUCKET", "files.example"),
            ("S3_ENDPOINT", "https://minio.example"),
            ("S3_ALIAS_HOST", "media.example"),
        ]);
        assert_eq!(options.url, ":s3_alias_url");
        assert_eq!(options.s3_host_alias.as_deref(), Some("media.example"));
    }

    #[test]
    fn swift_keeps_fog_storage_and_takes_the_object_url_as_its_host() {
        let options = resolved(&[
            ("SWIFT_ENABLED", "true"),
            ("SWIFT_OBJECT_URL", "https://swift.example/v1/AUTH_x/c"),
        ]);
        assert_eq!(options.storage, Storage::Fog);
        assert_eq!(options.url, ":fog_public_url");
        assert_eq!(options.path, PATH);
    }

    #[test]
    fn azure_picks_the_path_builder_unless_an_alias_is_configured() {
        let options = resolved(&[("AZURE_ENABLED", "true"), ("AZURE_CONTAINER_NAME", "media")]);
        assert_eq!(options.url, ":azure_path_url");
        let aliased = resolved(&[
            ("AZURE_ENABLED", "true"),
            ("AZURE_CONTAINER_NAME", "media"),
            ("AZURE_ALIAS_HOST", "azmedia.example"),
        ]);
        assert_eq!(aliased.url, ":azure_alias_url");
    }

    #[test]
    fn s3_wins_over_swift_and_azure() {
        let options = resolved(&[
            ("S3_ENABLED", "true"),
            ("SWIFT_ENABLED", "true"),
            ("AZURE_ENABLED", "true"),
            ("S3_BUCKET", "b"),
        ]);
        assert_eq!(options.storage, Storage::S3);
    }

    #[test]
    fn client_configuration_preserves_sdk_inputs() {
        let configured = env(&[
            ("S3_ENABLED", "true"),
            ("S3_PERMISSION", ""),
            ("S3_ENDPOINT", "https://objects.example"),
            ("S3_OVERRIDE_PATH_STYLE", "true"),
            ("S3_MULTIPART_THRESHOLD", "12junk"),
            ("S3_STORAGE_CLASS", "STANDARD_IA"),
        ]);
        let Client::S3(client) = resolve_client(&configured) else {
            panic!("S3 client")
        };
        assert_eq!(client.permission, None);
        assert!(!client.force_path_style);
        assert_eq!(client.multipart_threshold, 12);
        assert_eq!(client.storage_class.as_deref(), Some("STANDARD_IA"));
    }
}
