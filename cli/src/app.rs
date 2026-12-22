use crate::Result;
use serde_json::{Value, json};
use std::{
    ffi::OsStr,
    path::Path,
    process::{Command, Stdio},
};

/// The generated application owns the import rules, checkout and database.
pub struct App {
    pub non_interactive: bool,
}

impl App {
    fn command(&self, project: &Path) -> Command {
        let mut cmd = Command::new("cargo");
        cmd.args(["+stable", "run", "--locked", "--"])
            .current_dir(project);
        if self.non_interactive {
            cmd.env("GIT_TERMINAL_PROMPT", "0").stdin(Stdio::null());
        }
        cmd
    }

    pub fn inspect(&self, project: &Path, args: &[&OsStr]) -> Result<Value> {
        let output = self
            .command(project)
            .env("CARGO_TERM_QUIET", "true")
            .args(args)
            .output()
            .map_err(|e| format!("Check that stable Rust is installed with rustup. {e}"))?;
        if !output.status.success() {
            let reason = String::from_utf8_lossy(&output.stderr);
            return Err(format!("Store check failed. {}", reason.trim()).into());
        }
        let report: Value = serde_json::from_slice(&output.stdout)
            .map_err(|e| format!("The store returned an invalid check result. {e}"))?;
        if report["ok"] != true || !report["products"].is_u64() {
            return Err("The store did not verify its catalogue.".into());
        }
        Ok(report)
    }

    pub fn dev(&self, project: &Path, json: bool) -> Result<()> {
        let mut cmd = self.command(project);
        cmd.arg("dev");
        if json {
            cmd.arg("--json");
        }
        // Keep one foreground process so Ctrl+C reaches the store directly.
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            Err(cmd.exec().into())
        }
        #[cfg(not(unix))]
        {
            if !cmd.status()?.success() {
                return Err("The development server stopped with an error.".into());
            }
            Ok(())
        }
    }

    pub fn doctor(&self, project: &Path) -> Result<Value> {
        let git = version("git", &["--version"]).ok_or("Git is unavailable. Check your PATH.")?;
        let rust = version("rustc", &["+stable", "--version"])
            .ok_or("Install stable Rust through rustup.")?;
        let mut report = self.inspect(project, &["verify".as_ref()])?;
        let node = version("node", &["--version"]);
        let npm = version("npm", &["--version"]);
        let node_ready = node
            .as_deref()
            .and_then(|v| {
                v.trim_start_matches('v')
                    .split('.')
                    .next()?
                    .parse::<u32>()
                    .ok()
            })
            .is_some_and(|major| major >= 22);
        report["tools"] = json!({
            "git": git, "rust": rust, "node": node, "npm": npm,
            "mcp_prerequisites": node_ready && npm.is_some(),
        });
        Ok(report)
    }
}

fn version(tool: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(tool).args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
