use actix_web::{test, web, App};
use serde_json::json;
use std::sync::Arc;

use quote_invoice_maker::db::Database;
use quote_invoice_maker::models::Settings;
use quote_invoice_maker::routes;
use quote_invoice_maker::state::AppState;

#[actix_rt::test]
async fn register_and_login_user() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(temp_dir.path()).expect("open temp db");

    let settings = Settings {
        jwt_secret: "secret".into(),
        issuer: "test-issuer".into(),
        seller_profiles: Vec::new(),
    };

    let state = AppState {
        db: Arc::new(db),
        settings: settings.clone(),
    };

    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(state.clone()))
            .configure(routes::configure),
    )
    .await;

    // Register new user
    let resp = test::call_service(
        &app,
        test::TestRequest::post()
            .uri("/register")
            .set_json(&json!({ "username": "admin", "password": "password" }))
            .to_request(),
    )
    .await;
    assert_eq!(resp.status(), 201);

    // Register same user again -> 409
    let resp_conflict = test::call_service(
        &app,
        test::TestRequest::post()
            .uri("/register")
            .set_json(&json!({ "username": "admin", "password": "password" }))
            .to_request(),
    )
    .await;
    assert_eq!(resp_conflict.status(), 409);

    // Login with credentials -> token issued
    let login_resp = test::call_service(
        &app,
        test::TestRequest::post()
            .uri("/auth/login")
            .set_json(&json!({ "username": "admin", "password": "password" }))
            .to_request(),
    )
    .await;
    assert!(login_resp.status().is_success());
    let body: serde_json::Value = test::read_body_json(login_resp).await;
    let token = body["token"].as_str().unwrap();
    assert!(!token.is_empty());
}
