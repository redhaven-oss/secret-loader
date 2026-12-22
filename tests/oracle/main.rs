//! The secrets oracle: random rotations, new connections, outages of the vault, lost secrets, and
//! restarts, of an application that logs in to a real database. After each step, the oracle checks
//! what the application got against what the steps say:
//!
//! - The application starts when each required secret has a value, with exactly the vault's values.
//!   Else it doesn't start, and the error names each missing secret.
//! - A password is no older than the vault's when its read began.
//! - A new connection logs in when the vault and the database agree, and only then.
//! - A connection that logged in keeps working.
//! - No error and no `Debug` output holds a value. No log does, nor SecretSpec's own log: the
//!   oracle runs in a process of its own, and searches all that it printed.
//!
//! SQLite has no users. There, the oracle compares the password that the function gives with the
//! database's, in the place of a login.
//!
//! Each run has the same seed and the same steps. For another run, set `SECRET_LOADER_ORACLE_SEED`,
//! and `SECRET_LOADER_ORACLE_STEPS` for the cases:
//!
//! ```sh
//! SECRET_LOADER_ORACLE_SEED=7 SECRET_LOADER_ORACLE_STEPS=1000 cargo test --test oracle
//! ```
//!
//! A failure prints both, and the smallest case that still fails.

mod case;
#[path = "../common/mod.rs"]
mod common;
mod rng;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::fs;
use std::pin::Pin;
use std::time::Instant;

use laravel::config::database::PasswordRequest;
use laravel::db::{self, Connection, Transaction};
use laravel::testing::prelude::*;
use redhaven_secret_loader::Manifest;
use tracing::instrument::WithSubscriber;
use tracing::subscriber::NoSubscriber;

use self::case::{Case, Step};
use self::common::server::User;
use self::common::{Vault, alone};
use self::rng::{Choices, Run, simpler};

/// Each value of a secret holds this text, and nothing else that the oracle prints does.
const MARK: &str = "s3cr3t";

const SECRETS: &str = r#"
DB_PASSWORD = { description = "The user's password", providers = ["plain"] }
API_KEY = { description = "A key", providers = ["plain"] }
REGION = { description = "Has a default", default = "s3cr3t-region", providers = ["plain"] }
SENTRY_DSN = { description = "Has no value", required = false, providers = ["plain"] }
"#;

/// The password of the rotation `version`.
fn password(version: u32) -> String {
    format!("{MARK}{version}")
}

type Password = Pin<Box<dyn Future<Output = laravel::Result<String>> + Send>>;

/// An application that started, with its open connections.
struct Started {
    read: Box<dyn Fn(PasswordRequest) -> Password>,
    /// Its pool on a server. `None` on SQLite.
    pool: Option<Connection>,
    open: Vec<Transaction<'static>>,
}

/// The server's user that the application logs in as, with the connection that changes it.
struct Server {
    user: User,
    administrator: Connection,
}

struct World<'a> {
    vault: &'a Vault,
    manifest: Manifest,
    server: Option<&'a Server>,
    /// The version of the password in the vault, and in the database.
    versions: [u32; 2],
    lost: BTreeSet<&'static str>,
    down: bool,
    application: Option<Started>,
}

/// What one case did, for the tally.
#[derive(Default)]
struct Did {
    starts: usize,
    refused_starts: usize,
    logins: usize,
    refused_logins: usize,
}

/// The text of an error. It fails when the text or the `Debug` output holds a value.
fn text_of(error: &(impl ToString + Debug)) -> Result<String, String> {
    let text = error.to_string();
    for printed in [&text, &format!("{error:?}"), &format!("{error:#?}")] {
        if printed.contains(MARK) {
            return Err(format!("an error holds a value: {printed}"));
        }
    }
    Ok(text)
}

fn ensure(holds: bool, broken: impl FnOnce() -> String) -> Result<(), String> {
    if holds { Ok(()) } else { Err(broken()) }
}

