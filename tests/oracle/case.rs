//! A case of the oracle: the steps of one application, its vault, and its database.

use std::fmt;

use crate::rng::Choices;

/// The secrets that a step can take out of the vault. Each one is required.
pub const REQUIRED: [&str; 2] = ["DB_PASSWORD", "API_KEY"];

#[derive(Clone, Copy, Debug)]
pub enum Step {
    /// The application opens this many connections at once.
    Open(usize),
    /// The vault gets the next password, or the one that the database has already.
    RotateVault,
    /// The database gets the next password, or the one that the vault has already.
    RotateDatabase,
    /// The vault rotates while a password is read.
    ReadInRotation,
    /// The application stops and starts again, with a new load.
    Restart,
    /// Each read of the vault fails from now on.
    Outage,
    /// The vault loses a secret of `REQUIRED`.
    Lose(&'static str),
    /// The outage ends, and the vault has each secret again.
    Mend,
}

#[derive(Debug)]
pub struct Case(pub Vec<Step>);

impl Case {
    pub fn generate(choices: &mut Choices) -> Self {
        let steps = (0..=choices.below(12)).map(|_| match choices.below(12) {
            0..=2 => Step::Open(1 + choices.below(3)),
            3 | 4 => Step::RotateVault,
            5 | 6 => Step::RotateDatabase,
            7 => Step::ReadInRotation,
            8 => Step::Restart,
            9 => Step::Mend,
            10 => Step::Lose(choices.pick(&REQUIRED)),
            _ => Step::Outage,
        });
        Self(steps.collect())
    }
}

impl fmt::Display for Case {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, step) in self.0.iter().enumerate() {
            writeln!(formatter, "  {}. {step:?}", index + 1)?;
        }
        Ok(())
    }
}
