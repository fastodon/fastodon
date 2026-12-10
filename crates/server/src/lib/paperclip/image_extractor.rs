use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandNotFound;

pub fn extract(input: &Path, output: &Path, ffmpeg_binary: &Path) -> Result<bool, CommandNotFound> {
    let mut command = Command::new(ffmpeg_binary);
    command
        .arg("-i")
        .arg(input)
        .arg("-loglevel")
        .arg("fatal")
        .arg("-y")
        .arg(output);

    match command.output() {
        Ok(result) if result.status.success() => Ok(std::fs::metadata(output)
            .map(|metadata| metadata.len() > 0)
            .unwrap_or(false)),
        Ok(_) => Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(CommandNotFound),
        Err(_) => Ok(false),
    }
}
