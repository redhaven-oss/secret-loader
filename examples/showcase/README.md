# The showcase of Red Haven Secret Loader

An application that gets its secrets from a vault. `src/main.rs` loads them at startup, and gives each new database connection its current password.

Its `default` profile reads a local file, `vault.env`, so it needs no account. Its `production` profile reads HashiCorp Vault.

## Run it

```sh
cp .env.example .env
cp vault.env.example vault.env
cargo run -- payments:check
```

The command prints `The key has 9 characters, for eu.` and `A child process gets the key: false.`. Delete the line of `PAYMENTS_KEY` in `vault.env`, and run it again: the application doesn't start, and the error names the secret.

To see a rotation, set `DATABASE_URL` in `.env` to a PostgreSQL, MySQL, or MariaDB database, with a user and no password. Put the password in `vault.env` as `DB_PASSWORD`. Then run:

```sh
cargo run -- db:login
```

Each press of Enter opens a new connection, and checks each open one. Change the password in the database and in `vault.env`, and press Enter again.

## Test it

```sh
cargo test
```

The tests run on SQLite. `SECRET_LOADER_TEST_DATABASE` names another database, as for the crate's own tests. The rotation needs one.

## The feature map

`tests/feature_map.rs` checks each line.

| Feature | Line | Code |
| --- | --- | --- |
| The manifest, with a provider for each profile | `secretspec.toml:20` | `[profiles.production]` |
| A secret with a default | `secretspec.toml:15` | `default = "eu"` |
| An optional secret | `secretspec.toml:16` | `required = false` |
| A provider that needs a feature of this crate | `Cargo.toml:22` | `features = ["vault"]` |
| The manifest in the binary, with `Manifest::embedded` | `src/main.rs:8` | `Manifest::embedded` |
| The load at startup, with `Manifest::load` | `src/main.rs:9` | `manifest.load()?` |
| The error of a load, which `main` returns | `src/main.rs:7` | `Result<ExitCode, Error>` |
| The function that reads the password, with `Manifest::password` | `src/main.rs:10` | `manifest.password("DB_PASSWORD")?` |
| The values, for `with_envs` | `src/main.rs:13` | `.with_envs(values)` |
| The password of each new connection, for a server alone | `src/main.rs:21` | `connection.password_provider(password)` |
| A `configure` that loads nothing | `src/app.rs:8` | `pub fn configure()` |
| A test application with values of its own | `src/testing.rs:10` | `.with_envs([` |
| The configuration that a secret fills | `src/payments.rs:8` | `#[env("PAYMENTS_KEY")]` |
| A value that no child process gets | `src/console.rs:23` | `var_os` |
| A test that the test application contacts no provider | `tests/application.rs:13` | `fn the_test_application_contacts_no_provider` |
| A test of a missing secret | `tests/binary.rs:60` | `fn a_missing_secret_stops_the_application_with_its_name` |
| A test of a rotation without a restart | `tests/binary.rs:78` | `fn a_password_rotates_while_the_application_runs` |