impl World<'_> {
    /// Writes the vault's values, unless it is down.
    fn store(&self) {
        if self.down {
            return;
        }
        let password = password(self.versions[0]);
        let values = [
            ("DB_PASSWORD", password.as_str()),
            ("API_KEY", "s3cr3t-key"),
        ];
        let kept: Vec<_> = values
            .into_iter()
            .filter(|(name, _)| !self.lost.contains(name))
            .collect();
        self.vault.set(&kept);
    }

    async fn set_the_database(&self) {
        if let Some(Server {
            user,
            administrator,
        }) = self.server
        {
            // The driver can log each statement, and this one holds the password.
            user.set(administrator, &password(self.versions[1]))
                .with_subscriber(NoSubscriber::default())
                .await;
        }
    }

    /// The next version of one side: the other side's when that one is ahead.
    fn rotate(&mut self, side: usize) {
        let other = self.versions[1 - side];
        self.versions[side] =
            other.max(self.versions[side] + u32::from(other <= self.versions[side]));
    }

    /// The vault gives the password.
    fn answers(&self) -> bool {
        !self.down && !self.lost.contains("DB_PASSWORD")
    }

    async fn stop(&mut self) {
        if let Some(started) = self.application.take() {
            drop(started.open);
            if let Some(pool) = started.pool {
                pool.close().await;
            }
        }
    }

    /// Loads the secrets as `main` does, and connects the application's pool.
    async fn start(&mut self, did: &mut Did) -> Result<(), String> {
        self.stop().await;
        let starts = !self.down && self.lost.is_empty();
        let values = match self.manifest.load() {
            Ok(values) => values,
            Err(error) => {
                let text = text_of(&error)?;
                did.refused_starts += 1;
                ensure(!starts, || format!("the application didn't start: {text}"))?;
                let unnamed = |name: &&str| !text.contains(&format!("`{name}`"));
                let unnamed: Vec<_> = self
                    .lost
                    .iter()
                    .copied()
                    .filter(|name| unnamed(name))
                    .collect();
                return ensure(self.down || unnamed.is_empty(), || {
                    format!("the error doesn't name {unnamed:?}: {text}")
                });
            }
        };
        ensure(starts, || {
            format!("it started without {:?}, down: {}", self.lost, self.down)
        })?;
        let debug = format!("{values:?} {values:#?} {:?}", self.manifest);
        ensure(!debug.contains(MARK), || {
            format!("`Debug` holds a value: {debug}")
        })?;
        let expected = [
            ("API_KEY", "s3cr3t-key".to_owned()),
            ("DB_PASSWORD", password(self.versions[0])),
            ("REGION", "s3cr3t-region".to_owned()),
        ];
        let expected: BTreeMap<String, String> = expected
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect();
        ensure(
            values.into_iter().collect::<BTreeMap<_, _>>() == expected,
            || "the application got other values than the vault's".to_owned(),
        )?;

        let read = self
            .manifest
            .password("DB_PASSWORD")
            .map_err(|error| format!("no password function: {error}"))?;
        let pool = self.server.map(|server| {
            let connection = server.user.connection().password_provider(read.clone());
            db::manager().connect(connection).unwrap()
        });
        did.starts += 1;
        self.application = Some(Started {
            read: Box::new(read),
            pool,
            open: Vec::new(),
        });
        Ok(())
    }

    /// One login: on the server, or in its place a comparison of the two passwords.
    async fn log_in(&self, started: &Started) -> laravel::Result<Option<Transaction<'static>>> {
        if let Some(pool) = &started.pool {
            return pool.begin().await.map(Some);
        }
        let given = (started.read)(PasswordRequest::new("localhost", 0, "app")).await?;
        if given == password(self.versions[1]) {
            Ok(None)
        } else {
            Err(laravel::Error::msg("the database refused the password"))
        }
    }

    async fn open(&mut self, count: usize, did: &mut Did) -> Result<(), String> {
        let Some(mut started) = self.application.take() else {
            return Ok(());
        };
        let logs_in = self.answers() && self.versions[0] == self.versions[1];
        let (first, second, third) = tokio::join!(
            self.log_in(&started),
            async {
                if count > 1 {
                    Some(self.log_in(&started).await)
                } else {
                    None
                }
            },
            async {
                if count > 2 {
                    Some(self.log_in(&started).await)
                } else {
                    None
                }
            },
        );
        for login in [Some(first), second, third].into_iter().flatten() {
            match login {
                Ok(connection) => {
                    did.logins += 1;
                    started.open.extend(connection);
                    ensure(logs_in, || format!("a login with {:?}", self.versions))?;
                }
                Err(error) => {
                    did.refused_logins += 1;
                    let text = text_of(&error)?;
                    ensure(!logs_in, || format!("a login failed: {text}"))?;
                }
            }
        }
        // The pool has ten connections, and a later step opens three at most.
        started.open.truncate(6);
        self.application = Some(started);
        Ok(())
    }

    /// Reads the password while the vault rotates, then again after it.
    async fn read_in_a_rotation(&mut self) -> Result<(), String> {
        let Some(started) = self.application.take() else {
            return Ok(());
        };
        let before = self.versions[0];
        self.rotate(0);
        let read = || (started.read)(PasswordRequest::new("localhost", 0, "app"));
        let (during, ()) = tokio::join!(read(), async {
            tokio::task::yield_now().await;
            self.store();
        });
        let after = read().await;
        for (read, versions) in [
            (during, vec![before, self.versions[0]]),
            (after, vec![self.versions[0]]),
        ] {
            match read {
                Ok(given) => {
                    let allowed: Vec<_> = versions.iter().copied().map(password).collect();
                    ensure(self.answers() && allowed.contains(&given), || {
                        format!("a read gave another password than those of {versions:?}")
                    })?;
                }
                Err(error) => {
                    let text = text_of(&error)?;
                    ensure(!self.answers(), || format!("a read failed: {text}"))?;
                }
            }
        }
        self.application = Some(started);
        Ok(())
    }

    async fn step(&mut self, step: Step, did: &mut Did) -> Result<(), String> {
        match step {
            Step::Open(count) => self.open(count, did).await?,
            Step::RotateVault => {
                self.rotate(0);
                self.store();
            }
            Step::RotateDatabase => {
                self.rotate(1);
                self.set_the_database().await;
            }
            Step::ReadInRotation => self.read_in_a_rotation().await?,
            Step::Restart => self.start(did).await?,
            Step::Outage => {
                self.down = true;
                self.vault.fail();
            }
            Step::Lose(name) => {
                self.lost.insert(name);
                self.store();
            }
            Step::Mend => {
                self.down = false;
                self.lost.clear();
                self.vault.mend();
                self.store();
            }
        }
        for connection in self.application.iter_mut().flat_map(|app| &mut app.open) {
            let one = connection.query("SELECT 1").scalar::<i64>().await;
            ensure(matches!(one, Ok(Some(1))), || {
                format!("an open connection stopped working: {one:?}")
            })?;
        }
        Ok(())
    }
}

