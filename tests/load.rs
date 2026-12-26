//! The load at startup: the values that it gives, and the error that names what is wrong.

mod common;

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use common::{Vault, alone};
use laravel::testing::prelude::*;
use redhaven_secret_loader::Manifest;

const SECRETS: &str = r#"
APP_NAME = { description = "The name", providers = ["plain"] }
API_KEY = { description = "A key", providers = ["plain"] }
REGION = { description = "The region", default = "eu", providers = ["plain"] }
SENTRY_DSN = { description = "Optional", required = false, providers = ["plain"] }
"#;

fn loaded(manifest: &Manifest) -> BTreeMap<String, String> {
    manifest.load().unwrap().into_iter().collect()
}

fn pairs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    let owned = |(name, value): &(&str, &str)| ((*name).to_owned(), (*value).to_owned());
    pairs.iter().map(owned).collect()
}

#[test]
fn a_load_gives_each_secret_that_has_a_value() {
    let vault = Vault::new("each");
    vault.set(&[("APP_NAME", "Bookings"), ("API_KEY", "k-1"), ("OTHER", "x")]);
    let manifest = vault.manifest(SECRETS);

    let expected = [
        ("APP_NAME", "Bookings"),
        ("API_KEY", "k-1"),
        ("REGION", "eu"),
    ];
    assert_eq!(loaded(&manifest), pairs(&expected));

    vault.set(&[
        ("APP_NAME", "Bookings"),
        ("API_KEY", "k-2"),
        ("REGION", "us"),
        ("SENTRY_DSN", "dsn"),
    ]);
    let expected = [
        ("APP_NAME", "Bookings"),
        ("API_KEY", "k-2"),
        ("REGION", "us"),
        ("SENTRY_DSN", "dsn"),
    ];
    assert_eq!(loaded(&manifest), pairs(&expected));
}

#[test]
fn a_manifest_in_a_file_loads_as_its_text_does() {
    let vault = Vault::new("file");
    vault.set(&[("APP_NAME", "Bookings"), ("API_KEY", "k-1")]);
    let path = vault.folder().join("secretspec.toml");
    fs::write(&path, vault.text(SECRETS)).unwrap();

    assert_eq!(
        loaded(&Manifest::file(path)),
        loaded(&vault.manifest(SECRETS))
    );
}

#[test]
fn a_failed_load_names_each_missing_secret_with_the_provider_and_the_profile() {
    let vault = Vault::new("missing");
    vault.set(&[("OTHER", "x")]);

    let error = vault.manifest(SECRETS).load().unwrap_err();

    let text = error.to_string();
    assert!(
        text.contains("Required, with no value: `API_KEY`, `APP_NAME`"),
        "{text}"
    );
    assert!(text.contains("the profile `default`"), "{text}");
    assert!(text.contains("the provider `dotenv"), "{text}");
    assert!(
        !text.contains("SENTRY_DSN") && !text.contains("REGION"),
        "{text}"
    );
    // Rust prints the `Debug` of an error that `main` returns.
    assert_eq!(format!("{error:?}"), text);
}

#[test]
fn secretspecs_own_variable_chooses_the_profile() {
    let name = "secretspecs_own_variable_chooses_the_profile";
    if alone(name, &[("SECRETSPEC_PROFILE", "staging")]).is_some() {
        return;
    }
    let vault = Vault::new("profile");
    vault.set(&[("OTHER", "x")]);
    let secrets = format!("{SECRETS}\n[profiles.staging]\nREGION = {{ default = \"us\" }}\n");

    let text = vault.manifest(&secrets).load().unwrap_err().to_string();

    assert!(text.contains("the profile `staging`"), "{text}");
}

#[test]
fn a_group_with_no_value_fails_the_load() {
    let vault = Vault::new("group");
    vault.set(&[("OTHER", "x")]);
    let secrets = r#"
CARD_KEY = { description = "A", required = { at_least_one = ["pay"] }, providers = ["plain"] }
BANK_KEY = { description = "B", required = { at_least_one = ["pay"] }, providers = ["plain"] }
"#;

    let text = vault.manifest(secrets).load().unwrap_err().to_string();

    assert!(text.contains("group 'pay'"), "{text}");
    assert!(
        text.contains("CARD_KEY") && text.contains("BANK_KEY"),
        "{text}"
    );
}

#[test]
fn a_secret_with_as_path_is_refused_and_no_file_is_made() {
    let vault = Vault::new("as_path");
    let secrets = r#"
CERTIFICATE = { description = "A", as_path = true, required = false, providers = ["plain"] }
"#;
    let manifest = vault.manifest(secrets);
    for values in [&[("CERTIFICATE", "s3cr3t")][..], &[("OTHER", "x")]] {
        vault.set(values);

        let text = manifest.load().unwrap_err().to_string();

        assert!(text.contains("`as_path`"), "{text}");
        assert!(text.contains("`CERTIFICATE`"), "{text}");
        assert!(!text.contains("s3cr3t"), "{text}");
    }
    assert!(!env::temp_dir().join("SECRET_LOADER_PROBE").exists());
}

