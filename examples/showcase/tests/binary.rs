//! The application's own binary, as a deployment starts it: with its secrets, without one, and
//! through a rotation.

#[path = "../../../tests/common/mod.rs"]
mod common;

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Output, Stdio};

use common::Vault;
use common::server::User;
use laravel::config::database::Source;
use laravel::testing::prelude::*;

const APP_KEY: (&str, &str) = (
    "APP_KEY",
    "base64:c2hvd2Nhc2Uta2V5LW9mLTMyLWJ5dGVzLWxvbmchISE=",
);

/// The binary, started in the folder of `vault`.
fn binary(vault: &Vault, database: &str, command: &str) -> Command {
    let mut binary = Command::new(env!("CARGO_BIN_EXE_secret-loader-showcase"));
    binary
        .arg(command)
        .current_dir(vault.folder())
        .env("HOME", vault.folder())
        .env("XDG_STATE_HOME", vault.folder())
        .env("DATABASE_URL", database)
        .env_remove("PAYMENTS_KEY");
    binary
}

fn run(vault: &Vault, command: &str) -> (Output, String) {
    let output = binary(vault, "sqlite::memory:", command).output().unwrap();
    let printed = [output.stdout.as_slice(), &output.stderr].concat();
    (output, String::from_utf8(printed).unwrap())
}

#[test]
fn the_application_gets_its_secrets_and_a_child_process_does_not() {
    let vault = Vault::new("binary");
    vault.set(&[APP_KEY, ("PAYMENTS_KEY", "s3cr3t-key")]);

    let (output, printed) = run(&vault, "payments:check");

    assert!(output.status.success(), "{printed}");
    assert!(
        printed.contains("The key has 10 characters, for eu."),
        "{printed}"
    );
    assert!(
        printed.contains("A child process gets the key: false."),
        "{printed}"
    );
    assert!(!printed.contains("s3cr3t"), "{printed}");
    assert!(vault.folder().join("secretspec/audit.log").exists());
}

#[test]
fn a_missing_secret_stops_the_application_with_its_name() {
    let vault = Vault::new("binary_missing");
    vault.set(&[("SENTRY_DSN", "s3cr3t-dsn")]);

    let (output, printed) = run(&vault, "payments:check");

    assert_eq!(output.status.code(), Some(1), "{printed}");
    assert!(
        printed.contains("no value: `APP_KEY`, `PAYMENTS_KEY`"),
        "{printed}"
    );
    assert!(printed.contains("the profile `default`"), "{printed}");
    assert!(!printed.contains("The key has"), "{printed}");
    assert!(!printed.contains("s3cr3t"), "{printed}");
}

/// SQLite has no users, so this test does nothing without `SECRET_LOADER_TEST_DATABASE`.
#[laravel::test]
async fn a_password_rotates_while_the_application_runs() {
    let Some(user) = User::new("showcase") else {
        return;
    };
    let vault = Vault::new("binary_rotation");
    let store = |password: &str| {
        vault.set(&[
            APP_KEY,
            ("PAYMENTS_KEY", "s3cr3t"),
            ("DB_PASSWORD", password),
        ]);
    };
    let Source::Url(url) = user.connection().source else {
        panic!("the user's connection has a URL");
    };
    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .create();
    app.scope(async || {
        let administrator = user.administrator();
        user.set(&administrator, "s3cr3t-one").await;
        store("s3cr3t-one");
        let mut binary = binary(&vault, &url, "db:login")
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = binary.stdin.take().unwrap();
        let mut output = BufReader::new(binary.stderr.take().unwrap()).lines();
        let mut logs_in = |open: usize| {
            writeln!(input, "again").unwrap();
            let expected = format!("{open} connections work.");
            let printed = output.find(|line| line.as_ref().unwrap().contains("connections work"));
            let printed = printed.expect("the application runs").unwrap();
            assert!(printed.contains(&expected), "{printed}, not {expected}");
        };

        logs_in(1);
        user.set(&administrator, "s3cr3t-two").await;
        store("s3cr3t-two");
        logs_in(2);

        drop(input);
        assert!(binary.wait().unwrap().success());
        user.drop(&administrator).await;
    })
    .await;
}
