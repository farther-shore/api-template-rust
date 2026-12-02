//! Settings, read once from the environment. No other module reads it.

use std::collections::HashMap;
use std::fmt;
use std::time::Duration;

use farthershore_backend::SECRET_KEY_ENV;

/// The Farther Shore API base URL, for a deployment that is not served by
/// the production API. Unset means production.
const API_URL_ENV: &str = "FS_CORE_URL";

/// Everything the service reads from its environment, validated once at
/// startup.
#[derive(Clone)]
pub struct Config {
    /// The port to listen on.
    pub port: u16,
    /// The business's secret key.
    pub secret_key: String,
    /// The Farther Shore API base URL; `None` means the production API.
    pub api_url: Option<String>,
    /// The name this process reports, such as a pod name.
    pub instance_id: Option<String>,
    /// How logs are written.
    pub log_format: LogFormat,
    /// Which logs are written, in `RUST_LOG` syntax.
    pub log_filter: String,
    /// How long shutdown may take: finishing requests in flight, then
    /// waiting for usage that is still being delivered.
    pub shutdown_timeout: Duration,
    /// Where each environment's database is.
    pub database_urls: DatabaseUrls,
}

/// Connection strings for each environment's database. Farther Shore does
/// not deliver them: keep them in your host's secrets.
#[derive(Clone, Default)]
pub enum DatabaseUrls {
    /// No database is configured.
    #[default]
    None,
    /// `DATABASE_URLS_JSON`: environment slug to connection string, with
    /// production under `production`.
    BySlug(HashMap<String, String>),
    /// `NEON_BRANCH_URLS_JSON`: branch name to connection string, with
    /// production under `production`.
    ByBranch(HashMap<String, String>),
}

// Connection strings hold passwords, so only the keys are printed.
impl fmt::Debug for DatabaseUrls {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (shape, urls) = match self {
            Self::None => return f.write_str("None"),
            Self::BySlug(urls) => ("BySlug", urls),
            Self::ByBranch(urls) => ("ByBranch", urls),
        };
        let mut keys: Vec<&String> = urls.keys().collect();
        keys.sort();
        f.debug_tuple(shape).field(&keys).finish()
    }
}

/// How logs are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogFormat {
    /// One JSON object per line, for log collectors.
    Json,
    /// Human-readable, for a terminal.
    Pretty,
}

/// Every problem with the environment, reported together.
#[derive(Debug, thiserror::Error)]
#[error("invalid configuration: {}", .0.join("; "))]
pub struct ConfigError(Vec<String>);

impl Config {
    /// Reads the configuration from the process environment.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Reads the configuration from any source of variables.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        // Values are trimmed: secret files often end with a newline.
        let get = |name: &str| {
            lookup(name)
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        let mut problems = Vec::new();

        let secret_key = get(SECRET_KEY_ENV).unwrap_or_else(|| {
            problems.push(format!("{SECRET_KEY_ENV} is required"));
            String::new()
        });
        let port = match get("PORT").map(|port| port.parse::<u16>()) {
            None => 3000,
            Some(Ok(port)) => port,
            Some(Err(_)) => {
                problems.push("PORT must be a number from 0 to 65535".to_owned());
                0
            }
        };
        let log_format = match get("LOG_FORMAT").as_deref() {
            None | Some("json") => LogFormat::Json,
            Some("pretty") => LogFormat::Pretty,
            Some(other) => {
                problems.push(format!("LOG_FORMAT must be json or pretty, not {other:?}"));
                LogFormat::Json
            }
        };
        let shutdown_timeout = match get("SHUTDOWN_TIMEOUT_SECONDS").map(|s| s.parse::<u64>()) {
            None => Duration::from_secs(25),
            Some(Ok(seconds)) if seconds > 0 => Duration::from_secs(seconds),
            Some(_) => {
                problems.push("SHUTDOWN_TIMEOUT_SECONDS must be a whole number above 0".to_owned());
                Duration::ZERO
            }
        };

        let database_urls = database_urls(&get, &mut problems);

        if !problems.is_empty() {
            return Err(ConfigError(problems));
        }
        Ok(Self {
            port,
            secret_key,
            api_url: get(API_URL_ENV),
            // Container platforms set HOSTNAME to the pod or container name.
            instance_id: get("HOSTNAME"),
            log_format,
            log_filter: get("RUST_LOG").unwrap_or_else(|| "info".to_owned()),
            shutdown_timeout,
            database_urls,
        })
    }
}

