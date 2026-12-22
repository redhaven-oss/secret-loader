use std::fmt::{self, Debug, Formatter};
use std::vec;

use crate::error::{Error, Problem, Unloaded};

/// The name and the value of each secret of a load.
///
/// Give it to `ApplicationBuilder::with_envs`. Its `Debug` shows the names alone.
#[derive(Clone, PartialEq, Eq)]
pub struct Values(Vec<(String, String)>);

impl Debug for Values {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_set()
            .entries(self.0.iter().map(|(name, _)| name))
            .finish()
    }
}

impl IntoIterator for Values {
    type Item = (String, String);
    type IntoIter = vec::IntoIter<(String, String)>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

#[cfg_attr(test, derive(Clone, Debug))]
pub(crate) enum Read {
    Value(Vec<u8>),
    File,
    Missing,
    Absent,
}

pub(crate) struct Reads {
    pub(crate) provider: String,
    pub(crate) profile: String,
    pub(crate) secrets: Vec<(String, Read)>,
    pub(crate) unmet: Vec<String>,
}

pub(crate) fn collect(reads: Reads) -> Result<Values, Error> {
    let mut values = Vec::new();
    let mut unloaded = Unloaded {
        provider: reads.provider,
        profile: reads.profile,
        missing: Vec::new(),
        unmet: reads.unmet,
        files: Vec::new(),
        not_text: Vec::new(),
    };
    for (name, read) in reads.secrets {
        match read {
            Read::Value(bytes) => match String::from_utf8(bytes) {
                Ok(value) => values.push((name, value)),
                Err(_) => unloaded.not_text.push(name),
            },
            Read::File => unloaded.files.push(name),
            Read::Missing => unloaded.missing.push(name),
            Read::Absent => {}
        }
    }
    let problems = [
        &unloaded.missing,
        &unloaded.unmet,
        &unloaded.files,
        &unloaded.not_text,
    ];
    if problems.iter().all(|names| names.is_empty()) {
        Ok(Values(values))
    } else {
        Err(Problem::Load(unloaded).into())
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const MARK: &str = "s3cr3t";

    fn read() -> impl Strategy<Value = Read> {
        prop_oneof![
            any::<u32>().prop_map(|n| Read::Value(format!("{MARK}{n}").into_bytes())),
            any::<u8>().prop_map(|n| {
                let mut bytes = MARK.as_bytes().to_vec();
                bytes.extend([0xff, n]);
                Read::Value(bytes)
            }),
            Just(Read::File),
            Just(Read::Missing),
            Just(Read::Absent),
        ]
    }

    proptest! {
        #[test]
        fn a_load_gives_each_value_or_names_each_problem(
            reads in prop::collection::vec(read(), 0..8),
            unmet in prop::bool::weighted(0.2),
        ) {
            let named: Vec<(String, Read)> = reads
                .into_iter()
                .enumerate()
                .map(|(index, read)| (format!("SECRET_{index}"), read))
                .collect();
            let mut expected = Vec::new();
            let mut wrong = Vec::new();
            for (name, read) in &named {
                match read {
                    Read::Value(bytes) => match std::str::from_utf8(bytes) {
                        Ok(text) => expected.push((name.clone(), text.to_owned())),
                        Err(_) => wrong.push(name.clone()),
                    },
                    Read::File | Read::Missing => wrong.push(name.clone()),
                    Read::Absent => {}
                }
            }
            let group = "one of the group `keys`".to_owned();
            let unmet: Vec<String> = unmet.then_some(group.clone()).into_iter().collect();
            let fails = !wrong.is_empty() || !unmet.is_empty();

            let loaded = collect(Reads {
                provider: "dotenv:.env".into(),
                profile: "production".into(),
                secrets: named,
                unmet,
            });

            let debug = format!("{loaded:?}");
            prop_assert!(!debug.contains(MARK));
            match loaded {
                Ok(values) => {
                    prop_assert!(!fails);
                    prop_assert_eq!(values.into_iter().collect::<Vec<_>>(), expected);
                }
                Err(error) => {
                    prop_assert!(fails);
                    let text = error.to_string();
                    prop_assert!(!text.contains(MARK));
                    prop_assert!(text.contains("`production`") && text.contains("`dotenv:.env`"));
                    for name in &wrong {
                        prop_assert!(text.contains(&format!("`{name}`")), "{text} lacks {name}");
                    }
                    for (name, _) in &expected {
                        prop_assert!(!text.contains(name.as_str()), "{text} names {name}");
                    }
                }
            }
        }
    }
}
