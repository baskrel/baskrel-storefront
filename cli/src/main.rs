mod app;
mod catalogue;
mod check;
mod project;

use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use std::{env, process::ExitCode};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Action,

    /// Print a machine-readable result on stdout.
    #[arg(long, global = true)]
    json: bool,

    /// Run without prompts, including when fetching Git dependencies.
    #[arg(long, global = true)]
    non_interactive: bool,
}

#[derive(Subcommand)]
enum Action {
    /// Create and verify a store in a new directory.
    New(project::New),
    /// Run the current store on loopback with live theme updates.
    Dev,
    /// Check the current project's tools, catalogue and checkout.
    Doctor,
    /// Compare the pinned Core revision with a candidate, using Core's store check.
    Check(check::Check),
    /// Select the demo catalogue or check a WooCommerce CSV.
    #[command(subcommand)]
    Import(catalogue::Import),
}

fn run(cli: Cli) -> Result<ExitCode> {
    let app = app::App {
        non_interactive: cli.non_interactive || cli.json,
    };
    let result = match cli.command {
        Action::New(options) => project::create(options, &app)?,
        Action::Dev => {
            app.dev(&project::current()?, cli.json)?;
            return Ok(ExitCode::SUCCESS);
        }
        Action::Check(options) => {
            return check::run(&project::current()?, options, app.non_interactive);
        }
        Action::Doctor => app.doctor(&project::current()?)?,
        Action::Import(source) => catalogue::import(&project::current()?, &app, source)?,
    };
    if cli.json {
        println!("{result}");
    } else {
        summary(&result);
    }
    Ok(ExitCode::SUCCESS)
}

fn summary(result: &Value) {
    if let Some(name) = result["name"].as_str() {
        println!("Created {name}. Run `cd {name} && baskrel dev` to start it.");
    }
    if let Some(dry_run) = result["dry_run"].as_bool() {
        if dry_run {
            println!("Dry run complete. Your catalogue is unchanged.");
        } else {
            println!("Catalogue selected. Restart `baskrel dev` to load it.");
        }
    }
    if let Some(tools) = result["tools"].as_object() {
        for name in ["git", "rust", "node", "npm"] {
            println!("{name}  {}", tools[name].as_str().unwrap_or("unavailable"));
        }
        if tools["mcp_prerequisites"] != true {
            println!("The optional MCP check needs Node.js 22+ and npm.");
        }
    }
    println!("{} products", result["products"]);
    if let Some(count) = result["simulated_stock"].as_u64().filter(|n| *n > 0) {
        println!("Simulated stock for {count} products.");
    }
    if let Some(skipped) = result["skipped"].as_array() {
        for row in skipped {
            println!(
                "Skipped row {}  {}",
                row["row"],
                row["reason"].as_str().unwrap_or_default()
            );
        }
    }
    if let Some(status) = result["checkout"].as_str() {
        println!("Checkout check  {status}");
    }
    if let Some(database) = result["database"].as_str() {
        println!("Database  {database}");
    }
}

fn main() -> ExitCode {
    let json = env::args_os().any(|arg| arg == "--json");
    // For `check`, exit 1 means a difference. Anything that stops it is a 2.
    let failure = match env::args_os()
        .skip(1)
        .find(|arg| !arg.to_string_lossy().starts_with('-'))
    {
        Some(command) if command == "check" => ExitCode::from(2),
        _ => ExitCode::FAILURE,
    };
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) if json && error.use_stderr() => {
            println!("{}", json!({"ok": false, "error": error.to_string()}));
            return failure;
        }
        Err(error) => error.exit(),
    };
    match run(cli) {
        Ok(code) => code,
        Err(error) => {
            if json {
                println!("{}", json!({"ok": false, "error": error.to_string()}));
            } else {
                eprintln!("baskrel: {error}");
            }
            failure
        }
    }
}