#[test]
fn a_value_that_is_not_text_is_refused_by_its_name() {
    let vault = Vault::new("bytes");
    vault.set(&[("API_KEY", "s3cr3t")]);
    fs::write(vault.folder().join("key.bin"), [b's', b'3', 0xff, 0xfe]).unwrap();
    let secrets = r#"
API_KEY = { description = "A", providers = ["plain"] }
SIGNING_KEY = { description = "B", providers = ["raw"], ref = { item = "key.bin" } }
"#;

    let text = vault.manifest(secrets).load().unwrap_err().to_string();

    assert!(text.contains("isn't UTF-8 text: `SIGNING_KEY`"), "{text}");
    assert!(
        !text.contains("s3cr3t") && !text.contains("API_KEY"),
        "{text}"
    );
}

#[test]
fn an_error_of_secretspec_gives_its_kind_and_none_of_its_text() {
    let manifest = Manifest::embedded(
        "[project]\nname = \"a\"\nrevision = \"1.0\"\n\
         [profiles.default]\nKEY = { default = \"s3cr3t\", oops }\n",
    );

    let text = manifest.load().unwrap_err().to_string();

    assert!(text.contains("`toml`"), "{text}");
    assert!(!text.contains("s3cr3t"), "{text}");
}

#[test]
#[cfg(not(feature = "vault"))]
fn a_provider_without_its_feature_names_the_feature() {
    let manifest = Manifest::embedded(
        "[project]\nname = \"a\"\nrevision = \"1.0\"\n\
         [providers]\nremote = \"vault://vault.internal/secret\"\n\
         [profiles.default]\nKEY = { description = \"A\", providers = [\"remote\"] }\n",
    );

    let text = manifest.load().unwrap_err().to_string();

    assert!(
        text.contains("the feature `vault` of `redhaven-secret-loader`"),
        "{text}"
    );
}

#[test]
fn a_vault_that_fails_gives_an_error() {
    let vault = Vault::new("outage");
    vault.fail();

    let text = vault.manifest(SECRETS).load().unwrap_err().to_string();

    assert!(
        text.contains("SecretSpec couldn't read the secrets"),
        "{text}"
    );
}

#[test]
fn a_vault_that_never_answers_ends_the_load_at_its_limit() {
    let vault = Vault::new("silent");
    vault.hang();
    let manifest = vault.manifest(SECRETS);
    let limit = Duration::from_millis(300);

    let start = Instant::now();
    let text = manifest.load_within(limit).unwrap_err().to_string();
    let took = start.elapsed();

    assert!(took >= limit && took < Duration::from_secs(10), "{took:?}");
    assert!(
        text.contains("within 300ms") && text.contains("`Manifest::load_within`"),
        "{text}"
    );

    vault.set(&[("APP_NAME", "Bookings"), ("API_KEY", "k-1")]);
    assert_eq!(loaded(&manifest)["API_KEY"], "k-1");
}

#[test]
fn a_slow_vault_that_answers_before_the_limit_loads() {
    let vault = Vault::new("slow");
    vault.hang();
    let manifest = vault.manifest("API_KEY = { description = \"A key\", providers = [\"plain\"] }");

    let values: BTreeMap<String, String> = thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(300));
            vault.answer("API_KEY=k-1\n");
        });
        let values = manifest.load_within(Duration::from_secs(20)).unwrap();
        values.into_iter().collect()
    });

    assert_eq!(values, pairs(&[("API_KEY", "k-1")]));
}

#[test]
fn the_debug_of_a_manifest_shows_none_of_its_text() {
    let manifest = Manifest::embedded("KEY = { default = \"s3cr3t\" }");

    assert_eq!(format!("{manifest:?}"), "Manifest { .. }");
}

#[test]
fn the_debug_of_the_values_shows_the_names_alone() {
    let vault = Vault::new("debug");
    vault.set(&[("APP_NAME", "s3cr3t"), ("API_KEY", "s3cr3t")]);

    let debug = format!("{:?}", vault.manifest(SECRETS).load().unwrap());

    assert!(
        debug.contains("API_KEY") && debug.contains("APP_NAME"),
        "{debug}"
    );
    assert!(!debug.contains("s3cr3t"), "{debug}");
}

#[test]
fn a_value_replaces_a_variable_of_the_application_and_no_child_process_gets_it() {
    let variables = [("APP_NAME", "Local"), ("API_KEY", "local")];
    let name = "a_value_replaces_a_variable_of_the_application_and_no_child_process_gets_it";
    if alone(name, &variables).is_some() {
        return;
    }
    let vault = Vault::new("child");
    vault.set(&[("APP_NAME", "From the vault"), ("API_KEY", "s3cr3t")]);
    let values = vault.manifest(SECRETS).load().unwrap();

    let app = Application::configure().with_envs(values).create();

    assert_eq!(app.config().app.name, "From the vault");
    assert_eq!(env::var("API_KEY").as_deref(), Ok("local"));
    let child = Command::new("env").output().unwrap();
    let inherited = String::from_utf8(child.stdout).unwrap();
    assert!(inherited.contains("APP_NAME=Local"), "{inherited}");
    assert!(!inherited.contains("s3cr3t"), "{inherited}");
    assert!(!inherited.contains("From the vault"), "{inherited}");
}

#[test]
fn a_secret_that_makes_its_own_value_is_stored_in_the_vault() {
    let vault = Vault::new("generate");
    vault.set(&[("OTHER", "x")]);
    let secrets = r#"
SESSION_KEY = { description = "A", type = "password", generate = true, providers = ["plain"] }
"#;
    let manifest = vault.manifest(secrets);

    let first = loaded(&manifest);

    assert_eq!(first.len(), 1);
    assert_eq!(vault.names(), ["OTHER", "SESSION_KEY"]);
    assert_eq!(loaded(&manifest), first);
}
