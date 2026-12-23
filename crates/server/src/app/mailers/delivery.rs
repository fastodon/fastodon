use std::time::Duration;

use lettre::address::Envelope;
use lettre::message::header::HeaderName;
use lettre::message::Mailbox;
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{Certificate, Tls, TlsParameters};
use lettre::transport::smtp::extension::ClientId;
use lettre::{AsyncSendmailTransport, AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
use mail_builder::headers::address::Address as BuilderAddress;
use mail_builder::headers::raw::Raw;
use mail_builder::mime::{BodyPart, MimePart};
use mail_builder::MessageBuilder;

use super::application_mailer::Metadata;
use crate::error::{AppError, AppResult};
use crate::support::mastodon::email_configuration_helper::{
    EnableStarttls, Env, ResolvedSmtpConfig, SmtpConfig, DEFAULT_CA_FILE,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeliveryMethod {
    Smtp,
    Sendmail,
    Test,
    Unsupported(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeliveryConfig {
    pub method: DeliveryMethod,
    pub from_address: String,
    pub reply_to: Option<String>,
    pub return_path: Option<String>,
    pub smtp: SmtpConfig,
    pub bulk_smtp: Option<ResolvedSmtpConfig>,
    pub premailer: crate::support::premailer_bundled_asset_strategy::Config,
}

#[derive(Debug, Clone)]
pub struct PreparedMessage {
    envelope: Envelope,
    formatted: Vec<u8>,
}

impl PreparedMessage {
    pub fn envelope(&self) -> &Envelope {
        &self.envelope
    }

    pub fn formatted(&self) -> &[u8] {
        &self.formatted
    }
}

impl DeliveryConfig {
    pub fn from_env(env: &Env, local_domain: &str) -> Self {
        let rails_env = crate::config::RailsEnv::from_env(env);
        let method = if rails_env.is_test() {
            DeliveryMethod::Test
        } else {
            match env
                .get("SMTP_DELIVERY_METHOD")
                .map(String::as_str)
                .unwrap_or("smtp")
            {
                "smtp" => DeliveryMethod::Smtp,
                "sendmail" => DeliveryMethod::Sendmail,
                value => DeliveryMethod::Unsupported(value.to_owned()),
            }
        };
        let bulk = SmtpConfig::from_env(env, "BULK_SMTP_", Some(local_domain));
        Self {
            method,
            from_address: env
                .get("SMTP_FROM_ADDRESS")
                .cloned()
                .unwrap_or_else(|| "notifications@localhost".to_owned()),
            reply_to: crate::config::env::presence(env, "SMTP_REPLY_TO").map(str::to_owned),
            return_path: crate::config::env::presence(env, "SMTP_RETURN_PATH").map(str::to_owned),
            smtp: SmtpConfig::from_env(env, "SMTP_", Some(local_domain)),
            bulk_smtp: bulk.address.as_ref().map(|_| bulk.convert()),
            premailer: crate::support::premailer_bundled_asset_strategy::Config::from_env(env),
        }
    }
}

pub async fn build_message(
    config: &DeliveryConfig,
    metadata: &Metadata,
    text: String,
    html: Option<String>,
) -> AppResult<PreparedMessage> {
    let from: Mailbox = parse(&config.from_address, "from address")?;
    let to: Mailbox = parse(&metadata.to, "recipient address")?;
    let mut builder = MessageBuilder::new();
    builder = if from.name.is_some() {
        builder.from(builder_address(&from))
    } else {
        builder.header("From", Raw::new(from.email.to_string()))
    };
    builder = if to.name.is_some() {
        builder.to(builder_address(&to))
    } else {
        builder.header("To", Raw::new(to.email.to_string()))
    };
    builder = builder
        .subject(metadata.subject.clone())
        .message_id(format!(
            "{}@{}",
            crate::vendor::secure_random::hex(16),
            from.email.domain()
        ));
    // A mail's own `reply_to:` replaces the default, as ActionMailer's `apply_defaults` does; a
    // blank one leaves the message without the header.
    let reply_to = match metadata.headers.get("Reply-To") {
        Some(reply_to) => Some(reply_to).filter(|value| !value.is_empty()),
        None => config.reply_to.as_ref(),
    };
    if let Some(reply_to) = reply_to {
        let reply_to: Mailbox = parse(reply_to, "reply-to address")?;
        builder = if reply_to.name.is_some() {
            builder.reply_to(builder_address(&reply_to))
        } else {
            builder.header("Reply-To", Raw::new(reply_to.email.to_string()))
        };
    }
    for (name, value) in metadata
        .headers
        .iter()
        .filter(|(name, _)| name.as_str() != "Reply-To")
    {
        let name = HeaderName::new_from_ascii(name.clone())
            .map_err(|error| AppError::Internal(error.to_string()))?;
        if value.contains(['\r', '\n']) {
            return Err(AppError::Internal(format!(
                "invalid value for mail header {name}"
            )));
        }
        builder = builder.header(name.to_string(), Raw::new(value.clone()));
    }
    let envelope_from = match &config.return_path {
        Some(return_path) => parse::<Mailbox>(return_path, "return-path address")?.email,
        None => from.email.clone(),
    };
    let envelope = Envelope::new(Some(envelope_from), vec![to.email])
        .map_err(|error| AppError::Internal(error.to_string()))?;
    let text = canonicalize(text);
    let text_is_ascii = text.is_ascii();
    let mut text = MimePart::new("text/plain", BodyPart::Text(text.into()));
    if text_is_ascii {
        text = text.transfer_encoding("7bit");
    }
    let body = match html {
        Some(html) => {
            let html = crate::support::premailer_bundled_asset_strategy::inline_detached(
                &config.premailer,
                &html,
            )
            .await
            .unwrap_or(html);
            MimePart::new(
                "multipart/alternative",
                vec![text, MimePart::new("text/html", canonicalize(html))],
            )
        }
        None => text,
    };
    let formatted = builder
        .body(body)
        .write_to_vec()
        .map_err(|error| AppError::Internal(error.to_string()))?;
    Ok(PreparedMessage {
        envelope,
        formatted,
    })
}

pub async fn deliver(
    config: &DeliveryConfig,
    message: PreparedMessage,
    use_bulk_delivery: bool,
) -> AppResult<()> {
    match &config.method {
        DeliveryMethod::Smtp => {
            let settings = if use_bulk_delivery {
                config
                    .bulk_smtp
                    .as_ref()
                    .cloned()
                    .unwrap_or_else(|| config.smtp.convert())
            } else {
                config.smtp.convert()
            };
            let timeout = read_timeout(&settings)?;
            let transport = smtp_transport(&settings, timeout).await?;
            // lettre times out only the connection: a server that stops answering, such as one
            // that expects TLS first, would hold the delivery and its worker forever. Mastodon's
            // `read_timeout` bounds each answer; here it bounds the few answers of a delivery.
            tokio::time::timeout(
                timeout,
                transport.send_raw(message.envelope(), message.formatted()),
            )
            .await
            .map_err(|_| {
                AppError::Internal(format!(
                    "SMTP delivery failed: no answer within {} seconds",
                    timeout.as_secs()
                ))
            })?
            .map_err(|error| AppError::Internal(format!("SMTP delivery failed: {error}")))?;
            Ok(())
        }
        DeliveryMethod::Sendmail => {
            AsyncSendmailTransport::<Tokio1Executor>::new()
                .send_raw(message.envelope(), message.formatted())
                .await
                .map_err(|error| {
                    AppError::Internal(format!("sendmail delivery failed: {error}"))
                })?;
            Ok(())
        }
        DeliveryMethod::Test => {
            test_delivery_store()
                .lock()
                .map_err(|_| AppError::Internal("test delivery store is unavailable".to_owned()))?
                .push(message);
            Ok(())
        }
        DeliveryMethod::Unsupported(method) => Err(AppError::Internal(format!(
            "unsupported mail delivery method: {method}"
        ))),
    }
}

fn test_delivery_store() -> &'static std::sync::Mutex<Vec<PreparedMessage>> {
    static DELIVERIES: std::sync::OnceLock<std::sync::Mutex<Vec<PreparedMessage>>> =
        std::sync::OnceLock::new();
    DELIVERIES.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

pub fn test_deliveries() -> Vec<PreparedMessage> {
    test_delivery_store()
        .lock()
        .map(|deliveries| deliveries.clone())
        .unwrap_or_default()
}

pub fn clear_test_deliveries() {
    if let Ok(mut deliveries) = test_delivery_store().lock() {
        deliveries.clear();
    }
}

fn read_timeout(config: &ResolvedSmtpConfig) -> AppResult<Duration> {
    Ok(Duration::from_secs(
        config
            .read_timeout
            .try_into()
            .map_err(|_| AppError::Internal("SMTP read timeout must not be negative".to_owned()))?,
    ))
}

async fn smtp_transport(
    config: &ResolvedSmtpConfig,
    timeout: Duration,
) -> AppResult<AsyncSmtpTransport<Tokio1Executor>> {
    let server = config
        .address
        .as_deref()
        .filter(|value| !value.is_empty())
        .unwrap_or("localhost");
    let mut builder = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(server)
        .tls(tls(config, server).await?)
        .timeout(Some(timeout));
    if let Some(port) = config.port {
        builder = builder.port(
            port.try_into()
                .map_err(|_| AppError::Internal(format!("invalid SMTP port: {port}")))?,
        );
    }
    if let Some(domain) = config.domain.as_ref().filter(|value| !value.is_empty()) {
        builder = builder.hello_name(ClientId::Domain(domain.clone()));
    }
    if let (Some(authentication), Some(username)) = (
        config.authentication.as_deref(),
        config.user_name.as_deref(),
    ) {
        let mechanism = match authentication {
            "plain" => Mechanism::Plain,
            "login" => Mechanism::Login,
            "xoauth2" => Mechanism::Xoauth2,
            value => {
                return Err(AppError::Internal(format!(
                    "unsupported SMTP authentication method: {value}"
                )));
            }
        };
        builder = builder
            .credentials(Credentials::new(
                username.to_owned(),
                config.password.clone().unwrap_or_default(),
            ))
            .authentication(vec![mechanism]);
    }
    Ok(builder.build())
}

async fn tls(config: &ResolvedSmtpConfig, server: &str) -> AppResult<Tls> {
    let direct = config.tls == Some(true) || config.ssl == Some(true);
    if !direct && config.enable_starttls == EnableStarttls::False {
        return Ok(Tls::None);
    }
    let mut builder = TlsParameters::builder(server.to_owned());
    if config.openssl_verify_mode.as_deref() == Some("none") {
        builder = builder
            .dangerous_accept_invalid_certs(true)
            .dangerous_accept_invalid_hostnames(true);
    } else {
        for certificate in root_certificates(&config.ca_file).await? {
            builder = builder.add_root_certificate(certificate);
        }
    }
    let parameters = builder
        .build()
        .map_err(|error| AppError::Internal(error.to_string()))?;
    if direct {
        Ok(Tls::Wrapper(parameters))
    } else if config.enable_starttls == EnableStarttls::Always {
        Ok(Tls::Required(parameters))
    } else {
        Ok(Tls::Opportunistic(parameters))
    }
}

async fn root_certificates(ca_file: &str) -> AppResult<Vec<Certificate>> {
    static CACHE: std::sync::LazyLock<
        std::sync::Mutex<std::collections::HashMap<String, Vec<Certificate>>>,
    > = std::sync::LazyLock::new(Default::default);
    if let Some(certificates) = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(ca_file)
    {
        return Ok(certificates.clone());
    }
    let pem = match tokio::fs::read(ca_file).await {
        Ok(pem) => pem,
        Err(error) if platform_store_stands_in(ca_file, &error) => return Ok(Vec::new()),
        Err(error) => {
            return Err(AppError::Internal(format!(
                "failed to read SMTP CA file {ca_file}: {error}"
            )))
        }
    };
    let certificates = openssl::x509::X509::stack_from_pem(&pem)
        .map_err(|error| AppError::Internal(error.to_string()))?
        .into_iter()
        .map(|certificate| {
            Certificate::from_pem(
                &certificate
                    .to_pem()
                    .map_err(|error| AppError::Internal(error.to_string()))?,
            )
            .map_err(|error| AppError::Internal(error.to_string()))
        })
        .collect::<AppResult<Vec<_>>>()?;
    CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(ca_file.to_owned(), certificates.clone());
    Ok(certificates)
}

/// Upstream's default CA file is where Debian keeps the system's certificates. Where it does not
/// exist (macOS, Windows, other distributions), the system's own store, which the TLS connection
/// trusts anyway, stands in for it. A file named in SMTP_CA_FILE must still be there.
fn platform_store_stands_in(ca_file: &str, error: &std::io::Error) -> bool {
    ca_file == DEFAULT_CA_FILE && error.kind() == std::io::ErrorKind::NotFound
}

fn parse<T: std::str::FromStr>(value: &str, name: &str) -> AppResult<T>
where
    T::Err: std::fmt::Display,
{
    value
        .parse()
        .map_err(|error| AppError::Internal(format!("invalid {name}: {error}")))
}

fn builder_address(mailbox: &Mailbox) -> BuilderAddress<'static> {
    BuilderAddress::new_address(mailbox.name.clone(), mailbox.email.to_string())
}

fn canonicalize(value: String) -> String {
    value
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_system_store_stands_in_for_a_missing_default_ca_file() {
        let missing = std::io::Error::from(std::io::ErrorKind::NotFound);
        assert!(platform_store_stands_in(DEFAULT_CA_FILE, &missing));
        assert!(!platform_store_stands_in("/srv/smtp-ca.pem", &missing));
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert!(!platform_store_stands_in(DEFAULT_CA_FILE, &denied));

        // Read where Debian has it, the system's store where it does not: never an error.
        assert!(root_certificates(DEFAULT_CA_FILE).await.is_ok());
        let directory = tempfile::tempdir().unwrap();
        let named = directory.path().join("missing.pem");
        assert!(root_certificates(named.to_str().unwrap()).await.is_err());
    }

    #[tokio::test]
    async fn a_server_that_never_answers_fails_the_delivery_in_time() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        // Accepts, then says nothing: as port 465 does to a client that waits for a greeting.
        let silent = tokio::spawn(async move {
            let (_socket, _) = listener.accept().await.unwrap();
            std::future::pending::<()>().await;
        });
        let env = [
            ("RAILS_ENV", "production"),
            ("SMTP_SERVER", "127.0.0.1"),
            ("SMTP_PORT", &port.to_string()),
            ("SMTP_ENABLE_STARTTLS", "never"),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
        let mut config = DeliveryConfig::from_env(&env, "example.test");
        assert_eq!(config.method, DeliveryMethod::Smtp);
        config.smtp.read_timeout = 1;
        let message = build_message(
            &config,
            &Metadata {
                to: "alice@example.test".to_owned(),
                subject: "Test".to_owned(),
                headers: Default::default(),
            },
            "body".to_owned(),
            None,
        )
        .await
        .unwrap();
        let delivery =
            tokio::time::timeout(Duration::from_secs(10), deliver(&config, message, false))
                .await
                .expect("the delivery hangs");
        assert!(delivery
            .unwrap_err()
            .to_string()
            .contains("no answer within 1 seconds"));
        silent.abort();
    }

    #[tokio::test]
    async fn test_environment_accumulates_deliveries() {
        let env = [("RAILS_ENV".to_owned(), "test".to_owned())]
            .into_iter()
            .collect();
        let config = DeliveryConfig::from_env(&env, "example.test");
        assert_eq!(config.method, DeliveryMethod::Test);
        let message = build_message(
            &config,
            &Metadata {
                to: "alice@example.test".to_owned(),
                subject: "Test".to_owned(),
                headers: Default::default(),
            },
            "body".to_owned(),
            None,
        )
        .await
        .unwrap();
        clear_test_deliveries();
        deliver(&config, message, false).await.unwrap();
        let deliveries = test_deliveries();
        assert_eq!(deliveries.len(), 1);
        assert!(String::from_utf8_lossy(deliveries[0].formatted()).contains("Subject: Test"));
        clear_test_deliveries();
    }
}
