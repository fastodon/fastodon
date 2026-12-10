use std::collections::BTreeMap;
use std::io::{self, Write};

fn read(prompt: &str, default: Option<&str>, required: bool) -> io::Result<String> {
    loop {
        match default {
            Some(value) => print!("{prompt} [{value}]: "),
            None => print!("{prompt}: "),
        }
        io::stdout().flush()?;
        let mut value = String::new();
        io::stdin().read_line(&mut value)?;
        let value = value.trim().to_owned();
        if !value.is_empty() {
            return Ok(value);
        }
        if let Some(default) = default {
            return Ok(default.to_owned());
        }
        if !required {
            return Ok(String::new());
        }
        eprintln!("A value is required.");
    }
}

fn yes(prompt: &str, default: bool) -> io::Result<bool> {
    let suffix = if default { "Y/n" } else { "y/N" };
    loop {
        let answer = read(&format!("{prompt} ({suffix})"), None, false)?;
        if answer.is_empty() {
            return Ok(default);
        }
        match answer.to_ascii_lowercase().as_str() {
            "y" | "yes" => return Ok(true),
            "n" | "no" => return Ok(false),
            _ => eprintln!("Please answer yes or no."),
        }
    }
}

fn select(prompt: &str, options: &[&str]) -> io::Result<String> {
    println!("{prompt}");
    for (index, option) in options.iter().enumerate() {
        println!("  {}. {option}", index + 1);
    }
    loop {
        let value = read("Selection", None, true)?;
        if let Ok(index) = value.parse::<usize>() {
            if let Some(option) = index.checked_sub(1).and_then(|index| options.get(index)) {
                return Ok((*option).to_owned());
            }
        }
        if options.contains(&value.as_str()) {
            return Ok(value);
        }
        eprintln!("Invalid selection.");
    }
}

fn set(values: &mut Vec<(String, String)>, key: &str, value: impl ToString) {
    if let Some(existing) = values.iter_mut().find(|(name, _)| name == key) {
        existing.1 = value.to_string();
    } else {
        values.push((key.to_owned(), value.to_string()));
    }
}

fn environment(values: &[(String, String)]) -> crate::config::Env {
    values.iter().cloned().collect()
}

async fn compiled_assets_present(process: &crate::config::Env) -> bool {
    let root = crate::config::paths::rails_root(process);
    let vite = crate::vendor::vite_ruby::Config::resolve(
        process,
        crate::config::RailsEnv::Production,
        &root.to_string_lossy(),
    );
    for path in vite.known_manifest_paths() {
        if tokio::fs::metadata(path)
            .await
            .is_ok_and(|metadata| metadata.len() > 0)
        {
            return true;
        }
    }
    false
}

pub fn dotenv_escape(input: &str) -> String {
    if !input
        .chars()
        .any(|character| character.is_whitespace() || "#\\\"'$".contains(character))
    {
        return input.to_owned();
    }
    if !input.contains('\'') {
        return format!("'{input}'");
    }
    let double_disallowed = input
        .as_bytes()
        .windows(2)
        .any(|pair| pair[0] == b'\\' && matches!(pair[1], b'r' | b'n'));
    fn group_end(input: &str, start: usize) -> Option<usize> {
        if input.as_bytes().get(start) != Some(&b'(') {
            return None;
        }
        let mut index = start + 1;
        let mut items = 0;
        while index < input.len() {
            match input.as_bytes()[index] {
                b')' if items > 0 => return Some(index + 1),
                b')' => return None,
                b'(' => {
                    index = group_end(input, index)?;
                    items += 1;
                }
                _ => {
                    let character = input[index..].chars().next()?;
                    index += character.len_utf8();
                    items += 1;
                }
            }
        }
        None
    }
    let mut escaped = String::new();
    let bytes = input.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let character = input[index..].chars().next().unwrap_or_default();
        if matches!(character, '\\' | '"' | '\'') || double_disallowed && character.is_whitespace()
        {
            escaped.push('\\');
        }
        if character == '$'
            && (bytes.get(index + 1) != Some(&b'(') || group_end(input, index + 1).is_some())
        {
            escaped.push('\\');
        }
        escaped.push(character);
        index += character.len_utf8();
    }
    if double_disallowed {
        escaped
    } else {
        format!("\"{escaped}\"")
    }
}

