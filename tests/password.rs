//! The function that gives a connection its password: what it refuses, and what it reads.

mod common;

use std::time::Duration;

use common::{Vault, alone};
use laravel::config::database::{ConnectionConfig, PasswordRequest};
use laravel::db;
use laravel::testing::prelude::*;
use redhaven_secret_loader::Manifest;

const PASSWORD: &str = r#"
DB_PASSWORD = { description = "A", providers = ["plain"] }
"#;

async fn read(manifest: &Manifest) -> laravel::Result<String> {
    let password = manifest.password("DB_PASSWORD").unwrap();
    password(PasswordRequest::new("db.internal", 5432, "app")).await
}

/// The error of `password`, which has no `Debug` to unwrap.
fn refused(manifest: &Manifest) -> String {
    match manifest.password("DB_PASSWORD") {
        Ok(_) => panic!("the manifest gives the password"),
        Err(error) => error.to_string(),
    }
}

#[laravel::test]
async fn each_call_reads_the_vault_again() {
    let vault = Vault::new("again");
    vault.set(&[("DB_PASSWORD", "one")]);
    let manifest = vault.manifest(PASSWORD);
    let password = manifest.password("DB_PASSWORD").unwrap();
    let ask = || password(PasswordRequest::new("db.internal", 5432, "app"));

    assert_eq!(ask().await.unwrap(), "one");
    vault.set(&[("DB_PASSWORD", "two")]);
    assert_eq!(ask().await.unwrap(), "two");
}

#[test]
fn the_password_is_checked_without_the_vault() {
    let vault = Vault::new("unread");
    vault.fail();

    assert!(vault.manifest(PASSWORD).password("DB_PASSWORD").is_ok());
}

#[test]
fn a_secret_that_the_manifest_lacks_is_refused() {
    let vault = Vault::new("undeclared");
    let text = refused(&vault.manifest(r#"OTHER = { description = "A", providers = ["plain"] }"#));

    assert!(text.contains("declares no secret `DB_PASSWORD`"), "{text}");
}

#[test]
fn a_password_behind_a_cache_is_refused() {
    let vault = Vault::new("cached");
    let secrets = r#"DB_PASSWORD = { description = "A", providers = ["cached"] }"#;

    let text = refused(&vault.manifest(secrets));

    assert!(
        text.contains("`DB_PASSWORD` would come from a cache"),
        "{text}"
    );
    assert!(text.contains("through its own route"), "{text}");
}

/// SecretSpec can't clear a cache in the `env` provider, and says so in an answer of its own. The
/// crate refuses each answer that it doesn't know.
#[test]
fn a_password_behind_a_cache_that_nothing_clears_is_refused() {
    let vault = Vault::new("cache_stays");
    let text = vault.text(r#"DB_PASSWORD = { description = "A", providers = ["cached"] }"#);
    let manifest = Manifest::embedded(text.replace("provider = \"store\"", "provider = \"env\""));

    let text = refused(&manifest);

    assert!(
        text.contains("SecretSpec couldn't read the secrets"),
        "{text}"
    );
}

#[laravel::test]
async fn a_derived_password_is_refused_when_its_source_is_behind_a_cache() {
    let vault = Vault::new("derived");
    vault.set(&[("ROOT", "one")]);
    let secrets = |provider: &str| {
        format!(
            r#"
DB_PASSWORD = {{ description = "A", composed = "${{ROOT}}-app" }}
ROOT = {{ description = "B", providers = ["{provider}"] }}
"#
        )
    };

    let text = refused(&vault.manifest(&secrets("cached")));
    assert!(text.contains("through the route of `ROOT`"), "{text}");

    let direct = vault.manifest(&secrets("plain"));
    assert_eq!(read(&direct).await.unwrap(), "one-app");
}

#[test]
fn an_override_with_a_cache_is_refused() {
    let name = "an_override_with_a_cache_is_refused";
    if alone(name, &[("SECRETSPEC_PROVIDER", "cached")]).is_some() {
        return;
    }
    let vault = Vault::new("override");

    let text = refused(&vault.manifest(PASSWORD));

    assert!(text.contains("through `SECRETSPEC_PROVIDER`"), "{text}");
}

#[laravel::test]
async fn an_override_without_a_cache_gives_the_password() {
    let name = "an_override_without_a_cache_gives_the_password";
    if alone(name, &[("SECRETSPEC_PROVIDER", " plain ")]).is_some() {
        return;
    }
    let vault = Vault::new("override_plain");
    vault.set(&[("DB_PASSWORD", "one")]);
    let secrets = r#"DB_PASSWORD = { description = "A", providers = ["store"] }"#;

    assert_eq!(read(&vault.manifest(secrets)).await.unwrap(), "one");
}

#[laravel::test]
async fn a_failed_read_says_why_and_shows_no_value() {
    let vault = Vault::new("failed");
    let manifest = vault.manifest(PASSWORD);

    vault.set(&[("OTHER", "s3cr3t")]);
    let text = read(&manifest).await.unwrap_err().to_string();
    assert!(
        text.contains("no value for the password `DB_PASSWORD`"),
        "{text}"
    );
    assert!(!text.contains("s3cr3t"), "{text}");

    vault.fail();
    let text = read(&manifest).await.unwrap_err().to_string();
    assert!(
        text.contains("SecretSpec couldn't read the secrets"),
        "{text}"
    );
}

#[laravel::test]
async fn a_password_that_is_not_text_is_refused() {
    let vault = Vault::new("password_bytes");
    std::fs::write(vault.folder().join("password"), [b's', 0xff]).unwrap();
    let secrets = r#"
DB_PASSWORD = { description = "A", providers = ["raw"], ref = { item = "password" } }
"#;

    let text = read(&vault.manifest(secrets))
        .await
        .unwrap_err()
        .to_string();

    assert!(text.contains("`DB_PASSWORD` isn't UTF-8 text"), "{text}");
}

#[laravel::test]
async fn a_slow_vault_blocks_no_other_work_of_the_runtime() {
    let vault = Vault::new("slow");
    vault.hang();
    let manifest = vault.manifest(PASSWORD);
    let mut password = Box::pin(read(&manifest));

    // The test's runtime has one thread. A read on it would stop the timer too.
    tokio::select! {
        biased;
        _ = &mut password => panic!("the vault didn't answer yet"),
        () = tokio::time::sleep(Duration::from_millis(50)) => {}
    }

    vault.answer("DB_PASSWORD=one\n");
    assert_eq!(password.await.unwrap(), "one");
}

/// SQLite has no passwords. The framework refuses the function, and never calls it.
#[laravel::test]
async fn sqlite_refuses_a_password_provider() {
    let vault = Vault::new("sqlite");
    vault.set(&[("DB_PASSWORD", "s3cr3t")]);
    let password = vault.manifest(PASSWORD).password("DB_PASSWORD").unwrap();
    let connection = ConnectionConfig::new("sqlite::memory:").password_provider(password);

    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .create();
    app.scope(async || {
        let sqlite = db::manager().connect(connection).unwrap();

        let text = sqlite.begin().await.unwrap_err().to_string();
        assert!(text.contains("password"), "{text}");
        assert!(!text.contains("s3cr3t"), "{text}");
    })
    .await;
}