/// Runs `case` with a new password on both sides, and checks each step.
async fn execute(case: &Case, vault: &Vault, server: Option<&Server>) -> Result<Did, String> {
    let mut world = World {
        vault,
        manifest: vault.manifest(SECRETS),
        server,
        versions: [0, 0],
        lost: BTreeSet::new(),
        down: false,
        application: None,
    };
    let mut did = Did::default();
    vault.mend();
    world.store();
    world.set_the_database().await;

    let mut result = world.start(&mut did).await;
    for (index, step) in case.0.iter().enumerate() {
        if result.is_err() {
            break;
        }
        result = world
            .step(*step, &mut did)
            .await
            .map_err(|broken| format!("step {}, {step:?}: {broken}", index + 1));
    }
    world.stop().await;
    result.map(|()| did)
}

/// The smallest case that still fails, from the choices of one that does.
async fn shrink(
    made: Vec<usize>,
    case: Case,
    failure: String,
    vault: &Vault,
    server: Option<&Server>,
) -> (Case, String) {
    let mut best = (made, case, failure);
    let mut tries = 0;
    'smaller: while tries < 200 {
        for candidate in simpler(&best.0) {
            tries += 1;
            let mut choices = Choices::replay(candidate);
            let case = Case::generate(&mut choices);
            if let Err(failure) = execute(&case, vault, server).await {
                best = (choices.made().to_vec(), case, failure);
                continue 'smaller;
            }
        }
        break;
    }
    (best.1, best.2)
}

