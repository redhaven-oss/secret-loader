use std::collections::HashMap;
use std::env;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use secretspec::{NamedResolution, ResolutionStatus, Secret, SecretSpecError, Secrets, Spec};

use crate::error::{Error, Problem};
use crate::values::{self, Read, Reads, Values};

const PROVIDER_VARIABLE: &str = "SECRETSPEC_PROVIDER";
const PROBE: &str = "SECRET_LOADER_PROBE";
const NOT_CACHED: &str = "does not use a cached provider route";
const DERIVED: &str = "is derived and has no provider cache";

pub(crate) enum Source {
    Text(String),
    File(PathBuf),
}

enum Route {
    Direct,
    Derived,
    Cached,
    Undeclared,
}

#[expect(
    clippy::disallowed_methods,
    reason = "SecretSpec's API blocks, and nothing can stop it. The caller waits for the thread, up to \
              the limit"
)]
pub(crate) fn load(source: Arc<Source>, limit: Duration) -> Result<Values, Error> {
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("secret-load".to_owned())
        .spawn(move || sender.send(load_all(&source)))
        .map_err(|_| Problem::Stopped)?;

    match receiver.recv_timeout(limit) {
        Ok(loaded) => loaded,
        Err(RecvTimeoutError::Timeout) => Err(Problem::Late { limit }.into()),
        Err(RecvTimeoutError::Disconnected) => Err(Problem::Stopped.into()),
    }
}

fn load_all(source: &Source) -> Result<Values, Error> {
    let mut secrets = open(spec(source)?)?;
    secrets.set_as_path_materializer(|_, _| Ok(env::temp_dir().join(PROBE)));
    let (report, mut resolved) = match secrets.validate().map_err(problem)? {
        Ok(valid) => (valid.report(), valid.resolved.secrets),
        Err(errors) => (errors.report(), HashMap::new()),
    };
    let reads = report.secrets.into_iter().map(|secret| {
        let read = match (secret.status, resolved.remove(&secret.name)) {
            _ if secret.as_path => Read::File,
            (ResolutionStatus::MissingRequired, _) => Read::Missing,
            (_, Some(value)) => Read::Value(value.to_vec()),
            (_, None) => Read::Absent,
        };
        (secret.name, read)
    });

    values::collect(Reads {
        secrets: reads.collect(),
        unmet: report
            .constraint_violations
            .iter()
            .map(ToString::to_string)
            .collect(),
        provider: report.provider,
        profile: report.profile,
    })
}

pub(crate) fn read(source: &Source, name: &str) -> Result<String, Error> {
    let read = uncached(source, name)?
        .resolve_named_bytes_read_only(name)
        .map_err(problem)?;
    let secret = name.to_owned();
    match read {
        NamedResolution::Undeclared => Err(Problem::Undeclared { secret }.into()),
        NamedResolution::Missing { .. } => Err(Problem::NoPassword { secret }.into()),
        NamedResolution::Resolved(resolved) => match resolved.value {
            None => Err(Problem::NoPassword { secret }.into()),
            Some(value) => String::from_utf8(value.to_vec())
                .map_err(|_| Problem::PasswordNotText { secret }.into()),
        },
    }
}

pub(crate) fn refuse_a_cache(source: &Source, name: &str) -> Result<(), Error> {
    uncached(source, name).map(drop)
}

fn uncached(source: &Source, name: &str) -> Result<Secrets, Error> {
    let spec = spec(source)?;
    let mut all: Vec<String> = spec
        .profiles()
        .filter_map(|profile| spec.secrets(profile))
        .flatten()
        .map(ToOwned::to_owned)
        .collect();
    all.sort();
    all.dedup();
    let cached = |route: String| {
        Err(Problem::Cached {
            secret: name.to_owned(),
            route,
        }
        .into())
    };

    refuse_a_cached_override(&spec, name)?;
    let secrets = open(spec)?;
    match route(&secrets, name)? {
        Route::Direct => Ok(secrets),
        Route::Cached => cached("its own route".to_owned()),
        Route::Undeclared => Err(Problem::Undeclared {
            secret: name.to_owned(),
        }
        .into()),
        Route::Derived => {
            for other in &all {
                if matches!(route(&secrets, other)?, Route::Cached) {
                    return cached(format!("the route of `{other}`"));
                }
            }
            Ok(secrets)
        }
    }
}

fn refuse_a_cached_override(spec: &Spec, name: &str) -> Result<(), Error> {
    let provider = env::var(PROVIDER_VARIABLE).unwrap_or_default();
    let (false, Some(profile)) = (provider.trim().is_empty(), spec.profiles().next()) else {
        return Ok(());
    };
    let profile = profile.to_owned();
    let probe = Secret::required("The provider of an override").providers([provider.trim()]);
    let with_probe = spec
        .to_builder()
        .add_secret(&profile, PROBE, probe)
        .build()
        .map_err(problem)?;
    let mut secrets = open(with_probe)?;
    secrets.set_profile(profile);
    match route(&secrets, PROBE)? {
        Route::Cached => Err(Problem::Cached {
            secret: name.to_owned(),
            route: format!("`{PROVIDER_VARIABLE}`"),
        }
        .into()),
        Route::Direct | Route::Derived | Route::Undeclared => Ok(()),
    }
}

fn route(secrets: &Secrets, name: &str) -> Result<Route, Error> {
    match secrets.clear_cache(Some(name)) {
        Ok(_) => Ok(Route::Cached),
        Err(SecretSpecError::SecretNotDefined { .. }) => Ok(Route::Undeclared),
        Err(SecretSpecError::ProviderOperationFailed(text)) if text.ends_with(NOT_CACHED) => {
            Ok(Route::Direct)
        }
        Err(SecretSpecError::ProviderOperationFailed(text)) if text.ends_with(DERIVED) => {
            Ok(Route::Derived)
        }
        Err(error) => Err(problem(error)),
    }
}

fn spec(source: &Source) -> Result<Spec, Error> {
    match source {
        Source::Text(text) => Spec::from_toml(text),
        Source::File(path) => Spec::try_from(path.as_path()),
    }
    .map_err(problem)
}

fn open(spec: Spec) -> Result<Secrets, Error> {
    Ok(Secrets::from_spec(spec)
        .map_err(problem)?
        .with_default_reason("redhaven-secret-loader gives the application its secrets"))
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "`Result::map_err` gives it the error"
)]
fn problem(error: SecretSpecError) -> Error {
    match &error {
        SecretSpecError::ProviderFeatureDisabled { provider, feature } => Problem::Feature {
            provider: provider.clone(),
            feature: (*feature).to_owned(),
        },
        other => Problem::SecretSpec { kind: other.kind() },
    }
    .into()
}