fn database_urls(
    get: &impl Fn(&str) -> Option<String>,
    problems: &mut Vec<String>,
) -> DatabaseUrls {
    let mut urls = |name: &str| match get(name).map(|json| serde_json::from_str(&json)) {
        None => None,
        Some(Ok(urls)) => Some(urls),
        Some(Err(_)) => {
            problems.push(format!(
                "{name} must be a JSON object of connection strings"
            ));
            None
        }
    };
    match (urls("DATABASE_URLS_JSON"), urls("NEON_BRANCH_URLS_JSON")) {
        (Some(_), Some(_)) => {
            problems.push("set DATABASE_URLS_JSON or NEON_BRANCH_URLS_JSON, not both".to_owned());
            DatabaseUrls::None
        }
        (Some(by_slug), None) => DatabaseUrls::BySlug(by_slug),
        (None, Some(by_branch)) => DatabaseUrls::ByBranch(by_branch),
        (None, None) => DatabaseUrls::None,
    }
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("port", &self.port)
            .field("secret_key", &"<redacted>")
            .field("api_url", &self.api_url)
            .field("instance_id", &self.instance_id)
            .field("log_format", &self.log_format)
            .field("log_filter", &self.log_filter)
            .field("shutdown_timeout", &self.shutdown_timeout)
            .field("database_urls", &self.database_urls)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from(vars: &[(&str, &str)]) -> Result<Config, ConfigError> {
        Config::from_lookup(|name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        })
    }

    #[test]
    fn defaults_apply_when_only_the_key_is_set() {
        let config = from(&[("FS_SECRET_KEY", "fsrt_test_x"), ("HOSTNAME", "api-7d9f")]).unwrap();
        assert_eq!(config.port, 3000);
        assert_eq!(config.log_format, LogFormat::Json);
        assert_eq!(config.shutdown_timeout, Duration::from_secs(25));
        assert_eq!(config.instance_id.as_deref(), Some("api-7d9f"));
    }

    #[test]
    fn values_are_trimmed_and_a_zero_timeout_is_refused() {
        let config = from(&[
            ("FS_SECRET_KEY", "fsrt_test_x\n"),
            ("PORT", " 8080 "),
            ("RUST_LOG", "debug"),
        ])
        .unwrap();
        assert_eq!(
            (config.secret_key.as_str(), config.port),
            ("fsrt_test_x", 8080)
        );
        assert_eq!(config.log_filter, "debug");
        let zero = from(&[
            ("FS_SECRET_KEY", "fsrt_test_x"),
            ("SHUTDOWN_TIMEOUT_SECONDS", "0"),
        ]);
        assert!(zero.unwrap_err().to_string().contains("above 0"));
    }

    #[test]
    fn every_problem_is_reported_at_once() {
        let error = from(&[("PORT", "http"), ("LOG_FORMAT", "xml")]).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("FS_SECRET_KEY is required"), "{message}");
        assert!(message.contains("PORT must be"), "{message}");
        assert!(message.contains("LOG_FORMAT must be"), "{message}");
    }

    #[test]
    fn the_secret_key_and_database_urls_are_never_printed() {
        let config = from(&[
            ("FS_SECRET_KEY", "fsrt_test_very_secret"),
            (
                "DATABASE_URLS_JSON",
                r#"{"production":"postgres://app:hunter2@db/prod"}"#,
            ),
        ])
        .unwrap();
        let printed = format!("{config:?}");
        assert!(!printed.contains("very_secret") && !printed.contains("hunter2"));
        assert!(printed.contains(r#"BySlug(["production"])"#), "{printed}");
    }

    #[test]
    fn database_urls_come_from_one_of_two_maps() {
        let key = ("FS_SECRET_KEY", "fsrt_test_x");
        let none = from(&[key]).unwrap();
        assert!(matches!(none.database_urls, DatabaseUrls::None));
        let neon = from(&[
            key,
            ("NEON_BRANCH_URLS_JSON", r#"{"main":"postgres://h/db"}"#),
        ]);
        assert!(
            matches!(neon.unwrap().database_urls, DatabaseUrls::ByBranch(urls) if urls.len() == 1)
        );

        let both = from(&[
            key,
            ("DATABASE_URLS_JSON", "{}"),
            ("NEON_BRANCH_URLS_JSON", "{}"),
        ]);
        assert!(both.unwrap_err().to_string().contains("not both"));
        let malformed = from(&[
            key,
            ("DATABASE_URLS_JSON", r#"["postgres://u:hunter2@h/db"]"#),
        ]);
        let message = malformed.unwrap_err().to_string();
        assert!(message.contains("DATABASE_URLS_JSON must be"), "{message}");
        assert!(!message.contains("hunter2"));
    }
}
