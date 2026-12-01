use farthershore_backend::testing::header_usage;
use serde_json::json;

use crate::helpers::{json, spawn_app};

const PATH: &str = "/v1/example";

#[tokio::test]
async fn an_unsigned_request_is_refused_without_calling_the_platform() {
    let app = spawn_app().await;
    let response = app
        .http
        .post(format!("{}{PATH}", app.url))
        .body("{}")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    assert_eq!(
        json(response).await,
        json!({ "error": "missing_signature" })
    );
    assert!(app.platform.calls().is_empty());
}

#[tokio::test]
async fn a_member_is_served_and_one_unit_is_reported() {
    let app = spawn_app().await;
    let response = app
        .post_signed(PATH, r#"{"message":"  Hi  "}"#, |request| {
            request.member("org_1", "mem_1", &[])
        })
        .await;
    assert_eq!(response.status(), 200);
    let usage = header_usage(response.headers()).expect("usage on the response");
    assert_eq!(usage["example_units"]["example_units"], 1);
    assert_eq!(
        json(response).await,
        json!({ "message": "Hi", "memberId": "mem_1", "org": "org_1", "planId": "plan_test" })
    );
    assert!(app.platform.reports().is_empty());
}

#[tokio::test]
async fn the_message_defaults_when_there_is_no_body() {
    let app = spawn_app().await;
    let response = app
        .post_signed(PATH, "", |request| request.member("org_1", "mem_1", &[]))
        .await;
    assert_eq!(response.status(), 200);
    assert_eq!(json(response).await["message"], "Hello");
}

#[tokio::test]
async fn a_service_account_and_a_request_with_no_caller_are_refused() {
    let app = spawn_app().await;
    let service = app
        .post_signed(PATH, "", |request| {
            request.service("org_1", "sa_1", "key_1", &[])
        })
        .await;
    assert_eq!(service.status(), 403);
    assert_eq!(
        json(service).await,
        json!({ "error": "member_subject_required" })
    );

    let nobody = app.post_signed(PATH, "", |request| request).await;
    assert_eq!(nobody.status(), 401);
    assert_eq!(json(nobody).await, json!({ "error": "principal_required" }));
}

#[tokio::test]
async fn bad_input_is_answered_in_the_api_error_shape_and_not_billed() {
    let app = spawn_app().await;
    let as_member = |request: farthershore_backend::testing::SignedRequest| {
        request.member("org_1", "mem_1", &[])
    };

    let malformed = app.post_signed(PATH, "{nope", as_member).await;
    assert_eq!(malformed.status(), 400);
    assert!(header_usage(malformed.headers()).is_none());
    assert_eq!(json(malformed).await, json!({ "error": "invalid_json" }));

    // Over the framework's own 2 MiB limit, under the platform's 10 MiB.
    let large = format!(r#"{{"message":"{}"}}"#, "a".repeat(3 * 1024 * 1024));
    let too_large = app.post_signed(PATH, &large, as_member).await;
    assert_eq!(too_large.status(), 413);
    assert_eq!(json(too_large).await, json!({ "error": "body_too_large" }));

    let empty = app
        .post_signed(PATH, r#"{"message":"   "}"#, as_member)
        .await;
    assert_eq!(empty.status(), 422);
    assert!(header_usage(empty.headers()).is_none());
    assert_eq!(
        json(empty).await,
        json!({ "error": "invalid_message", "message": "message must not be empty" })
    );
}
