//! A local development database. Only a private Unix socket is opened.
//! Avoid connecting to the developer's other PostgreSQL instances.
use crate::{catalogue::Product, features, shop::Quote};
use sha2::{Digest, Sha256};
use sqlx::{
    Connection, PgConnection, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use tempfile::TempDir;

pub const MISSING: &str =
    "A shop needs PostgreSQL. Install the PostgreSQL server tools or start it with Compose.";

mod acceptance;
pub(crate) use acceptance::Cad;

// The synchronous checkout callback must finish before the in-memory cart
// changes. Run SQLx outside the caller's (possibly current-thread) runtime.
pub(crate) fn run_sql<T: Send, F: Future<Output = Result<T, String>>>(
    task: impl FnOnce() -> F + Send,
) -> Result<T, String> {
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| e.to_string())?
                    .block_on(task())
            })
            .join()
            .map_err(|_| "Database worker failed")?
    })
}

pub struct Database {
    pub(crate) companies: bool,
    bin: PathBuf,
    data: PathBuf,
    socket: TempDir,
    catalogue: String,
    store_id: uuid::Uuid,
}

pub fn tools() -> Option<PathBuf> {
    if !cfg!(unix) {
        return None;
    }
    let mut paths: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect();
    if let Ok(output) = Command::new("pg_config").arg("--bindir").output()
        && output.status.success()
    {
        paths.push(PathBuf::from(
            String::from_utf8_lossy(&output.stdout).trim(),
        ));
    }
    for version in (15..=19).rev() {
        for prefix in ["/opt/homebrew", "/usr/local"] {
            paths.push(format!("{prefix}/opt/postgresql@{version}/bin").into());
        }
        paths.push(format!("/usr/lib/postgresql/{version}/bin").into());
    }
    paths.into_iter().find(|dir| {
        dir.is_absolute()
            && ["psql", "initdb", "pg_ctl", "postgres"]
                .iter()
                .all(|tool| dir.join(tool).is_file())
    })
}

fn tool(bin: &Path, command: &str) -> Command {
    let mut cmd = Command::new(bin.join(command));
    // Don't inherit service names, credentials, connection options or startup files.
    cmd.env_clear()
        .env("LC_ALL", "C")
        .env("PATH", "/usr/bin:/bin");
    cmd
}

fn run(cmd: &mut Command) -> Result<(), String> {
    let result = cmd
        .output()
        .map_err(|e| format!("Cannot run {:?}: {e}", cmd.get_program()))?;
    if !result.status.success() {
        return Err(format!(
            "{:?} failed: {}",
            cmd.get_program(),
            String::from_utf8_lossy(&result.stderr).trim()
        ));
    }
    Ok(())
}

