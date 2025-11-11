use actix_web::{test, web, App};
use serde_json::json;
use std::sync::Arc;

use quote_invoice_maker::db::Database;
use quote_invoice_maker::models::Settings;
use quote_invoice_maker::routes;
use quote_invoice_maker::state::AppState;

/// End-to-end integration test covering login, profile/client/quote/invoice flow.
#[actix_rt::test]
async fn test_full_flow() {
    // Setup temporary database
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

    // Login to obtain JWT
    let login_resp = test::call_service(
        &app,
        test::TestRequest::post()
            .uri("/login")
            .set_json(&json!({ "sub": "tester" }))
            .to_request(),
    )
    .await;
    assert!(login_resp.status().is_success());
    let body: serde_json::Value = test::read_body_json(login_resp).await;
    let token = body["token"].as_str().expect("token present").to_string();
    let bearer_header = format!("Bearer {}", token);

    // Create profile
    let profile_resp = test::call_service(
        &app,
        test::TestRequest::post()
            .uri("/profiles")
            .insert_header(("Authorization", bearer_header.clone()))
            .set_json(&json!({
                "name": "Test Profile",
                "seller_info": {
                    "company_name": "Test Co.",
                    "address": "123 Main St",
                    "email": "test@example.com",
                    "phone": "123456789",
                    "tax_id": null
                }
            }))
            .to_request(),
    )
    .await;
    assert_eq!(profile_resp.status(), 201);
    let profile: serde_json::Value = test::read_body_json(profile_resp).await;
    let profile_id = profile["id"].as_str().unwrap().to_string();

    // Create client
    let client_resp = test::call_service(
        &app,
        test::TestRequest::post()
            .uri("/clients")
            .insert_header(("Authorization", bearer_header.clone()))
            .set_json(&json!({
                "profile_id": profile_id,
                "name": "Acme Corp",
                "email": "acme@example.com",
                "phone": null,
                "address": null
            }))
            .to_request(),
    )
    .await;
    assert_eq!(client_resp.status(), 201);
    let client: serde_json::Value = test::read_body_json(client_resp).await;
    let client_id = client["id"].as_str().unwrap().to_string();

    // Create quote
    let quote_resp = test::call_service(
        &app,
        test::TestRequest::post()
            .uri("/quotes")
            .insert_header(("Authorization", bearer_header.clone()))
            .set_json(&json!({
                "profile_id": profile_id,
                "client_id": client_id,
                "items": [
                    { "description": "Development", "quantity": 10.0, "unit_price": 100.0 }
                ],
                "terms": "Pay within 30 days",
                "due_date": null
            }))
            .to_request(),
    )
    .await;
    assert_eq!(quote_resp.status(), 201);
    let quote: serde_json::Value = test::read_body_json(quote_resp).await;
    let quote_id = quote["id"].as_str().unwrap().to_string();

    // Approve quote and generate invoice
    let invoice_resp = test::call_service(
        &app,
        test::TestRequest::post()
            .uri(&format!("/quotes/{}/approve", quote_id))
            .insert_header(("Authorization", bearer_header.clone()))
            .to_request(),
    )
    .await;
    assert_eq!(invoice_resp.status(), 201);
    let invoice: serde_json::Value = test::read_body_json(invoice_resp).await;
    let invoice_slug = invoice["unique_url"].as_str().unwrap().to_string();
    // Check invoice public page
    let public_resp = test::call_service(
        &app,
        test::TestRequest::get()
            .uri(&format!("/invoice/{}", invoice_slug))
            .to_request(),
    )
    .await;
    assert_eq!(public_resp.status(), 200);
    let body_bytes = test::read_body(public_resp).await;
    let body_str = std::str::from_utf8(&body_bytes).unwrap();
    assert!(body_str.contains("Invoice #"));
}
