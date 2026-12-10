use mastodon::app::lib::content_security_policy::{CasOptions, Config, OmniauthProvider, SsoHost};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/content_security_policy.json")).expect("valid JSON")
}

fn opt<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    match &v[key] {
        Value::Null => None,
        other => Some(other.as_str().expect("env values are strings")),
    }
}

#[test]
fn matches_ruby() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());

    for case in cases {
        let label = case["label"].as_str().unwrap();
        let cfg_json = &case["config"];
        let env = &cfg_json["env"];

        let config = Config {
            web_domain: opt(cfg_json, "web_domain"),
            use_https: cfg_json["use_https"].as_bool().unwrap(),
            asset_host: opt(cfg_json, "asset_host"),
            s3_alias_host: opt(env, "S3_ALIAS_HOST"),
            s3_cloudfront_host: opt(env, "S3_CLOUDFRONT_HOST"),
            azure_alias_host: opt(env, "AZURE_ALIAS_HOST"),
            s3_hostname: opt(env, "S3_HOSTNAME"),
            swift_object_url: opt(env, "SWIFT_OBJECT_URL"),
            paperclip_root_url: opt(env, "PAPERCLIP_ROOT_URL"),
            extra_media_hosts: opt(env, "EXTRA_MEDIA_HOSTS"),
            ..Default::default()
        };

        let expected = &case["expected"];

        assert_eq!(
            config.base_host(),
            opt(expected, "base_host"),
            "[{label}] base_host"
        );
        assert_eq!(
            config.assets_host().as_deref(),
            opt(expected, "assets_host"),
            "[{label}] assets_host"
        );

        let want_media: Vec<&str> = expected["media_hosts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let got_media = config.media_hosts();
        assert_eq!(got_media, want_media, "[{label}] media_hosts");
    }
}

fn provider(spec: &Value) -> OmniauthProvider<'_> {
    let options = &spec["options"];
    match spec["provider"].as_str().unwrap() {
        "cas" => OmniauthProvider::Cas(CasOptions {
            url: options["url"].as_str(),
            host: options["host"].as_str(),
            port: options["port"].as_str(),
            ssl: options["ssl"].as_bool(),
        }),
        "saml" => OmniauthProvider::Saml {
            idp_sso_target_url: options["idp_sso_target_url"].as_str(),
        },
        "openid_connect" => OmniauthProvider::OpenidConnect {
            authorization_endpoint: options["client_options"]["authorization_endpoint"].as_str(),
            issuer: options["issuer"].as_str(),
        },
        other => panic!("unknown provider {other}"),
    }
}

#[test]
fn sso_host_matches_ruby() {
    let fixture = fixture();
    let cases = fixture["sso_cases"].as_array().unwrap();
    assert!(!cases.is_empty());

    let mut cas_rows = 0;

    for case in cases {
        let label = case["label"].as_str().unwrap();
        let providers: Vec<OmniauthProvider> = case["providers"]
            .as_array()
            .unwrap()
            .iter()
            .map(provider)
            .collect();
        let is_cas_gate_open = providers.len() == 1
            && matches!(providers[0], OmniauthProvider::Cas(_))
            && case["one_click_sso_login"] == "true"
            && case["omniauth_only"] == "true";

        let config = Config {
            web_domain: Some("host.example"),
            use_https: true,
            one_click_sso_login: case["one_click_sso_login"] == "true",
            omniauth_only: case["omniauth_only"] == "true",
            omniauth_providers: providers,
            ..Default::default()
        };

        let expected = &case["expected"];
        let raised = expected["raised"].as_str();
        let got = config.sso_host();

        if is_cas_gate_open {
            cas_rows += 1;
            assert_eq!(
                raised,
                Some("NoMethodError"),
                "[{label}] upstream no longer raises — CLAUDE.md D45 may be fixed upstream"
            );
            let want = match label {
                "cas_url" => SsoHost::Url("https://cas.example/cas".to_owned()),
                "cas_url_port" => SsoHost::Url("https://cas.example:8443/cas".to_owned()),
                "cas_url_http" => SsoHost::Url("http://cas.example/cas".to_owned()),
                "cas_host" => SsoHost::Url("https://cas.example".to_owned()),
                "cas_host_port_nossl" => SsoHost::Url("http://cas.example:8080".to_owned()),
                "cas_nothing" => SsoHost::None,
                other => panic!("unhandled CAS row {other}"),
            };
            assert_eq!(got, want, "[{label}] port cas_url");
            continue;
        }

        assert_eq!(raised, None, "[{label}] unexpected upstream raise");
        let want = match expected["sso_host"].as_str() {
            Some(url) => SsoHost::Url(url.to_owned()),
            None => SsoHost::None,
        };
        assert_eq!(got, want, "[{label}] sso_host");
    }

    assert!(cas_rows >= 5, "the CAS corpus lost its rows");
}

#[test]
fn oidc_without_an_endpoint_requires_discovery() {
    let config = Config {
        one_click_sso_login: true,
        omniauth_only: true,
        omniauth_providers: vec![OmniauthProvider::OpenidConnect {
            authorization_endpoint: None,
            issuer: Some("https://oidc.example"),
        }],
        ..Default::default()
    };
    assert_eq!(
        config.sso_host(),
        SsoHost::Discover {
            issuer: Some("https://oidc.example".to_owned())
        }
    );
}