impl Database {
    pub fn open(root: &Path, csv: &[u8]) -> Result<Self, String> {
        // sqlx always reads PGOPTIONS and has no way to clear it.
        if env::var_os("PGOPTIONS").is_some() {
            return Err("Unset PGOPTIONS before starting the shop.".into());
        }
        let bin = tools().ok_or(MISSING)?;
        let data = std::path::absolute(root)
            .map_err(|e| e.to_string())?
            .join("pgdata");
        if root.is_symlink() || data.is_symlink() {
            return Err("Refusing symlinked database storage".into());
        }
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        if !data.exists() {
            let staging = tempfile::tempdir_in(root).map_err(|e| e.to_string())?;
            run(tool(&bin, "initdb")
                .args([
                    "--auth-local=trust",
                    "--auth-host=reject",
                    "--encoding=UTF8",
                    "--no-locale",
                    "-U",
                    "baskrel",
                    "-D",
                ])
                .arg(staging.path()))?;
            fs::rename(staging.path(), &data).map_err(|e| format!("Creating database: {e}"))?;
        }
        // Keep the socket path short enough for macOS. Generated names are shell safe.
        let socket = tempfile::Builder::new()
            .prefix("baskrel-")
            .tempdir_in("/tmp")
            .map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(socket.path(), fs::Permissions::from_mode(0o700))
                .map_err(|e| e.to_string())?;
        }
        let options = format!(
            "-c listen_addresses='' -c unix_socket_directories={} -c unix_socket_permissions=0700",
            socket.path().display()
        );
        run(tool(&bin, "pg_ctl")
            .arg("-D")
            .arg(&data)
            .arg("-l")
            .arg(data.join("development.log"))
            .arg("-o")
            .arg(options)
            .args(["-w", "-t", "15", "start"]))?;
        let mut db = Self {
            companies: false,
            bin,
            data,
            socket,
            catalogue: format!("{:x}", Sha256::digest(csv)),
            store_id: uuid::Uuid::nil(),
        };
        db.query(include_str!("../migrations/001_orders.sql"), &[])?;
        db.store_id = db
            .query(include_str!("../migrations/002_store.sql"), &[])?
            .trim()
            .parse()
            .map_err(|_| "Invalid store identity")?;
        run_sql(|| async {
            let mut conn = db.connect().await.map_err(|e| e.to_string())?;
            baskrel_customer_accounts_postgres::migrate(&mut conn)
                .await
                .map_err(|e| e.to_string())?;
            baskrel_orders_postgres::migrate(&mut conn)
                .await
                .map_err(|e| e.to_string())
        })?;
        Ok(db)
    }

    /// Bring every feature's tables up to date, then share a pool with their routes.
    pub async fn migrate_features(&self) -> Result<PgPool, String> {
        self.query("CREATE SCHEMA IF NOT EXISTS store;", &[])?;
        let mut db = self
            .connect()
            .await
            .map_err(|e| format!("Could not connect features to the database: {e}"))?;
        features::migrate(&mut db)
            .await
            .map_err(|e| format!("Feature migration failed: {e}"))?;
        db.close().await.map_err(|e| e.to_string())?;
        Ok(PgPoolOptions::new()
            .max_connections(5)
            .connect_lazy_with(self.options()))
    }

    /// Enable existing store-approved memberships, without enrolling anyone.
    pub fn enable_companies(&mut self) -> Result<(), String> {
        run_sql(|| async {
            let mut conn = self.connect().await.map_err(|e| e.to_string())?;
            baskrel_companies_postgres::migrate(&mut conn)
                .await
                .map_err(|e| e.to_string())
        })?;
        self.companies = true;
        Ok(())
    }

    pub async fn connect(&self) -> Result<PgConnection, sqlx::Error> {
        PgConnection::connect_with(&self.options()).await
    }

    /// Set everything sqlx would otherwise take from the environment.
    pub(crate) fn options(&self) -> PgConnectOptions {
        PgConnectOptions::new_without_pgpass()
            .socket(self.socket.path())
            .port(5432)
            .username("baskrel")
            .database("postgres")
            .ssl_mode(PgSslMode::Disable)
    }

    /// Core keys are positive signed bigints. Each private cluster has one shop.
    pub fn core_store_id(&self) -> u64 {
        ((self.store_id.as_u128() as u64) & i64::MAX as u64).max(1)
    }

    pub fn store_id(&self) -> uuid::Uuid {
        self.store_id
    }

    /// Original CSV fingerprint for references issued in this run.
    pub fn catalogue(&self) -> &str {
        &self.catalogue
    }

    /// Trusted journal lookup, including archived histories. Not proof of ownership.
    pub fn receipt(&self, catalogue: &str, number: u64) -> Result<Option<Quote>, String> {
        let row = self.query(
            "SELECT receipt FROM pickup_orders WHERE catalogue=:'key' AND number=:'number';",
            &[("key", catalogue.into()), ("number", number.to_string())],
        )?;
        row.lines()
            .next()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|e| e.to_string())
    }

    fn query(&self, sql: &str, params: &[(&str, String)]) -> Result<String, String> {
        let mut cmd = tool(&self.bin, "psql");
        cmd.args(["-XqAtw", "-h"])
            .arg(self.socket.path())
            .args([
                "-U",
                "baskrel",
                "-d",
                "postgres",
                "-v",
                "ON_ERROR_STOP=1",
                "-v",
            ])
            .arg(format!("catalogue={}", self.catalogue));
        for (key, value) in params {
            cmd.arg("-v").arg(format!("{key}={value}"));
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(sql.as_bytes())
            .map_err(|e| e.to_string())?;
        let result = child.wait_with_output().map_err(|e| e.to_string())?;
        if !result.status.success() {
            return Err(String::from_utf8_lossy(&result.stderr).trim().into());
        }
        String::from_utf8(result.stdout).map_err(|e| e.to_string())
    }

    pub fn record(&self, number: u64, pickup: &str, order: &Quote) -> Result<(), String> {
        self.record_for(number, pickup, order, None)
    }

    /// Supply only a server-authenticated session. Core rechecks it at acceptance.
    pub fn record_for(
        &self,
        number: u64,
        pickup: &str,
        order: &Quote,
        buyer: Option<baskrel_orders_postgres::BuyerSession>,
    ) -> Result<(), String> {
        run_sql(|| self.accept(number, pickup, order, buyer, None, None)).map(|_| ())
    }

    pub(crate) fn record_guest(
        &self,
        number: u64,
        pickup: &str,
        order: &Quote,
        contact: baskrel_values::ContactDetails,
        lifetime: Option<baskrel_orders_postgres::guest::Lifetime>,
    ) -> Result<Option<baskrel_orders_postgres::guest::Delivery>, String> {
        run_sql(|| self.accept(number, pickup, order, None, Some((contact, lifetime)), None))
    }

    pub fn restore(&self, products: &mut [Product]) -> Result<u64, String> {
        // Reserve archived numbers too: a later import can reuse their CSV fingerprint.
        let data = self.query(
            "SELECT COALESCE(MAX(number),1000)+1 FROM pickup_orders;
            SELECT line->>'sku', SUM((line->>'quantity')::bigint)
            FROM pickup_orders, jsonb_array_elements(receipt->'lines') AS line
            WHERE store_id IS NOT NULL GROUP BY line->>'sku';",
            &[],
        )?;
        let mut lines = data.lines();
        let next = lines
            .next()
            .and_then(|id| id.parse().ok())
            .ok_or("Invalid order sequence")?;
        for line in lines {
            let (sku, qty) = line.split_once('|').ok_or("Invalid order history")?;
            let Some(item) = products.iter_mut().find(|p| p.sku == sku) else {
                // A removed SKU may return on a later import.
                continue;
            };
            let sold = qty
                .parse::<u32>()
                .map_err(|_| "Invalid quantity in history")?;
            item.on_hand = item
                .on_hand
                .checked_sub(sold)
                .ok_or("Recorded orders exceed stock")?;
        }
        Ok(next)
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        if let Err(error) = run(tool(&self.bin, "pg_ctl")
            .arg("-D")
            .arg(&self.data)
            .args(["-w", "-m", "fast", "stop"]))
        {
            eprintln!("Could not stop the development database: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalogue,
        shop::{Cart, Shop},
    };

    #[test]
    #[ignore = "uses disposable PostgreSQL"]
    fn upgrade_activates_only_the_selected_legacy_history() {
        let root = tempfile::tempdir().unwrap();
        let csv = include_bytes!("../tests/legacy.csv");
        let shop = Shop::new(catalogue::import(csv).unwrap());
        let mut cart = Cart::default();
        shop.add(&mut cart, "mug", 1).unwrap();
        // Recreate a pre-upgrade database with two independent #1001 receipts.
        {
            let db = Database::open(root.path(), csv).unwrap();
            db.query(
                "ALTER TABLE pickup_orders DROP COLUMN store_id;
                      DROP TABLE storefront_identity;",
                &[],
            )
            .unwrap();
            for key in [&db.catalogue[..], "other"] {
                db.query(
                    "INSERT INTO pickup_orders(catalogue,number,pickup,receipt)
                          VALUES (:'key',1001,'morning',:'quote');",
                    &[
                        ("key", key.into()),
                        (
                            "quote",
                            serde_json::to_string(&shop.quote(&cart).unwrap()).unwrap(),
                        ),
                    ],
                )
                .unwrap();
                shop.add(&mut cart, "mug", 1).unwrap();
            }
        }
        assert!(Database::open(root.path(), b"unknown").is_err());
        let db = Database::open(root.path(), csv).unwrap();
        let mut products = catalogue::import(csv).unwrap();
        assert_eq!(db.restore(&mut products).unwrap(), 1002);
        assert_eq!(products[0].on_hand, 2);
        assert_eq!(
            db.receipt(db.catalogue(), 1001)
                .unwrap()
                .unwrap()
                .total_cents,
            1800
        );
        assert_eq!(
            db.receipt("other", 1001).unwrap().unwrap().total_cents,
            3600
        );
        assert!(db.receipt("missing", 1001).unwrap().is_none());
    }
}
