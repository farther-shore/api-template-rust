//! One database per environment. A single process serves production and
//! every preview, so a handler picks its database from the environment the
//! request was verified for. Nothing here falls back: a preview never reaches
//! production's database, and production never reaches a preview's.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use farthershore_backend::Environment;
use sqlx::postgres::{PgPool, PgPoolOptions};

use crate::config::DatabaseUrls;

/// Connections each environment's pool may open. Size it for your database's
/// connection limit, times the number of replicas you run.
const MAX_CONNECTIONS_PER_ENVIRONMENT: u32 = 5;

/// The entry that holds production's connection string, in either map.
const PRODUCTION: &str = "production";

/// Why an environment has no database.
#[derive(Debug, thiserror::Error)]
pub enum DatabaseError {
    /// No connection string is configured for the environment.
    #[error("no database is configured for environment {environment:?}")]
    NotConfigured {
        /// The environment's slug.
        environment: String,
    },
    /// The environment's connection string is not a Postgres URL. The URL is
    /// left out: it holds a password.
    #[error("the database URL for environment {environment:?} is not valid")]
    InvalidUrl {
        /// The environment's slug.
        environment: String,
    },
}

/// The pools, one per environment, opened the first time each is used.
#[derive(Debug)]
pub struct Databases {
    urls: DatabaseUrls,
    // Keyed by environment id (`None` is production), which never changes;
    // slugs and branch names can. Creating a pool does not connect, so the
    // lock is never held across an await.
    pools: Mutex<HashMap<Option<String>, PgPool>>,
}

impl Databases {
    /// Holds the configured connection strings. Nothing connects yet.
    pub fn new(urls: DatabaseUrls) -> Self {
        Self {
            urls,
            pools: Mutex::default(),
        }
    }

    /// The pool for a verified environment. Take the environment from
    /// `Context::environment()` or a webhook event, never from a header.
    pub fn for_environment(&self, environment: &Environment) -> Result<PgPool, DatabaseError> {
        let url = self
            .url_for(environment)
            .ok_or_else(|| DatabaseError::NotConfigured {
                environment: environment.slug.clone(),
            })?;
        let mut pools = self.pools.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(pool) = pools.get(&environment.id) {
            return Ok(pool.clone());
        }
        let pool = PgPoolOptions::new()
            .max_connections(MAX_CONNECTIONS_PER_ENVIRONMENT)
            .connect_lazy(url)
            .map_err(|_| DatabaseError::InvalidUrl {
                environment: environment.slug.clone(),
            })?;
        pools.insert(environment.id.clone(), pool.clone());
        Ok(pool)
    }

    fn url_for(&self, environment: &Environment) -> Option<&str> {
        let urls = match &self.urls {
            DatabaseUrls::None => return None,
            DatabaseUrls::BySlug(urls) | DatabaseUrls::ByBranch(urls) => urls,
        };
        // Production is chosen by name. The name is reserved for it: a
        // preview whose slug or branch is called "production" gets nothing.
        if environment.is_production() {
            return urls.get(PRODUCTION).map(String::as_str);
        }
        let key = match &self.urls {
            DatabaseUrls::ByBranch(_) => environment.branch.as_deref()?,
            _ => environment.slug.as_str(),
        };
        if key == PRODUCTION {
            return None;
        }
        urls.get(key).map(String::as_str)
    }

