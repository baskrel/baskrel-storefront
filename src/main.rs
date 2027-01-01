use baskrel_storefront::database::{self, Database};
use baskrel_storefront::{
    catalogue,
    project::{self, Project},
    web,
};
use serde_json::json;
use std::path::Path;
use std::{env, ffi::OsString, fs, io::ErrorKind, process::ExitCode};
use tokio::net::TcpListener;

use catalogue::DEMO;

fn load(args: &[OsString]) -> Result<Vec<catalogue::Product>, String> {
    match args {
        [] => catalogue::import(DEMO),
        [command] if command == "import-demo" => catalogue::import(DEMO),
        [command, path] if command == "import" => {
            let bytes = fs::read(path).map_err(|e| format!("Could not read the CSV file: {e}"))?;
            catalogue::import(&bytes)
        }
        _ => Err("Usage: baskrel-storefront [import-demo | import PATH]".into()),
    }
}

async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate()).expect("listen for termination");
        tokio::select! {
            _ = term.recv()=> {},
            _ = tokio::signal::ctrl_c()=> {},
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

fn in_container() -> bool {
    env::var("BASKREL_CONTAINER").as_deref() == Ok("1")
}

fn storage() -> Result<&'static str, String> {
    if Path::new("baskrel.toml").is_file() && database::tools().is_some() {
        return Ok("postgresql");
    }
    if in_container() {
        return Err(
            "Mount baskrel.toml and use the storefront image with PostgreSQL tools.".into(),
        );
    }
    if Path::new("local/pgdata").exists() {
        return Err("This project has saved orders. Restore baskrel.toml and install PostgreSQL server tools to continue.".into());
    }
    Ok("memory")
}

async fn bind() -> Result<TcpListener, String> {
    // Only the container port is forwarded. Keep the browser origin on host loopback.
    let address = if in_container() {
        "0.0.0.0:4317"
    } else {
        web::ADDRESS
    };
    TcpListener::bind(address).await.map_err(|error| {
        if error.kind() == ErrorKind::AddrInUse {
            format!(
                "{} is busy. Stop your previous demo or check which process owns the port.",
                web::ADDRESS
            )
        } else {
            format!("Could not start the local shop: {error}")
        }
    })
}

struct Store {
    project: Project,
    input: Vec<u8>,
    products: Vec<catalogue::Product>,
    report: serde_json::Value,
    storage: &'static str,
}

impl Store {
    fn load() -> Result<Self, String> {
        let project = Project::load()?;
        let input = project.source()?;
        let (products, mut report) = if input.is_empty() {
            (vec![], json!({"ok":true,"products":0,"rows":0}))
        } else {
            project::inspect(&input)?
        };
        let storage = storage()?;
        report["database"] = json!(storage);
        report["headless"] = json!(project.headless);
        Ok(Self {
            project,
            input,
            products,
            report,
            storage,
        })
    }

    fn restore(&mut self) -> Result<(Option<Database>, u64), String> {
        if self.storage == "memory" {
            return Ok((None, 1001));
        }
        let root = if in_container() {
            "/var/lib/postgresql/data"
        } else {
            "local"
        };
        let db = Database::open(Path::new(root), &self.input)?;
        let next = db.restore(&mut self.products)?;
        Ok((Some(db), next))
    }

    fn verify(mut self, init: bool) -> Result<(), String> {
        if init {
            self.restore()?;
        }
        self.report["checkout"] = json!(project::checkout_probe(&self.products)?);
        println!("{}", self.report);
        Ok(())
    }

    async fn dev(mut self, json_output: bool) -> Result<(), String> {
        let listener = bind().await?;
        let (database, next) = self.restore()?;
        let headless = self.project.headless;
        let count = self.products.len();
        let app = web::configured(
            self.products,
            &self.project.name,
            true,
            headless,
            database,
            next,
        );
        serve(listener, app, count, headless, json_output, self.storage).await
    }
}

