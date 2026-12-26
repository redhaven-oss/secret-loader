//! A model of an application that loads its secrets and opens connections: the load at startup,
//! the password read of each new connection, its login, and a rotation of the password. Stateright
//! checks the properties in each order of their steps, with a crash of the application, a timeout
//! of the load or of a connection, or an error of the vault at any step.
//!
//! A step is the code of one task between two `.await`s, or one read of the vault, so a step runs
//! whole. The doc of each step names the functions that it models. `tests/architecture.rs` checks
//! that they exist, and that `AWAITS` has the `.await`s that they have in src/.
//!
//! A rotation is two steps, one in the vault and one in the database, in either order. Between
//! them, the two differ, and the database refuses the vault's password.
//!
//! A password is its version: each rotation raises it by one. So an older password is a smaller
//! number.
//!
//! A timeout leaves the thread of its read behind. No one reads the result of that thread, so the
//! model has no step for it.
//!
//! A `fault!` scenario breaks its properties: a fault that the code would have if it did what the
//! scenario says. It fails when the model no longer breaks them.

use std::collections::BTreeSet;

use stateright::{Checker, Expectation, Model, Property};

/// The `async fn`s of src/ that the functions of the model call, and that the model has no step
/// of their own for, each with why. `tests/architecture.rs` fails on a call of any other `async fn`
/// of src/ that no doc of the model names.
#[expect(dead_code, reason = "tests/architecture.rs reads it")]
const OUTSIDE_THE_MODEL: &[(&str, &str)] = &[];

/// The calls that each function of the model awaits, in the order of its code. Another task can
/// run at each `.await`, so the steps of the model follow them. `tests/architecture.rs` reads the
/// same list from src/, and fails when the code changes. Then change the model first, and this
/// list after it.
#[expect(dead_code, reason = "tests/architecture.rs reads it")]
const AWAITS: &[(&str, &[&str])] = &[
    ("password::current", &["spawn_blocking(read)"]),
    ("values::collect", &[]),
    ("vault::load", &[]),
    ("vault::read", &[]),
];

/// How many secrets the manifest declares. Each one is required. The first is the password.
const SECRETS: usize = 2;

/// Where the application's `main` is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Main {
    /// Before a start.
    Stopped,
    /// `vault::load`: the read of one secret, after the `read` ones before it.
    Load { read: usize },
    /// `values::collect`: the values of the whole load, or an error.
    Collect,
    /// The application has its values, and opens connections.
    Running,
    /// `main` returned the error of the load.
    Refused,
}