    /// Closes every pool, waiting for connections in use to be returned.
    pub async fn close(&self) {
        let pools: Vec<PgPool> = self
            .pools
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain()
            .map(|(_, pool)| pool)
            .collect();
        for pool in pools {
            pool.close().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use farthershore_backend::testing::Platform;

    fn urls(entries: &[(&str, &str)]) -> HashMap<String, String> {
        entries
            .iter()
            .map(|(key, database)| {
                (
                    (*key).to_owned(),
                    format!("postgres://app@db.test/{database}"),
                )
            })
            .collect()
    }

    async fn label(preview: Option<(&str, &str, Option<&str>)>) -> Environment {
        let platform = Platform::new();
        let mut request = platform.request(farthershore_backend::Method::GET, "/");
        if let Some((id, slug, branch)) = preview {
            platform.add_preview(id, slug, branch);
            request = request.environment(id);
        }
        let verified = platform
            .client()
            .verify_request(farthershore_backend::IncomingRequest {
                method: farthershore_backend::Method::GET,
                path: "/",
                raw_query: "",
                headers: &request.sign(),
                body: farthershore_backend::IncomingBody::Bytes(b""),
                response: None,
            })
            .await
            .unwrap();
        verified.environment().clone()
    }

    fn database_of(result: Result<PgPool, DatabaseError>) -> String {
        let pool = result.unwrap();
        pool.connect_options().get_database().unwrap().to_owned()
    }

    #[tokio::test]
    async fn a_slug_map_picks_each_environment_its_own_database() {
        let databases = Databases::new(DatabaseUrls::BySlug(urls(&[
            ("production", "prod"),
            ("pr-1", "one"),
        ])));
        let production = label(None).await;
        let preview = label(Some(("env_a", "pr-1", Some("feature/a")))).await;
        assert_eq!(database_of(databases.for_environment(&production)), "prod");
        assert_eq!(database_of(databases.for_environment(&preview)), "one");
        assert_eq!(database_of(databases.for_environment(&preview)), "one");
        assert_eq!(databases.pools.lock().unwrap().len(), 2);

        let unmapped = label(Some(("env_b", "pr-2", Some("feature/b")))).await;
        let error = databases.for_environment(&unmapped).unwrap_err();
        assert!(
            matches!(error, DatabaseError::NotConfigured { environment } if environment == "pr-2")
        );
        databases.close().await;
        assert!(databases.pools.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_branch_map_picks_production_by_name_and_previews_by_branch() {
        let databases = Databases::new(DatabaseUrls::ByBranch(urls(&[
            ("production", "prod"),
            ("feature/a", "branch_a"),
            // A preview on a branch called "production" must not reach it.
            ("main", "branch_main"),
        ])));
        assert_eq!(
            database_of(databases.for_environment(&label(None).await)),
            "prod"
        );
        let preview = label(Some(("env_a", "pr-1", Some("feature/a")))).await;
        assert_eq!(database_of(databases.for_environment(&preview)), "branch_a");

        let no_branch = label(Some(("env_b", "pr-2", None))).await;
        assert!(databases.for_environment(&no_branch).is_err());
        let unmapped = label(Some(("env_c", "production-copy", Some("feature/c")))).await;
        assert!(databases.for_environment(&unmapped).is_err());
    }

    #[tokio::test]
    async fn a_preview_named_production_never_gets_production_database() {
        let entries = [("production", "prod")];
        let by_branch = Databases::new(DatabaseUrls::ByBranch(urls(&entries)));
        let on_branch = label(Some(("env_a", "pr-1", Some("production")))).await;
        let error = by_branch.for_environment(&on_branch).unwrap_err();
        assert!(matches!(error, DatabaseError::NotConfigured { .. }));

        let by_slug = Databases::new(DatabaseUrls::BySlug(urls(&entries)));
        let with_slug = label(Some(("env_b", "production", Some("feature/b")))).await;
        let error = by_slug.for_environment(&with_slug).unwrap_err();
        assert!(matches!(error, DatabaseError::NotConfigured { .. }));
        assert!(by_branch.pools.lock().unwrap().is_empty());
        assert!(by_slug.pools.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn nothing_configured_and_a_bad_url_are_errors_that_hide_the_url() {
        let none = Databases::new(DatabaseUrls::None);
        assert!(none.for_environment(&label(None).await).is_err());

        let bad = HashMap::from([("production".to_owned(), "not a url :hunter2".to_owned())]);
        let databases = Databases::new(DatabaseUrls::BySlug(bad));
        let error = databases.for_environment(&label(None).await).unwrap_err();
        assert!(matches!(error, DatabaseError::InvalidUrl { .. }));
        assert!(!error.to_string().contains("hunter2"));
    }
}