async fn run() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [op, rest @ ..] if op == "account-demo" || op == "account-shop" => {
            let companies =
                op == "account-shop" && rest.first().is_some_and(|arg| arg == "--companies");
            let rest = if companies { &rest[1..] } else { rest };
            let assistants =
                op == "account-shop" && rest.first().is_some_and(|arg| arg == "--assistants");
            let rest = if assistants { &rest[1..] } else { rest };
            let live = match rest {
                [] => false,
                [flag] if flag == "--live" => true,
                _ => {
                    let mode = if op == "account-shop" {
                        "account-shop [--companies] [--assistants]"
                    } else {
                        "account-demo"
                    };
                    return Err(format!("Usage: baskrel-storefront {mode} [--live]"));
                }
            };
            if in_container() {
                return Err("Run the account demo on a native loopback host.".into());
            }
            let project = if op == "account-shop" {
                let project = Project::load()?;
                if project.headless {
                    return Err("Accounts are disabled in headless projects.".into());
                }
                if Path::new("local").is_symlink() {
                    return Err("Refusing symlinked database storage".into());
                }
                Some(project)
            } else {
                None
            };
            let listener = bind().await?;
            let inbox = std::sync::Arc::new(tempfile::tempdir().map_err(|e| e.to_string())?);
            let tracking = web::GuestDelivery::inbox(inbox.clone());
            println!("Demo inbox: {}", inbox.path().display());
            let files = inbox.clone();
            let deliver = move |email: &str, code: uuid::Uuid| {
                if fs::write(inbox.path().join(email), code.to_string()).is_err() {
                    eprintln!("Could not write the demo inbox.")
                }
            };
            let (app, mode) = if let Some(project) = project {
                let input = project.source()?;
                let mut products = if input.is_empty() {
                    vec![]
                } else {
                    catalogue::import(&input)?
                };
                let mut db = Database::open(Path::new("local/account-shop"), &input)?;
                if companies {
                    db.enable_companies()?;
                }
                let next = db.restore(&mut products)?;
                let mut accounts = baskrel_storefront::accounts::Accounts::new(deliver);
                if assistants {
                    accounts.enable_assistants(&db, files)?;
                }
                (
                    web::account_shop_with_accounts(
                        products,
                        &project.name,
                        live,
                        db,
                        next,
                        accounts,
                    )?
                    .layer(axum::Extension(tracking)),
                    "PostgreSQL account shop",
                )
            } else {
                let accounts = baskrel_storefront::accounts::Accounts::new(deliver);
                (
                    web::account_demo(catalogue::import(DEMO)?, live, false, accounts),
                    "disposable account demo",
                )
            };
            println!("Open http://localhost:4317/ ({mode})");
            axum::serve(listener, app)
                .with_graceful_shutdown(shutdown())
                .await
                .map_err(|e| e.to_string())
        }
        [op, path] if op == "check-import" => {
            let (_, info) = project::inspect(&project::read(Path::new(path))?)?;
            println!("{info}");
            Ok(())
        }
        [op] if op == "verify" => Store::load()?.verify(false),
        [op, flag] if op == "verify" && flag == "--init" => Store::load()?.verify(true),
        [op] if op == "dev" => Store::load()?.dev(false).await,
        [op, flag] if op == "dev" && flag == "--json" => Store::load()?.dev(true).await,
        _ => {
            let products = load(&args)?;
            let count = products.len();
            serve(
                bind().await?,
                web::router(products),
                count,
                false,
                false,
                "memory",
            )
            .await
        }
    }
}

async fn serve(
    listener: TcpListener,
    app: axum::Router,
    count: usize,
    headless: bool,
    json_output: bool,
    storage: &str,
) -> Result<(), String> {
    let url = format!(
        "http://{}/{}",
        web::ADDRESS,
        if headless { "products.json" } else { "" }
    );
    if json_output {
        println!(
            "{}",
            json!({"ok":true,"products":count,"headless":headless,"url":url,"database":storage})
        );
    } else {
        println!("Imported {count} products. Storage: {storage}.");
        if storage == "memory" {
            println!("Orders reset on restart.");
        }
        println!("Open {url}");
    }
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown())
        .await
        .map_err(|e| e.to_string())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    if let Err(error) = run().await {
        if env::args_os()
            .skip(1)
            .eq(["dev", "--json"].map(OsString::from))
        {
            println!("{}", json!({"ok":false,"error":error}));
        } else {
            eprintln!("{error}");
        }
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_and_import_demo_reload_the_bundled_catalogue() {
        let bundled = catalogue::import(DEMO).unwrap();
        assert_eq!(load(&[]).unwrap(), bundled);
        assert_eq!(load(&["import-demo".into()]).unwrap(), bundled);
    }

    #[test]
    fn custom_import_uses_the_selected_file_and_never_falls_back_to_demo_stock() {
        let path = std::env::temp_dir().join(format!("shop {}.csv", uuid::Uuid::new_v4()));
        let args = ["import".into(), path.clone().into_os_string()];
        assert!(load(&args).is_err());
        let csv = "Type,SKU,Name,Published,Visibility in catalog,Short description,\
                   In stock?,Stock,Regular price,Categories\n\
                   simple,rope,Rope,1,visible,,1,4,7.50,Gear";
        std::fs::write(&path, csv).unwrap();
        let result = load(&args);
        std::fs::remove_file(path).unwrap();
        let products = result.unwrap();
        assert_eq!(products.len(), 1);
        assert_eq!(products[0].sku, "rope");
        assert_eq!(products[0].price_cents, 750);
    }

    #[test]
    fn rejects_unknown_or_incomplete_commands() {
        for args in [
            vec!["start".into()],
            vec!["import".into()],
            vec!["import-demo".into(), "extra".into()],
        ] {
            assert!(load(&args).is_err());
        }
    }
}
