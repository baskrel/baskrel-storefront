use crate::Result;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};
use toml_edit::DocumentMut;

/// Core's `scripts/check-store.sh` owns the comparison. This only forwards to it.
#[derive(clap::Args)]
pub struct Check {
    /// The candidate Core revision.
    revision: String,

    /// A Baskrel Core clone you trust that holds both revisions.
    #[arg(long, value_name = "DIR")]
    core: PathBuf,

    /// Your own cases, in addition to Core's. May be repeated.
    #[arg(long, value_name = "DIR")]
    cases: Vec<PathBuf>,

    /// Reviewed changes to accept.
    #[arg(long, value_name = "FILE")]
    expected: Option<PathBuf>,
}

/// The Core revision the shop's manifest pins.
fn pin(project: &Path) -> Result<String> {
    let manifest: DocumentMut = fs::read_to_string(project.join("Cargo.toml"))?.parse()?;
    let rev = |name| {
        manifest
            .get("dependencies")
            .and_then(|all| all.get(name))
            .and_then(|one| one.get("rev"))
            .and_then(|rev| rev.as_str())
            .filter(|rev| !rev.is_empty() && rev.bytes().all(|c| c.is_ascii_hexdigit()))
    };
    match (rev("baskrel-catalog"), rev("baskrel-values")) {
        (Some(catalog), Some(values)) if catalog == values => Ok(catalog.to_owned()),
        _ => Err("Pin baskrel-catalog and baskrel-values to one Baskrel Core revision.".into()),
    }
}

/// The script's output and exit code are the result, so neither is touched.
pub fn run(project: &Path, options: Check, non_interactive: bool) -> Result<ExitCode> {
    let script = options.core.join("scripts/check-store.sh");
    if !script.is_file() {
        return Err(format!("Expected Baskrel Core's script at {}.", script.display()).into());
    }
    let mut cmd = Command::new("bash");
    cmd.arg(script).current_dir(project);
    for cases in options.cases {
        cmd.arg("--cases").arg(cases);
    }
    if let Some(expected) = options.expected {
        cmd.arg("--expected").arg(expected);
    }
    cmd.arg(pin(project)?).arg(options.revision);
    if non_interactive {
        cmd.env("GIT_TERMINAL_PROMPT", "0").stdin(Stdio::null());
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(cmd.exec().into())
    }
    #[cfg(not(unix))]
    {
        // A check ended without a code did not finish.
        let code = cmd.status()?.code().and_then(|c| u8::try_from(c).ok());
        Ok(ExitCode::from(code.unwrap_or(2)))
    }
}