/// Runs the oracle in a process of its own, then searches all that it wrote for a value.
#[laravel::test]
async fn each_random_step_keeps_the_properties_of_the_model() {
    let home = Vault::new("oracle_home");
    let folder = home.folder().to_str().unwrap();
    let variables = [
        ("HOME", folder),
        ("XDG_STATE_HOME", folder),
        ("XDG_CONFIG_HOME", folder),
    ];
    let name = "each_random_step_keeps_the_properties_of_the_model";
    let Some(output) = alone(name, &variables) else {
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(std::io::stderr)
            .init();
        let app = Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .create();
        return app.scope(random_steps).await;
    };

    let printed = String::from_utf8_lossy(&output.stdout);
    let tally = printed
        .lines()
        .find(|line| line.contains("random steps on"));
    println!("{}", tally.expect("the oracle prints its tally"));
    let logs = String::from_utf8_lossy(&output.stderr);
    let mut written = vec![
        ("stdout", printed.to_string()),
        ("stderr", logs.to_string()),
    ];
    let audit = home.folder().join("secretspec/audit.log");
    written.push(("SecretSpec's log", fs::read_to_string(audit).unwrap()));
    for (place, text) in written {
        let line = text.lines().find(|line| line.contains(MARK));
        assert!(line.is_none(), "{place} holds a value: {line:?}");
        assert!(
            !text.is_empty(),
            "{place} is empty, so the oracle searched nothing"
        );
    }
}

async fn random_steps() {
    let run = Run::from_env();
    let vault = Vault::new("oracle");
    let server = User::new("oracle").map(|user| Server {
        administrator: user.administrator(),
        user,
    });
    let driver = server.as_ref().map_or("SQLite".to_owned(), |server| {
        format!("{:?}", server.administrator.driver())
    });
    let started = Instant::now();
    let mut tally = Did::default();
    let mut found = None;
    for step in 0..run.steps {
        let mut choices = run.step("random_steps", step);
        let case = Case::generate(&mut choices);
        match execute(&case, &vault, server.as_ref()).await {
            Ok(did) => {
                tally.starts += did.starts;
                tally.refused_starts += did.refused_starts;
                tally.logins += did.logins;
                tally.refused_logins += did.refused_logins;
            }
            Err(failure) => {
                let made = choices.made().to_vec();
                found = Some((
                    step,
                    shrink(made, case, failure, &vault, server.as_ref()).await,
                ));
                break;
            }
        }
    }
    if let Some(Server {
        user,
        administrator,
    }) = &server
    {
        user.drop(administrator).await;
    }
    println!(
        "random steps on {driver}, {run}: {} starts, {} refused, {} logins, {} refused, in {:.1?}",
        tally.starts,
        tally.refused_starts,
        tally.logins,
        tally.refused_logins,
        started.elapsed()
    );

    if let Some((step, (case, failure))) = found {
        panic!(
            "{run}: the case of step {step} failed on {driver}:\n{failure}\n\nThe smallest case \
             that fails:\n{case}"
        );
    }
}
