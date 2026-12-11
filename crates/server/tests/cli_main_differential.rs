use std::path::Path;
use std::process::Command;

fn fixture() -> serde_json::Value {
    serde_json::from_slice(
        &std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cli_main.json"))
            .unwrap(),
    )
    .unwrap()
}

fn mastodon() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mastodon"));
    command.env("RAILS_ENV", "test");
    command
}

#[test]
fn version_aliases_and_admin_command_descriptions_match_ruby() {
    let fixture = fixture();
    for argument in ["--version", "-v"] {
        let output = mastodon().arg(argument).output().unwrap();
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            fixture["version"]
        );
    }
    let output = mastodon().arg("--help").output().unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    for (command, description) in fixture["descriptions"].as_object().unwrap() {
        assert!(help.lines().any(|line| {
            line.trim_start().starts_with(command) && line.contains(description.as_str().unwrap())
        }));
    }
}

#[test]
fn bare_mastodon_lists_every_command() {
    let output = mastodon().output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let help = String::from_utf8(output.stderr).unwrap();
    for command in [
        "web",
        "streaming",
        "worker",
        "setup",
        "db-setup",
        "migrate",
        "accounts",
    ] {
        assert!(help
            .lines()
            .any(|line| line.trim_start().starts_with(&format!("{command} "))));
    }
}
