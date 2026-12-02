//! One process, one key, a database per environment.

use std::collections::HashMap;
use std::sync::Arc;

use api::config::DatabaseUrls;
use api::database::Databases;
use api::state::{AppState, Database};
use axum::routing::get;
use axum::Router;
use farthershore_backend::axum::FartherShoreLayer;
use farthershore_backend::testing::Platform;

struct Service {
    url: String,
    platform: Platform,
    http: reqwest::Client,
}

impl Service {
    /// Serves one route that answers with the name of the database its
    /// request was given.
    async fn start(urls: DatabaseUrls) -> Self {
        let platform = Platform::new();
        platform.add_preview("env_a", "pr-1", Some("feature/a"));
        platform.add_preview("env_b", "pr-2", Some("feature/b"));
        platform.add_preview("env_c", "pr-3", None);
        let state = AppState {
            fs: platform.client(),
            databases: Arc::new(Databases::new(urls)),
        };
        let app = Router::new()
            .route(
                "/v1/projects",
                get(|Database(pool): Database| async move {
                    let options = pool.connect_options();
                    options.get_database().unwrap_or_default().to_owned()
                }),
            )
            .layer(FartherShoreLayer::new(state.fs.clone()))
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a free port");
        let url = format!("http://{}", listener.local_addr().expect("an address"));
        tokio::spawn(async move { axum::serve(listener, app).await });
        Self {
            url,
            platform,
            http: reqwest::Client::new(),
        }
    }

    /// The same organization asks for the same resource in an environment.
    async fn database_seen_in(&self, environment: Option<&str>) -> (u16, String) {
        let mut request = self
            .platform
            .request(farthershore_backend::Method::GET, "/v1/projects");
        if let Some(id) = environment {
            request = request.environment(id);
        }
        let headers = request.member("org_1", "mem_1", &[]).sign();
        let response = self
            .http
            .get(format!("{}/v1/projects", self.url))
            .headers(headers)
            .send()
            .await
            .expect("the server answers");
        let status = response.status().as_u16();
        (status, response.text().await.expect("a body"))
    }
}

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

#[tokio::test]
async fn interleaved_requests_each_reach_their_own_environments_database() {
    let service = Service::start(DatabaseUrls::BySlug(urls(&[
        ("production", "prod"),
        ("pr-1", "one"),
        ("pr-2", "two"),
    ])))
    .await;
    let expected = [
        (None, "prod"),
        (Some("env_a"), "one"),
        (Some("env_b"), "two"),
    ];
    for _ in 0..3 {
        for (environment, database) in expected {
            let seen = service.database_seen_in(environment).await;
            assert_eq!(seen, (200, database.to_owned()), "{environment:?}");
        }
    }

    // A preview with no database configured fails; it reaches no other.
    let (status, body) = service.database_seen_in(Some("env_c")).await;
    assert_eq!(
        (status, body.as_str()),
        (500, r#"{"error":"internal_error"}"#)
    );
}

#[tokio::test]
async fn a_branch_map_serves_previews_by_branch_and_production_by_name() {
    let service = Service::start(DatabaseUrls::ByBranch(urls(&[
        ("production", "prod"),
        ("feature/a", "branch_a"),
    ])))
    .await;
    assert_eq!(service.database_seen_in(None).await.1, "prod");
    assert_eq!(service.database_seen_in(Some("env_a")).await.1, "branch_a");
    // No mapping for its branch, and no branch at all.
    assert_eq!(service.database_seen_in(Some("env_b")).await.0, 500);
    assert_eq!(service.database_seen_in(Some("env_c")).await.0, 500);
}

#[tokio::test]
async fn an_unsigned_request_is_refused_before_any_database_is_chosen() {
    let service = Service::start(DatabaseUrls::None).await;
    let response = service
        .http
        .get(format!("{}/v1/projects", service.url))
        .header("x-fs-environment-id", "env_a")
        .send()
        .await
        .expect("the server answers");
    assert_eq!(response.status(), 401);
}
