# Contributing

Each rule of this crate is a check, and each failure names its fix. [`AGENTS.md`](AGENTS.md) lists the checks. It is for people as much as for agents, so read it first.

## Set up

- Rust 1.99 or later. `rust-version` in `Cargo.toml` names it.
- `cargo install cargo-nextest cargo-mutants cargo-semver-checks`. `scripts/mutants-in-diff` needs the first two, and `scripts/semver` needs the third.
- Docker, to run the tests on a database server and with real vaults.
- For `scripts/vaults`: `curl`, `jq`, `openssl`, [age](https://age-encryption.org), and [SOPS](https://getsops.io). `apt-get install age` and `go install github.com/getsops/sops/v3/cmd/sops@v3.13.3` get the last two.

## Before you push

1. Run `scripts/check`. It runs what CI runs on SQLite.
2. If your change reaches a database, run the tests on each server too. Start them as CI does:

   ```sh
   docker run -d --rm --name secret-loader-pg -e POSTGRES_PASSWORD=secret -e POSTGRES_DB=secret_loader -p 5432:5432 postgres:17
   docker run -d --rm --name secret-loader-mysql -e MYSQL_ROOT_PASSWORD=secret -e MYSQL_DATABASE=secret_loader -p 3306:3306 mysql:8.4
   docker run -d --rm --name secret-loader-mariadb -e MARIADB_ROOT_PASSWORD=secret -e MARIADB_DATABASE=secret_loader -p 3307:3306 mariadb:11.7
   ```

   Then `SECRET_LOADER_TEST_DATABASE` names the server for `cargo test`:

   ```sh
   SECRET_LOADER_TEST_DATABASE=postgres://postgres:secret@127.0.0.1:5432/secret_loader cargo test
   SECRET_LOADER_TEST_DATABASE=mysql://root:secret@127.0.0.1:3306/secret_loader cargo test
   SECRET_LOADER_TEST_DATABASE=mariadb://root:secret@127.0.0.1:3307/secret_loader cargo test
   ```

   Without `SECRET_LOADER_TEST_DATABASE`, the tests run on SQLite. MariaDB runs as production has it, with `innodb_snapshot_isolation` on, its default from 11.6.2.
3. If your change reaches a vault, or raises the version of SecretSpec, run `scripts/vaults`.
4. Run `scripts/mutants-in-diff --last`. A missed mutant is a changed line that no test checks. Add a test that fails for it. If a line runs only on a server, run the script on that server first, with `SECRET_LOADER_TEST_DATABASE` set.

## When a check fails

Read its message. It says what is wrong and how to fix it. Fix the code, not the check.

If you think a check is wrong, change it in a pull request of its own, and say why. A check is a rule of the crate, so its owner reviews the change.

## Pull requests

Branch from `main`, and open the pull request against `main`. A pull request merges when:

- The owner in [`.github/CODEOWNERS`](.github/CODEOWNERS) approves it. The owner's own pull request needs no approval.
- The `rules` job of CI warns on each file that holds rules. `.github/CODEOWNERS` names those files by their path.
- Each CI job passes: `tests`, `vaults`, `semver`, `rules`, and `mutants (0)` to `mutants (3)`. CI runs the tests on SQLite, PostgreSQL, MySQL, and MariaDB.
- Each review conversation is resolved.

A push after an approval cancels the approval.

Two rulesets of GitHub enforce these. `Checks` asks for the jobs `passed`, which needs each other job, and `age`. Nobody can bypass it. `Owner` asks for the approval. A pull request that changes only versions of other people's packages, or of Rust, needs no approval when each new version is at least 3 days old. A breaking version of a crate needs one when our public API has its types. The daily run's move to a new `laravel-rust` needs none either, and its merge publishes the new versions of our crates. Both can also hold a repair of our code that Claude made, and need no approval when no test is gone or silenced, and no file that `.github/CODEOWNERS` lists by its path changes. `age` checks this.

A break of the public API needs a new minor version in `Cargo.toml`. The `semver` job fails until it has one.

## The model of the secrets

`tests/secrets_model.rs` is a Stateright model of an application that loads its secrets and opens connections while the password rotates. The application can crash, a connection can time out, and the vault can fail, at any step. It checks each order of the steps. `cargo test --test secrets_model` runs it in a few seconds.

Its `AWAITS` lists the `.await`s of each function of `src/password.rs` that it models, in their order. Change the model's steps first, so that the model checks the new code, and `AWAITS` after them.

## The oracle

`tests/oracle/` runs random steps of an application: rotations in the vault and in the database, new connections, outages of the vault, lost secrets, and restarts. After each step, it checks the properties of the model. It runs in a process of its own, and then searches all that the process wrote for a value. On SQLite, which has no users, it compares the two passwords in the place of a login. `cargo test` runs it with a fixed seed, so each run is the same. To run it with another seed and more steps:

```sh
SECRET_LOADER_ORACLE_SEED=7 SECRET_LOADER_ORACLE_STEPS=1000 cargo test --test oracle
```

A failure prints the seed, the step, and the smallest case that still fails. `.github/workflows/oracle.yml` runs it each night on each database, with the run's ID as the seed. A failure there prints the seed: run it again with that seed.

## The tests with Tenantry

`with-tenantry/` is a member of the workspace that is never published. Its tests start an application with Tenantry, in its mode with a database for each tenant, so the published crate never depends on Tenantry. `cargo test` runs them, on the database that `SECRET_LOADER_TEST_DATABASE` names.

## The vaults

`scripts/vaults` starts real vaults in Docker, on ports of this machine alone, runs `tests/vaults.rs` with them, and removes them. CI runs the same script on each pull request. `scripts/vaults kubernetes` runs the test of one vault. The first run downloads their images, and the package of the AWS Emulator, which has 270 MB. AWS makes no image of it, so the script builds one. It checks the package's SHA-256, and turns its telemetry off. For a new version of the emulator, check AWS's signature of the package with `rpmkeys --checksig` before you change the sum.

Each test stores its values with the vault's own API or tool, and never with SecretSpec. It checks a load with missing secrets and a whole one, a password rotation with a login to PostgreSQL, a vault that gives no answer, a login that the vault refuses, and that nothing prints a value.

To add a vault, start it in `scripts/vaults`, add its feature there and to `[[test]]` in `Cargo.toml`, and give `check` its address, its way to store a value, and what breaks it.

## The showcase

`examples/showcase` is an application that gets its secrets from a vault. It is a package outside the workspace, with its own lock file. `scripts/check` runs its clippy and its tests, which start its binary. Its README maps each feature of the crate to its line, and a test checks each line.

## The maintenance

[redhaven-maintenance](https://github.com/redhaven-oss/redhaven-maintenance) looks after this repository. Its daily run opens the pull requests that move the crate to a new `laravel-rust`, and tests it with the framework's next release. Renovate opens the ones for other crates, for Actions, and for Rust. When one breaks our code, the daily run lets Claude repair it there.

`.github/shared.sha256` names the files that are the same in each Red Haven repository. `scripts/check` fails when one of them changes here. Change it in `shared/` of redhaven-maintenance, which then opens a pull request here.

`rust-toolchain.toml` names the version of Rust that CI uses, and `rustup` installs it on the first run of `cargo`.

## Agents

Claude Code reads [`CLAUDE.md`](CLAUDE.md), which loads `AGENTS.md`. A hook in `.claude/settings.json` runs `scripts/check` before the agent stops. Other agents read `AGENTS.md`.

An agent works with your account. So its pull requests are yours, and you answer for them in review.

## Releases

A pull request releases when it raises the version in `Cargo.toml` and merges. On that push to `main`, `.github/workflows/release.yml` checks the crate, publishes it to crates.io, and tags the commit, such as `v0.1.0`.