/// Where a connection is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    /// Not open. The pool opens it while it has attempts left.
    Closed,
    /// `password::current`: the read waits for a thread of the blocking pool.
    Ask,
    /// `vault::read`, on that thread: the read of the password.
    Read,
    /// `password::current` returned, and the database checks the password.
    LogIn { password: u8 },
    /// The database took the password.
    Open,
    /// The database refused the password.
    Refused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Connection {
    step: Step,
    attempts: usize,
    /// The vault's password when the read began.
    began: u8,
    /// The vault and the database agreed when the read began, and at each step since.
    agreed: bool,
    /// It logged in, and the application hasn't crashed since.
    logged_in: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct State {
    /// The vault has no value for the last secret.
    missing: bool,
    /// The vault's password.
    vault: u8,
    /// The database's password.
    database: u8,
    /// The password in SecretSpec's cache, which a load fills.
    cache: Option<u8>,
    main: Main,
    starts: usize,
    /// How many secrets the application got.
    given: usize,
    connections: Vec<Connection>,
    faults: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Action {
    /// The next step of `main`.
    Main,
    /// The next step of a connection.
    Connection(usize),
    RotateVault,
    RotateDatabase,
    /// The application's process ends, with each of its connections.
    Crash,
    /// The vault fails the load.
    LoadError,
    /// The time limit of the load ends.
    LoadTimeout,
    /// The vault fails the read of a connection.
    ReadError(usize),
    /// The connection's `acquire_timeout` ends.
    Timeout(usize),
}

/// Which side of a rotation changes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum First {
    Vault,
    Database,
}

struct Application {
    connections: usize,
    /// How many times each connection opens, at most.
    attempts: usize,
    starts: usize,
    rotations: u8,
    first: First,
    faults: usize,
    /// The provider reads the password through SecretSpec's cache.
    reads_the_cache: bool,
}

impl Connection {
    fn can_step(&self) -> bool {
        match self.step {
            Step::Open => false,
            Step::Closed | Step::Refused => self.attempts > 0,
            _ => true,
        }
    }

    fn is_opening(&self) -> bool {
        matches!(self.step, Step::Ask | Step::Read | Step::LogIn { .. })
    }
}

impl State {
    fn can_step(&self) -> bool {
        match self.main {
            Main::Stopped | Main::Refused => self.starts > 0,
            Main::Load { .. } | Main::Collect => true,
            Main::Running => self.connections.iter().any(Connection::can_step),
        }
    }
}

impl Model for Application {
    type State = State;
    type Action = Action;

    fn init_states(&self) -> Vec<State> {
        let connection = Connection {
            step: Step::Closed,
            attempts: self.attempts,
            began: 0,
            agreed: false,
            logged_in: false,
        };
        [false, true]
            .map(|missing| State {
                missing,
                vault: 0,
                database: 0,
                cache: None,
                main: Main::Stopped,
                starts: self.starts,
                given: 0,
                connections: vec![connection; self.connections],
                faults: 0,
            })
            .to_vec()
    }

    fn actions(&self, state: &State, actions: &mut Vec<Action>) {
        let fault = state.faults < self.faults;
        match state.main {
            Main::Stopped | Main::Refused => {
                if state.starts > 0 {
                    actions.push(Action::Main);
                }
            }
            Main::Load { .. } => {
                actions.push(Action::Main);
                if fault {
                    actions.extend([Action::Crash, Action::LoadError, Action::LoadTimeout]);
                }
            }
            Main::Collect => {
                actions.push(Action::Main);
                if fault {
                    actions.push(Action::Crash);
                }
            }
            Main::Running => {
                for (index, connection) in state.connections.iter().enumerate() {
                    if connection.can_step() {
                        actions.push(Action::Connection(index));
                    }
                    if fault && connection.is_opening() {
                        actions.push(Action::Timeout(index));
                    }
                    if fault && connection.step == Step::Read {
                        actions.push(Action::ReadError(index));
                    }
                }
                if fault {
                    actions.push(Action::Crash);
                }
            }
        }
        let (ahead, behind, rotate, follow) = match self.first {
            First::Vault => (
                state.vault,
                state.database,
                Action::RotateVault,
                Action::RotateDatabase,
            ),
            First::Database => (
                state.database,
                state.vault,
                Action::RotateDatabase,
                Action::RotateVault,
            ),
        };
        if ahead > behind {
            actions.push(follow);
        } else if ahead < self.rotations {
            actions.push(rotate);
        }
    }

    fn next_state(&self, last: &State, action: Action) -> Option<State> {
        let mut state = last.clone();
        match action {
            Action::Main => step_main(&mut state),
            Action::Connection(index) => self.step(&mut state, index),
            Action::RotateVault | Action::RotateDatabase => {
                if action == Action::RotateVault {
                    state.vault += 1;
                } else {
                    state.database += 1;
                }
                for connection in &mut state.connections {
                    connection.agreed = false;
                }
            }
            Action::Crash => {
                state.main = Main::Stopped;
                state.given = 0;
                for connection in &mut state.connections {
                    connection.step = Step::Closed;
                    connection.logged_in = false;
                }
                state.faults += 1;
            }
            Action::LoadError | Action::LoadTimeout => {
                state.main = Main::Refused;
                state.faults += 1;
            }
            Action::ReadError(index) | Action::Timeout(index) => {
                state.connections[index].step = Step::Closed;
                state.faults += 1;
            }
        }
        Some(state)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        let mut properties =
            vec![
                Property::<Self>::always(
                    "the application never starts when a required secret is missing",
                    |_, state| !(state.missing && state.main == Main::Running),
                ),
                Property::<Self>::always("a failed load passes no secret", |_, state| {
                    if state.main == Main::Running {
                        state.given == SECRETS
                    } else {
                        state.given == 0
                    }
                }),
                Property::<Self>::always(
                    "a password is no older than the vault's when its read began",
                    |_, state| {
                        state.connections.iter().all(|connection| {
                            !matches!(connection.step, Step::LogIn { password }
                            if password < connection.began)
                        })
                    },
                ),
                Property::<Self>::always(
                    "a connection that logged in keeps working through a rotation",
                    |_, state| {
                        state.connections.iter().all(|connection| {
                            !connection.logged_in || connection.step == Step::Open
                        })
                    },
                ),
                Property::<Self>::always(
                    "a new connection logs in when the vault and the database agree",
                    |_, state| {
                        state.connections.iter().all(|connection| {
                            !connection.agreed || connection.step != Step::Refused
                        })
                    },
                ),
                Property::<Self>::always("the application and each connection can finish", {
                    |_, state| {
                        let finished = |connection: &Connection| {
                            connection.step == Step::Open || connection.attempts == 0
                        };
                        state.can_step()
                            || state.main != Main::Running
                            || state.connections.iter().all(finished)
                    }
                }),
                Property::<Self>::sometimes("a load with a missing secret fails", |_, state| {
                    state.missing && state.main == Main::Refused && state.faults == 0
                }),
                Property::<Self>::sometimes("a connection logs in", |_, state| {
                    state
                        .connections
                        .iter()
                        .any(|connection| connection.logged_in)
                }),
            ];
        if self.rotations > 0 {
            properties.extend(of_a_rotation());
        }
        if self.faults > 0 {
            properties.push(Property::<Self>::sometimes(
                "a connection logs in after a fault",
                |_, state| {
                    state.faults > 0
                        && state
                            .connections
                            .iter()
                            .any(|connection| connection.logged_in)
                },
            ));
        }

        properties
    }
}

/// What a model with a rotation reaches.
fn of_a_rotation() -> [Property<Application>; 3] {
    [
        Property::<Application>::sometimes(
            "a rotation ends while the application runs",
            |_, state| {
                state.main == Main::Running && state.vault > 0 && state.vault == state.database
            },
        ),
        Property::<Application>::sometimes(
            "the database refuses a login in a rotation",
            |_, state| {
                state
                    .connections
                    .iter()
                    .any(|connection| connection.step == Step::Refused)
            },
        ),
        Property::<Application>::sometimes(
            "a connection logs in with the new password",
            |_, state| {
                state
                    .connections
                    .iter()
                    .any(|connection| connection.logged_in && connection.began > 0)
            },
        ),
    ]
}

/// The next step of `main`. A load reads each secret from the vault, and fills the cache.
fn step_main(state: &mut State) {
    state.main = match state.main {
        Main::Stopped | Main::Refused => {
            state.starts -= 1;
            Main::Load { read: 0 }
        }
        Main::Load { read } => {
            if read == 0 {
                state.cache = Some(state.vault);
            }
            if read + 1 == SECRETS {
                Main::Collect
            } else {
                Main::Load { read: read + 1 }
            }
        }
        Main::Collect if state.missing => Main::Refused,
        Main::Collect => {
            state.given = SECRETS;
            Main::Running
        }
        Main::Running => Main::Running,
    };
}

impl Application {
    fn step(&self, state: &mut State, index: usize) {
        let mut connection = state.connections[index];
        connection.step = match connection.step {
            Step::Closed | Step::Refused => {
                connection.attempts -= 1;
                connection.agreed = false;
                Step::Ask
            }
            Step::Ask => {
                connection.began = state.vault;
                connection.agreed = state.vault == state.database;
                Step::Read
            }
            Step::Read => {
                let cached = state.cache.filter(|_| self.reads_the_cache);
                Step::LogIn {
                    password: cached.unwrap_or(state.vault),
                }
            }
            Step::LogIn { password } if password == state.database => {
                connection.logged_in = true;
                Step::Open
            }
            Step::LogIn { .. } => Step::Refused,
            Step::Open => Step::Open,
        };
        state.connections[index] = connection;
    }
}

fn check(application: Application) {
    application.checker().spawn_bfs().join().assert_properties();
}

/// Checks that the model breaks each property of `faults`, and keeps each other one.
fn check_fault(application: Application, faults: &[&str]) {
    let expected: BTreeSet<&str> = application
        .properties()
        .iter()
        .filter(|property| {
            property.expectation != Expectation::Always || faults.contains(&property.name)
        })
        .map(|property| property.name)
        .collect();

    let checker = application.checker().spawn_bfs().join();
    let found: BTreeSet<&str> = checker.discoveries().keys().copied().collect();
    assert_eq!(
        found, expected,
        "\nThe model no longer breaks only {faults:?}. If the scenario's code doesn't have the \
         fault now, move this scenario from `fault!` to `scenario!`.\n"
    );
}

/// A test of an application whose password rotates, in the vault first and in the database first.
macro_rules! scenario {
    ($name:ident, connections: $connections:expr, attempts: $attempts:expr, starts: $starts:expr, rotations: $rotations:expr, faults: $faults:expr) => {
        mod $name {
            use super::*;

            #[test]
            fn in_the_vault_first() {
                check(Application {
                    connections: $connections,
                    attempts: $attempts,
                    starts: $starts,
                    rotations: $rotations,
                    first: First::Vault,
                    faults: $faults,
                    reads_the_cache: false,
                });
            }

            #[test]
            fn in_the_database_first() {
                check(Application {
                    connections: $connections,
                    attempts: $attempts,
                    starts: $starts,
                    rotations: $rotations,
                    first: First::Database,
                    faults: $faults,
                    reads_the_cache: false,
                });
            }
        }
    };
}

/// A scenario of a provider that reads the password from a cache, which breaks the properties
/// `$faults`.
macro_rules! fault {
    ($name:ident, connections: $connections:expr, attempts: $attempts:expr, rotations: $rotations:expr, $faults:expr) => {
        mod $name {
            use super::*;

            #[test]
            fn in_the_vault_first() {
                let application = Application {
                    connections: $connections,
                    attempts: $attempts,
                    starts: 1,
                    rotations: $rotations,
                    first: First::Vault,
                    faults: 0,
                    reads_the_cache: true,
                };
                check_fault(application, &$faults);
            }

            #[test]
            fn in_the_database_first() {
                let application = Application {
                    connections: $connections,
                    attempts: $attempts,
                    starts: 1,
                    rotations: $rotations,
                    first: First::Database,
                    faults: 0,
                    reads_the_cache: true,
                };
                check_fault(application, &$faults);
            }
        }
    };
}

scenario!(one_connection, connections: 1, attempts: 3, starts: 3, rotations: 2, faults: 2);
scenario!(two_connections, connections: 2, attempts: 2, starts: 2, rotations: 2, faults: 2);
scenario!(three_connections, connections: 3, attempts: 2, starts: 2, rotations: 1, faults: 1);
scenario!(two_connections_without_a_fault, connections: 2, attempts: 2, starts: 1, rotations: 2, faults: 0);
scenario!(a_password_that_stays, connections: 2, attempts: 1, starts: 1, rotations: 0, faults: 0);

// SecretSpec reads a password with a cached route from its cache, for as long as `max_age`. So the
// crate refuses such a route. `docs/design.md` says how it finds one.
fault!(
    a_provider_that_reads_from_a_cache,
    connections: 2,
    attempts: 2,
    rotations: 1,
    [
        "a password is no older than the vault's when its read began",
        "a new connection logs in when the vault and the database agree",
    ]
);