pub fn generate_header(include_warning: bool, now: chrono::DateTime<chrono::Utc>) -> String {
    let mut value = format!("# Generated with mastodon:setup on {now}\n\n");
    if include_warning {
        value.push_str("# Some variables in this file will be interpreted differently whether you are\n# using docker-compose or not.\n\n");
    }
    value
}

async fn test_smtp(values: &[(String, String)], address: &str) -> crate::error::AppResult<()> {
    let mut env = environment(values);
    env.insert("RAILS_ENV".to_owned(), "production".to_owned());
    let domain = env
        .get("LOCAL_DOMAIN")
        .map(String::as_str)
        .unwrap_or_default();
    let config = crate::app::mailers::delivery::DeliveryConfig::from_env(&env, domain);
    let message = crate::app::mailers::delivery::build_message(
        &config,
        &crate::app::mailers::application_mailer::Metadata {
            to: address.to_owned(),
            subject: "Test".to_owned(),
            headers: BTreeMap::new(),
        },
        "Mastodon SMTP configuration works!".to_owned(),
        None,
    )
    .await?;
    crate::app::mailers::delivery::deliver(&config, message, false).await
}

pub async fn run(process: &crate::config::Env) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(domain) = crate::config::env::get(process, "LOCAL_DOMAIN") {
        eprintln!("It looks like you already configured Mastodon for domain '{domain}'.");
        eprintln!("Never re-run this task on an already-configured running server.");
        if !yes("Continue anyway?", false)? {
            eprintln!("Nothing saved. Bye!");
            return Ok(());
        }
    }
    let mut values = Vec::new();
    println!(
        "Your instance is identified by its domain name. Changing it afterward will break things."
    );
    let domain = loop {
        let domain = read("Domain name", None, true)?;
        if domain
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '.' | '-'))
        {
            break domain;
        }
        eprintln!("Invalid domain. If you intend to use unicode characters, enter punycode here");
    };
    let trademark_domain = crate::vendor::public_suffix::domain(&domain, true);
    if trademark_domain
        .as_deref()
        .is_some_and(|domain| domain.contains("masto") || domain.contains("mstdn"))
        && !yes(
            "The Mastodon name is a trademark and its use is restricted. Continue anyway?",
            false,
        )?
    {
        eprintln!("Nothing saved. Bye!");
        return Ok(());
    }
    set(&mut values, "LOCAL_DOMAIN", &domain);
    println!(
        "Single user mode disables registrations and redirects the landing page to your public profile."
    );
    set(
        &mut values,
        "SINGLE_USER_MODE",
        yes("Do you want to enable single user mode?", false)?,
    );
    set(
        &mut values,
        "SECRET_KEY_BASE",
        crate::vendor::secure_random::hex(64),
    );
    for key in [
        "ACTIVE_RECORD_ENCRYPTION_DETERMINISTIC_KEY",
        "ACTIVE_RECORD_ENCRYPTION_KEY_DERIVATION_SALT",
        "ACTIVE_RECORD_ENCRYPTION_PRIMARY_KEY",
    ] {
        set(
            &mut values,
            key,
            crate::vendor::secure_random::alphanumeric(32),
        );
    }
    let (vapid_private, vapid_public) = crate::vendor::webpush::generate_vapid_key_pair()?;
    set(&mut values, "VAPID_PRIVATE_KEY", vapid_private);
    set(&mut values, "VAPID_PUBLIC_KEY", vapid_public);
    let docker = yes("Are you using Docker to run Mastodon?", false)?;
    let mut database_works = false;
    loop {
        set(
            &mut values,
            "DB_HOST",
            read(
                "PostgreSQL host",
                Some(if docker { "db" } else { "/var/run/postgresql" }),
                true,
            )?,
        );
        set(
            &mut values,
            "DB_PORT",
            read("PostgreSQL port", Some("5432"), true)?,
        );
        set(
            &mut values,
            "DB_NAME",
            read(
                "Name of PostgreSQL database",
                Some(if docker {
                    "postgres"
                } else {
                    "mastodon_production"
                }),
                true,
            )?,
        );
        set(
            &mut values,
            "DB_USER",
            read(
                "Name of PostgreSQL user",
                Some(if docker { "postgres" } else { "mastodon" }),
                true,
            )?,
        );
        set(
            &mut values,
            "DB_PASS",
            read("Password of PostgreSQL user", None, false)?,
        );
        let mut env = environment(&values);
        env.insert("RAILS_ENV".to_owned(), "production".to_owned());
        let config = crate::config::database::DbConfig::resolve(
            &env,
            crate::config::RailsEnv::Production,
            crate::config::database::Role::Primary,
            false,
        );
        match crate::config::database::test_server_connection(&config).await {
            Ok(()) => {
                println!("Database configuration works! 🎆");
                database_works = true;
                break;
            }
            Err(error) => {
                eprintln!(
                    "Database connection could not be established with this configuration, try again.\n{error}"
                );
                if !yes("Try again?", true)? {
                    if !yes("Continue anyway?", false)? {
                        eprintln!("Nothing saved. Bye!");
                        return Ok(());
                    }
                    break;
                }
            }
        }
    }
    loop {
        set(
            &mut values,
            "REDIS_HOST",
            read(
                "Redis host",
                Some(if docker { "redis" } else { "localhost" }),
                true,
            )?,
        );
        set(
            &mut values,
            "REDIS_PORT",
            read("Redis port", Some("6379"), true)?,
        );
        set(
            &mut values,
            "REDIS_PASSWORD",
            read("Redis password", None, false)?,
        );
        let env = environment(&values);
        let config = crate::support::redis_configuration::Config::base_in(&env, false);
        match crate::config::redis::connect_with(&config).await {
            Ok(mut connection) => {
                let _: String = redis::cmd("PING").query_async(&mut connection).await?;
                println!("Redis configuration works! 🎆");
                break;
            }
            Err(error) => {
                eprintln!(
                    "Redis connection could not be established with this configuration, try again.\n{error}"
                );
                if !yes("Try again?", true)? {
                    if !yes("Continue anyway?", false)? {
                        eprintln!("Nothing saved. Bye!");
                        return Ok(());
                    }
                    break;
                }
            }
        }
    }
    if yes("Do you want to store uploaded files on the cloud?", false)? {
        set(&mut values, "S3_ENABLED", "true");
        set(&mut values, "S3_PROTOCOL", "https");
        let provider = select(
            "Provider",
            &[
                "DigitalOcean Spaces",
                "Amazon S3",
                "Wasabi",
                "Minio",
                "Google Cloud Storage",
                "Storj DCS",
            ],
        )?;
        match provider.as_str() {
            "DigitalOcean Spaces" => {
                let hostname = read("Space endpoint", Some("nyc3.digitaloceanspaces.com"), true)?;
                set(
                    &mut values,
                    "S3_BUCKET",
                    read("Space name", Some(&format!("files.{domain}")), true)?,
                );
                set(
                    &mut values,
                    "S3_REGION",
                    read("Space region", Some("nyc3"), true)?,
                );
                set(&mut values, "S3_HOSTNAME", &hostname);
                set(&mut values, "S3_ENDPOINT", format!("https://{hostname}"));
            }
            "Amazon S3" => {
                set(
                    &mut values,
                    "S3_BUCKET",
                    read("S3 bucket name", Some(&format!("files.{domain}")), true)?,
                );
                set(
                    &mut values,
                    "S3_REGION",
                    read("S3 region", Some("us-east-1"), true)?,
                );
                set(
                    &mut values,
                    "S3_HOSTNAME",
                    read("S3 hostname", Some("s3.us-east-1.amazonaws.com"), true)?,
                );
            }
            "Wasabi" => {
                set(&mut values, "S3_REGION", "us-east-1");
                set(&mut values, "S3_HOSTNAME", "s3.wasabisys.com");
                set(&mut values, "S3_ENDPOINT", "https://s3.wasabisys.com/");
                set(
                    &mut values,
                    "S3_BUCKET",
                    read("Wasabi bucket name", Some(&format!("files.{domain}")), true)?,
                );
            }
            "Google Cloud Storage" => {
                set(&mut values, "S3_HOSTNAME", "storage.googleapis.com");
                set(&mut values, "S3_ENDPOINT", "https://storage.googleapis.com");
                set(&mut values, "S3_MULTIPART_THRESHOLD", 50 * 1024 * 1024);
                set(
                    &mut values,
                    "S3_BUCKET",
                    read("GCS bucket name", Some(&format!("files.{domain}")), true)?,
                );
                set(
                    &mut values,
                    "S3_REGION",
                    read("GCS region", Some("us-west1"), true)?,
                );
            }
            "Minio" | "Storj DCS" => {
                let storj = provider == "Storj DCS";
                let endpoint = read(
                    if storj {
                        "Storj DCS endpoint URL"
                    } else {
                        "Minio endpoint URL"
                    },
                    storj.then_some("https://gateway.storjshare.io"),
                    true,
                )?;
                set(
                    &mut values,
                    "S3_REGION",
                    if storj { "global" } else { "us-east-1" },
                );
                set(
                    &mut values,
                    "S3_PROTOCOL",
                    if endpoint.starts_with("https") {
                        "https"
                    } else {
                        "http"
                    },
                );
                set(
                    &mut values,
                    "S3_HOSTNAME",
                    endpoint
                        .trim_start_matches("https://")
                        .trim_start_matches("http://"),
                );
                set(&mut values, "S3_ENDPOINT", endpoint);
                set(
                    &mut values,
                    "S3_BUCKET",
                    read(
                        if storj {
                            "Storj DCS bucket name"
                        } else {
                            "Minio bucket name"
                        },
                        Some(&format!("files.{domain}")),
                        true,
                    )?,
                );
            }
            _ => unreachable!(),
        }
        set(
            &mut values,
            "AWS_ACCESS_KEY_ID",
            read("Storage access key", None, true)?,
        );
        set(
            &mut values,
            "AWS_SECRET_ACCESS_KEY",
            read("Storage secret key", None, true)?,
        );
        if provider == "Storj DCS" {
            let key = read("Storj Linksharing access key", None, true)?;
            let bucket = environment(&values)
                .get("S3_BUCKET")
                .cloned()
                .unwrap_or_default();
            set(
                &mut values,
                "S3_ALIAS_HOST",
                format!("link.storjshare.io/raw/{key}/{bucket}"),
            );
        }
        if yes(
            "Do you want to access the uploaded files from your own domain?",
            false,
        )? {
            set(
                &mut values,
                "S3_ALIAS_HOST",
                read(
                    "Domain for uploaded files",
                    Some(&format!("files.{domain}")),
                    true,
                )?,
            );
        }
    }
    loop {
        if yes("Do you want to send e-mails from localhost?", false)? {
            set(&mut values, "SMTP_SERVER", "localhost");
            set(&mut values, "SMTP_PORT", 25);
            set(&mut values, "SMTP_AUTH_METHOD", "none");
            set(&mut values, "SMTP_OPENSSL_VERIFY_MODE", "none");
            set(&mut values, "SMTP_ENABLE_STARTTLS", "auto");
        } else {
            set(
                &mut values,
                "SMTP_SERVER",
                read("SMTP server", Some("smtp.mailgun.org"), true)?,
            );
            set(
                &mut values,
                "SMTP_PORT",
                read("SMTP port", Some("587"), true)?,
            );
            set(
                &mut values,
                "SMTP_LOGIN",
                read("SMTP username", None, false)?,
            );
            set(
                &mut values,
                "SMTP_PASSWORD",
                read("SMTP password", None, false)?,
            );
            set(
                &mut values,
                "SMTP_AUTH_METHOD",
                read("SMTP authentication", Some("plain"), true)?,
            );
            set(
                &mut values,
                "SMTP_OPENSSL_VERIFY_MODE",
                select(
                    "SMTP OpenSSL verify mode",
                    &["none", "peer", "client_once", "fail_if_no_peer_cert"],
                )?,
            );
            set(
                &mut values,
                "SMTP_ENABLE_STARTTLS",
                select("Enable STARTTLS", &["auto", "always", "never"])?,
            );
        }
        set(
            &mut values,
            "SMTP_FROM_ADDRESS",
            read(
                "E-mail address to send e-mails from",
                Some(&format!("Mastodon <notifications@{domain}>")),
                true,
            )?,
        );
        if !yes(
            "Send a test e-mail with this configuration right now?",
            false,
        )? {
            break;
        }
        let recipient = read("Send test e-mail to", None, true)?;
        match test_smtp(&values, &recipient).await {
            Ok(()) => break,
            Err(error) => {
                eprintln!("E-mail could not be sent with this configuration, try again.\n{error}");
                if !yes("Try again?", true)? {
                    if !yes("Continue anyway?", false)? {
                        eprintln!("Nothing saved. Bye!");
                        return Ok(());
                    }
                    break;
                }
            }
        }
    }
    // Deviation: upstream asks whether to check api.joinmastodon.org for updates. The check
    // is off by default here (see `DEFAULT_SOFTWARE_UPDATE_URL`), so there is nothing to ask.
    println!("This configuration will be written to .env.production");
    if !yes("Save configuration?", true)? {
        eprintln!("Nothing saved. Bye!");
        return Ok(());
    }
    let mut incompatible = false;
    let contents = values
        .iter()
        .map(|(key, value)| {
            let escaped = dotenv_escape(value);
            incompatible |= escaped != *value;
            format!("{key}={escaped}")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let rendered = format!(
        "{}{contents}\n",
        generate_header(incompatible, chrono::Utc::now())
    );
    tokio::fs::write(
        crate::config::paths::rails_root(process).join(".env.production"),
        &rendered,
    )
    .await?;
    if docker {
        println!(
            "Below is your configuration, save it to an .env.production file outside Docker:\n\n{rendered}"
        );
    }
    if yes("Prepare the database now?", true)? {
        let mut env = environment(&values);
        env.insert("RAILS_ENV".to_owned(), "production".to_owned());
        let config = crate::config::database::DbConfig::resolve(
            &env,
            crate::config::RailsEnv::Production,
            crate::config::database::Role::Primary,
            false,
        );
        let pool = match crate::config::database::connect(&config).await {
            Ok(pool) => pool,
            Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some("3D000") => {
                crate::config::database::create(&config).await?;
                crate::config::database::connect(&config).await?
            }
            Err(error) => return Err(error.into()),
        };
        let seed = !crate::db::has_migrated_with_env(&pool, &env).await?;
        crate::db::migrate_with_env(&pool, &env).await?;
        if seed {
            crate::db::seed(&pool).await?;
        }
        println!("Done!");
    }
    if !docker && !compiled_assets_present(process).await && yes("Compile the assets now?", true)? {
        let status = tokio::process::Command::new("bun")
            .args(["run", "build:production"])
            .current_dir(crate::config::paths::rails_root(process))
            .envs(values.iter().cloned())
            .status()
            .await?;
        if !status.success() {
            return Err("Compiling assets failed".into());
        }
    }
    println!("All done! You can now power on the Mastodon server 🐘");
    if database_works && yes("Do you want to create an admin user straight away?", false)? {
        let username = read("Username", Some("admin"), true)?;
        let email = read("E-mail", None, true)?;
        let executable = std::env::current_exe()?.with_file_name("tootctl");
        let status = tokio::process::Command::new(executable)
            .args([
                "accounts",
                "create",
                &username,
                "--email",
                &email,
                "--confirmed",
                "--approve",
                "--role",
                "Owner",
            ])
            .envs(values.iter().cloned())
            .env("RAILS_ENV", "production")
            .status()
            .await?;
        if !status.success() {
            return Err("Creating the admin user failed".into());
        }
        let mut env = environment(&values);
        env.insert("RAILS_ENV".to_owned(), "production".to_owned());
        let pool = crate::config::database::connect(&crate::config::database::DbConfig::resolve(
            &env,
            crate::config::RailsEnv::Production,
            crate::config::database::Role::Primary,
            false,
        ))
        .await?;
        let mut redis = crate::config::redis::connect_with(
            &crate::support::redis_configuration::Config::base_in(&env, false),
        )
        .await?;
        let settings = crate::app::services::activitypub_context::Settings::resolve(
            &env,
            crate::config::RailsEnv::Production,
        );
        crate::models::setting::write(
            &pool,
            &mut redis,
            &settings.prefix,
            "site_contact_username",
            &crate::vendor::psych::Value::Str(username),
        )
        .await?;
    }
    Ok(())
}
