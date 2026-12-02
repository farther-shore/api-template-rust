use farthershore_backend::testing::PlatformCall;
use serde_json::json;

use crate::helpers::{json, spawn_app};

#[tokio::test]
async fn healthz_is_open_and_always_ok() {
    let app = spawn_app().await;
    let response = app
        .http
        .get(format!("{}/healthz", app.url))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(json(response).await, json!({ "ok": true }));
    assert!(
        app.platform.calls().is_empty(),
        "a probe must not call the platform"
    );
}

#[tokio::test]
async fn readyz_follows_the_sdk_configuration() {
    let app = spawn_app().await;
    let probe = || app.http.get(format!("{}/readyz", app.url)).send();

    let before = probe().await.unwrap();
    assert_eq!(before.status(), 503);
    assert_eq!(json(before).await, json!({ "ready": false }));

    app.fs.ready().await.unwrap();
    let after = probe().await.unwrap();
    assert_eq!(after.status(), 200);
    assert_eq!(json(after).await, json!({ "ready": true }));
}

#[tokio::test]
async fn the_server_stops_cleanly() {
    let app = spawn_app().await;
    let url = app.url.clone();
    app.stop().await.unwrap();
    assert!(reqwest::get(format!("{url}/healthz")).await.is_err());
}

#[tokio::test]
async fn the_loader_makes_the_service_ready_once_the_platform_answers() {
    let app = spawn_app().await;
    app.platform.fail_next(
        PlatformCall::Configuration,
        1,
        farthershore_backend::StatusCode::SERVICE_UNAVAILABLE,
    );
    let loading = tokio::spawn(api::startup::load_configuration(app.fs.clone()));

    tokio::time::timeout(std::time::Duration::from_secs(10), loading)
        .await
        .expect("the loader retries until it succeeds")
        .unwrap();
    let ready = app
        .http
        .get(format!("{}/readyz", app.url))
        .send()
        .await
        .unwrap();
    assert_eq!(ready.status(), 200);
    let attempts = app
        .platform
        .calls()
        .iter()
        .filter(|call| **call == PlatformCall::Configuration)
        .count();
    assert_eq!(attempts, 2);
}

#[tokio::test]
async fn shutdown_waits_for_usage_still_being_delivered() {
    let app = spawn_app().await;
    let headers = app
        .platform
        .request(farthershore_backend::Method::GET, "/late")
        .member("org_1", "mem_1", &[])
        .sign();
    // Usage reported after a response started, still on its way at SIGTERM.
    let verified = app
        .fs
        .verify_request(farthershore_backend::IncomingRequest {
            method: farthershore_backend::Method::GET,
            path: "/late",
            raw_query: "",
            headers: &headers,
            body: farthershore_backend::IncomingBody::Bytes(b""),
            response: None,
        })
        .await
        .unwrap();
    app.platform
        .set_latency(std::time::Duration::from_millis(100));
    let report = verified.report(farthershore_backend::Usage::meter("late").value("n", 1));
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(5), report)
            .await
            .is_err()
    );

    let platform = app.platform.clone();
    app.stop().await.unwrap();
    assert_eq!(platform.reports().len(), 1);
}
