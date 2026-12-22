//! Tests of what only a deployment shows: a password that rotates while the application runs, on
//! a real server. An application in a test has one connection. So each test here has an
//! application in the `production` environment, with a user of its own on the server.
//!
//! SQLite has no users, so these tests do nothing without `SECRET_LOADER_TEST_DATABASE`.
//! `tests/password.rs` checks what the framework does there.

mod common;

use common::Vault;
use common::server::{User, production};
use laravel::db::{self, Connection, Transaction};
use laravel::foundation::Application;
use redhaven_secret_loader::Manifest;

const PASSWORD: &str = r#"
DB_PASSWORD = { description = "The user's password", providers = ["plain"] }
"#;

/// An application that logs in as `user`, with the password of `manifest`.
fn app(user: &User, manifest: &Manifest) -> Application {
    let password = manifest.password("DB_PASSWORD").unwrap();
    production(user.connection().password_provider(password))
        .with_envs(manifest.load().unwrap())
        .create()
}

/// A login on a connection of its own: a transaction holds its connection.
async fn log_in() -> laravel::Result<Transaction<'static>> {
    db::default_connection()?.begin().await
}

async fn works(connection: &mut Transaction<'_>) {
    let one = connection.query("SELECT 1").scalar::<i64>().await.unwrap();
    assert_eq!(one, Some(1));
}

/// Which side of a rotation changes first.
#[derive(Clone, Copy, PartialEq)]
enum First {
    Vault,
    Database,
}

async fn rotate(
    first: First,
    vault: &Vault,
    user: &User,
    administrator: &Connection,
    password: &str,
) {
    if first == First::Vault {
        vault.set(&[("DB_PASSWORD", password)]);
    } else {
        user.set(administrator, password).await;
    }
    let refused = log_in().await.expect_err("the two differ").to_string();
    assert!(!refused.contains(password), "{refused}");
    if first == First::Vault {
        user.set(administrator, password).await;
    } else {
        vault.set(&[("DB_PASSWORD", password)]);
    }
}

async fn a_rotation(name: &str, first: First) {
    let Some(user) = User::new(name) else {
        return;
    };
    let vault = Vault::new(name);
    vault.set(&[("DB_PASSWORD", "one")]);
    app(&user, &vault.manifest(PASSWORD))
        .scope(async || {
            let administrator = user.administrator();
            user.set(&administrator, "one").await;
            let mut open = vec![log_in().await.unwrap()];

            for password in ["two", "three"] {
                rotate(first, &vault, &user, &administrator, password).await;

                let new = tokio::join!(log_in(), log_in(), log_in());
                open.extend([new.0.unwrap(), new.1.unwrap(), new.2.unwrap()]);
                for connection in &mut open {
                    works(connection).await;
                }
            }

            drop(open);
            db::default_connection().unwrap().close().await;
            user.drop(&administrator).await;
        })
        .await;
}

#[laravel::test]
async fn a_new_connection_logs_in_after_a_rotation_that_the_vault_starts() {
    a_rotation("vault_first", First::Vault).await;
}

#[laravel::test]
async fn a_new_connection_logs_in_after_a_rotation_that_the_database_starts() {
    a_rotation("database_first", First::Database).await;
}

#[laravel::test]
async fn a_connection_waits_for_the_vault_until_its_timeout_and_the_next_one_logs_in() {
    let Some(user) = User::new("outage") else {
        return;
    };
    let vault = Vault::new("vault_outage");
    vault.set(&[("DB_PASSWORD", "one")]);
    app(&user, &vault.manifest(PASSWORD))
        .scope(async || {
            let administrator = user.administrator();
            user.set(&administrator, "one").await;

            vault.fail();
            assert!(log_in().await.is_err());
            vault.mend();
            vault.hang();
            assert!(log_in().await.is_err());
            // The timeout left a read behind. It ends when the vault answers.
            vault.answer("DB_PASSWORD=one\n");
            vault.set(&[("DB_PASSWORD", "one")]);
            works(&mut log_in().await.unwrap()).await;

            db::default_connection().unwrap().close().await;
            user.drop(&administrator).await;
        })
        .await;
}
