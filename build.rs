use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn main() -> Result<(), String> {
    const HELP_SOURCE: &str = "docs/HELP.md";
    println!("cargo:rerun-if-changed={HELP_SOURCE}");

    let out_dir = env::var_os("OUT_DIR").ok_or("Cargo did not set OUT_DIR")?;
    let mut pandoc = Command::new("pandoc")
        .args([
            "-s",
            "-f",
            "markdown",
            "-t",
            "man",
            "-M",
            "title=yomitore",
            "-M",
            "section=1",
            "-M",
            "header=ヘルプ",
            HELP_SOURCE,
        ])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not start pandoc: {error}"))?;

    let man_source = pandoc.stdout.take().ok_or("pandoc stdout was not piped")?;
    let formatted = Command::new("groff")
        // Render link labels and URLs as text for the TUI.
        .args(["-Kutf8", "-Tutf8", "-man", "-dAD=l", "-rHY=0", "-rU=0"])
        .env_remove("GROFF_NO_SGR")
        .env("GROFF_SGR", "1")
        .stdin(man_source)
        .output();
    let pandoc_status = pandoc.wait();

    let formatted = formatted.map_err(|error| format!("could not run groff: {error}"))?;
    let pandoc_status =
        pandoc_status.map_err(|error| format!("could not wait for pandoc: {error}"))?;
    if !formatted.status.success() {
        return Err(format!(
            "groff failed ({}): {}",
            formatted.status,
            String::from_utf8_lossy(&formatted.stderr).trim()
        ));
    }
    if !pandoc_status.success() {
        return Err(format!("pandoc failed ({pandoc_status})"));
    }

    let path = PathBuf::from(out_dir).join("help.txt");
    fs::write(&path, formatted.stdout)
        .map_err(|error| format!("could not write {}: {error}", path.display()))
}
