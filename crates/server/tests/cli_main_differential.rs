use std::path::Path;
use std::process::Command;

fn fixture() -> serde_json::Value {
    serde_json::from_slice(
        &std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cli_main.json"))
            .unwrap(),
    )
    .unwrap()
}

fn tootctl(directory: &Path) -> Command {
    let link = directory.join("tootctl");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_mastodon"), &link).unwrap();
    let mut command = Command::new(link);
    command.env("RAILS_ENV", "test");
    command
}

#[test]
fn tootctl_main_version_aliases_and_command_descriptions_match_ruby() {
    let fixture = fixture();
    for argument in ["--version", "-v"] {
        let directory = tempfile::tempdir().unwrap();
        let output = tootctl(directory.path()).arg(argument).output().unwrap();
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            fixture["version"]
        );
    }
    let directory = tempfile::tempdir().unwrap();
    let output = tootctl(directory.path()).arg("--help").output().unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    for (command, description) in fixture["descriptions"].as_object().unwrap() {
        assert!(help.lines().any(|line| {
            line.trim_start().starts_with(command) && line.contains(description.as_str().unwrap())
        }));
    }
}

#[test]
fn tootctl_also_runs_as_a_mastodon_subcommand() {
    let output = Command::new(env!("CARGO_BIN_EXE_mastodon"))
        .env("RAILS_ENV", "test")
        .args(["tootctl", "--version"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        fixture()["version"]
    );
}
