//! The crate with Tenantry, in its mode with a database for each tenant. Tenantry copies the
//! application's connection for each tenant, with its password function.

#[path = "../../tests/common/mod.rs"]
mod common;

use common::{Vault, server};
use laravel::config::database::{ConnectionConfig, Source};
use laravel::db::{self, Connection, Driver, Transaction};
use laravel::testing::prelude::*;
use redhaven_tenantry::{TenantId, TenantryServiceProvider, by, run, tenants};

redhaven_tenantry::tenant_migrations!(fn tenant_migrations = "tests/migrations/tenant");

const SECRETS: &str = r#"
APP_NAME = { description = "The name", providers = ["plain"] }
DB_PASSWORD = { description = "The user's password", providers = ["plain"] }
"#;

/// The databases of the tenants, and the central one.
const DATABASES: [&str; 3] = ["loader_wt_acme", "loader_wt_globex", "loader_wt"];

fn tenant(id: &str) -> TenantId {
    id.parse().unwrap()
}

async fn log_in() -> laravel::Result<Transaction<'static>> {
    db::default_connection()?.begin().await
}

fn app(vault: &Vault, central: ConnectionConfig) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("APP_ENV", "production")
        .with_env("CENTRAL_DOMAINS", "app.test")
        .with_env("TENANT_DATABASE_PREFIX", "loader_wt_")
        .with_envs(vault.manifest(SECRETS).load().unwrap())
        .with_config(move |config, _| {
            config.database.default = "app".into();
            config.database.add_connection("app", central);
        })
        .with_providers(|providers| {
            providers.add(
                TenantryServiceProvider::new()
                    .identify(by::domain())
                    .tenant_database(tenant_migrations()),
            );
        })
        .create()
}

#[test]
fn an_application_with_tenantry_starts_with_loaded_secrets() {
    let vault = Vault::new("tenantry_start");
    vault.set(&[("APP_NAME", "Loaded"), ("DB_PASSWORD", "s3cr3t")]);
    let mut memory = ConnectionConfig::new("sqlite::memory:");
    memory.max_connections = 1;
    assert_eq!(app(&vault, memory).config().app.name, "Loaded");
}

#[laravel::test]
async fn a_new_connection_of_a_tenant_logs_in_after_a_rotation() {
    let Some(user) = server::User::new("tenantry") else {
        return;
    };
    let vault = Vault::new("tenantry_rotation");
    let store = |password: &str| vault.set(&[("APP_NAME", "Loaded"), ("DB_PASSWORD", password)]);
    store("one");
    let mut connection = user.connection();
    let Source::Url(url) = &connection.source else {
        panic!("a URL")
    };
    let url = format!("{}loader_wt", &url[..=url.rfind('/').unwrap()]);
    connection.source = Source::Url(url);
    let password = vault.manifest(SECRETS).password("DB_PASSWORD").unwrap();
    let plain = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .create();
    plain
        .scope(async || {
            let administrator = user.administrator();
            drop_databases(&administrator).await;
            user.set(&administrator, "one").await;
            if administrator.driver() == Driver::Postgres {
                let grant = format!("ALTER ROLE {} CREATEDB", user.name());
                server::run(&administrator, grant).await;
            } else {
                // MySQL deprecates a pattern in the name of a database, so each one has a grant.
                for name in DATABASES {
                    let grant = format!("GRANT ALL ON `{name}`.* TO '{}'@'%'", user.name());
                    server::run(&administrator, grant).await;
                }
            }
            let owner = match administrator.driver() {
                Driver::Postgres => format!(" OWNER {}", user.name()),
                _ => String::new(),
            };
            server::run(&administrator, format!("CREATE DATABASE loader_wt{owner}")).await;
        })
        .await;

    // Tenantry logs in as soon as its application runs.
    let app = app(&vault, connection.password_provider(password));
    app.clone()
        .scope(async || {
            let administrator = user.administrator();
            app.command("migrate --force").await.assert_successful();
            for id in ["acme", "globex"] {
                tenants::create()
                    .id(tenant(id))
                    .domain(format!("{id}.test"))
                    .await
                    .unwrap();
            }
            let acme = || tenant("acme");
            let mut open = run(acme(), log_in).await.unwrap();

            user.set(&administrator, "two").await;
            assert!(
                run(acme(), log_in).await.is_err(),
                "the vault has the old password"
            );
            store("two");

            for id in ["acme", "globex"] {
                let mut new = run(tenant(id), log_in).await.unwrap();
                let name = match administrator.driver() {
                    Driver::Postgres => "SELECT current_database()::text",
                    _ => "SELECT CAST(DATABASE() AS CHAR)",
                };
                let database = new.query(name).scalar::<String>().await.unwrap();
                assert_eq!(database, Some(format!("loader_wt_{id}")));
            }
            open.query("SELECT 1").scalar::<i64>().await.unwrap();
            drop(open);
        })
        .await;
}

async fn drop_databases(administrator: &Connection) {
    let force = if administrator.driver() == Driver::Postgres {
        " WITH (FORCE)"
    } else {
        ""
    };
    for name in DATABASES {
        let sql = format!("DROP DATABASE IF EXISTS {name}{force}");
        server::run(administrator, sql).await;
    }
}
