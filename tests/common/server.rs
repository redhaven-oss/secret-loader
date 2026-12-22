//! A user of a real server, whose password a test changes. See `tests/production.rs`.

use std::time::Duration;

use laravel::config::database::ConnectionConfig;
use laravel::db::{self, Connection, Driver};
use laravel::foundation::ApplicationBuilder;
use laravel::testing::prelude::*;

/// A user of the server of `SECRET_LOADER_TEST_DATABASE`, and the server's own administrator.
pub struct User {
    name: String,
    server: String,
}

impl User {
    /// `None` without `SECRET_LOADER_TEST_DATABASE`: SQLite has no users.
    pub fn new(name: &str) -> Option<Self> {
        let server = std::env::var("SECRET_LOADER_TEST_DATABASE").ok()?;
        let name = format!("loader_{name}");
        Some(Self { name, server })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// A connection that logs in as the user, and has no password yet. It fails fast.
    pub fn connection(&self) -> ConnectionConfig {
        let (driver, rest) = self.server.split_once("://").unwrap();
        let (_, place) = rest.split_once('@').unwrap();
        let (host, database) = place.split_once('/').unwrap();
        // A new user of MySQL has no right to a database but this one.
        let database = if driver == "postgres" {
            database
        } else {
            "information_schema"
        };
        let mut connection =
            ConnectionConfig::new(format!("{driver}://{}@{host}/{database}", self.name));
        connection.acquire_timeout = Duration::from_secs(2).into();
        connection
    }

    /// The connection of the server's administrator.
    pub fn administrator(&self) -> Connection {
        let mut server = ConnectionConfig::new(self.server.clone());
        server.max_connections = 1;
        db::manager().connect(server).unwrap()
    }

    /// Makes the user, or gives it the password `password`.
    pub async fn set(&self, administrator: &Connection, password: &str) {
        let name = &self.name;
        let statements = if administrator.driver() == Driver::Postgres {
            [
                format!(
                    "DO $$ BEGIN CREATE ROLE {name} LOGIN; \
                     EXCEPTION WHEN duplicate_object THEN NULL; END $$"
                ),
                format!("ALTER ROLE {name} PASSWORD '{password}'"),
            ]
        } else {
            [
                format!("CREATE USER IF NOT EXISTS '{name}'@'%'"),
                format!("ALTER USER '{name}'@'%' IDENTIFIED BY '{password}'"),
            ]
        };
        for statement in statements {
            run(administrator, statement).await;
        }
    }

    pub async fn drop(&self, administrator: &Connection) {
        let name = &self.name;
        let statement = if administrator.driver() == Driver::Postgres {
            format!("DROP ROLE IF EXISTS {name}")
        } else {
            format!("DROP USER IF EXISTS '{name}'@'%'")
        };
        run(administrator, statement).await;
    }
}

/// Runs SQL that names a user, its password, or a database, which no value can bind.
#[expect(
    clippy::disallowed_methods,
    reason = "a user's name and its password are no values that SQL can bind"
)]
pub async fn run(administrator: &Connection, sql: String) {
    let sql = db::AssertSqlSafe(sql);
    administrator.query(sql).unprepared().await.unwrap();
}

/// An application in the `production` environment, whose default connection is `app`.
pub fn production(app: ConnectionConfig) -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("APP_ENV", "production")
        .with_config(move |config, _| {
            config.database.default = "app".into();
            config.database.add_connection("app", app);
        })
}
