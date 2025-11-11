use crate::auth::{create_token, hash_password, verify_password, AuthenticatedUser};
// use crate::db::Database;
use crate::models::*;
use crate::db::*;
use crate::pdf;
use crate::qr;
use crate::state::AppState;
// use actix_cors::Cors;
use actix_files::NamedFile;
use actix_web::http::header;
use actix_web::{delete, get, post, put, web, HttpResponse, Responder, Result};
use chrono::{
    DateTime,
    Datelike,
    //    TimeZone,
    Utc,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
// use std::sync::Arc;
use uuid::Uuid;

// Multipart for file uploads
use actix_multipart::Multipart;
use futures_util::stream::StreamExt;

/// Configure all application routes on the provided service configuration.
pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg
        .service(approve_quote)
        .service(create_client)
        .service(create_folder) // for files
        .service(create_pdf_comment) // for comments
        .service(create_profile)
        .service(create_quote)
        .service(dashboard_summary)
        .service(delete_client)
        .service(delete_file)
        .service(delete_pdf_comment) // for comments
        .service(delete_profile)
        .service(delete_quote)
        .service(download_file_public) // for comments
        .service(download_file)
        .service(download_invoice_pdf)
        .service(favicon)
        .service(files_copy) // for files
        .service(files_move) // for files
        .service(files_zip)  // for files
        .service(folders_summary)  // for files
        .service(get_client)
        .service(get_invoice_qr_svg)
        .service(get_invoice)
        .service(get_profile)
        .service(get_quote)
        .service(health)
        .service(list_clients)
        .service(list_files)
        .service(list_folders_for_owner) // for files
        .service(list_folders)  // for files
        .service(list_invoices)
        .service(list_pdf_comments) // for comments
        .service(list_profiles)
        .service(list_quotes)
        .service(login_user)
        .service(login)
        .service(mark_invoice_paid)
        .service(register)
        .service(set_file_visibility) // for comments
        .service(update_client)
        .service(update_profile)
        .service(update_quote)
        .service(upload_file)
        .service(view_invoice_public)

        .service(actix_files::Files::new("/static", "frontend").show_files_listing());
}

/// Simple health check returning OK.  Useful for liveness probes.
#[get("/health")]
async fn health() -> impl Responder {
    HttpResponse::Ok().body("OK")
}

/// Login endpoint returning a JWT for the provided subject.  This
/// implementation simply signs the provided identifier; no password
/// verification is performed.  In a production system you should
/// integrate with an identity provider (e.g. Google OAuth) or local
/// authentication store.
#[derive(Debug, Deserialize)]
struct LoginRequest {
    sub: String,
}

#[derive(Debug, Serialize)]
struct LoginResponse {
    token: String,
}

#[post("/login")]
async fn login(
    state: web::Data<AppState>,
    body: web::Json<LoginRequest>,
) -> Result<impl Responder> {
    let token = create_token(&body.sub, &state.settings, 7 * 24 * 60 * 60).map_err(|e| {
        log::error!("token generation error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to generate token")
    })?;
    Ok(HttpResponse::Ok().json(LoginResponse { token }))
}

/// User registration endpoint.  Accepts a username and password,
/// hashes the password and stores the new user in the database.  If
/// the username already exists a 409 Conflict response is returned.
#[derive(Deserialize)]
struct RegisterInput {
    username: String,
    password: String,
}

#[post("/register")]
async fn register(
    state: web::Data<AppState>,
    body: web::Json<RegisterInput>,
) -> Result<impl Responder> {
    // Check if user exists
    if state.db.get_user_by_username(&body.username).is_ok() {
        return Err(actix_web::error::ErrorConflict("Username already exists"));
    }
    let password_hash = hash_password(&body.password);
    let user = crate::models::User::new(body.username.clone(), password_hash);
    state.db.upsert_user(&user).map_err(|e| {
        log::error!("create user error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to create user")
    })?;
    Ok(HttpResponse::Created().json(json!({ "id": user.id, "username": user.username })))
}

/// Login endpoint accepting username and password.  On success
/// returns a JWT token with the user id as the subject.
#[derive(Deserialize)]
struct LoginCredentials {
    username: String,
    password: String,
}

#[post("/auth/login")]
async fn login_user(
    state: web::Data<AppState>,
    body: web::Json<LoginCredentials>,
) -> Result<impl Responder> {
    let user = match state.db.get_user_by_username(&body.username) {
        Ok(u) => u,
        Err(_) => return Err(actix_web::error::ErrorUnauthorized("Invalid credentials")),
    };
    if !verify_password(&body.password, &user.password_hash) {
        return Err(actix_web::error::ErrorUnauthorized("Invalid credentials"));
    }
    // Issue token with user id as subject
    let token =
        create_token(&user.id.to_string(), &state.settings, 7 * 24 * 60 * 60).map_err(|e| {
            log::error!("token generation error: {}", e);
            actix_web::error::ErrorInternalServerError("Failed to generate token")
        })?;
    Ok(HttpResponse::Ok().json(json!({ "token": token })))
}

/// Dashboard summary endpoint.  Computes aggregated statistics across
/// invoices for display in the front‑end dashboard.  Returns totals
/// per month for the last 12 months, outstanding vs paid totals and
/// a breakdown of top categories by description.
#[get("/dashboard/summary")]
async fn dashboard_summary(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
) -> Result<impl Responder> {
    // Compute invoice statistics
    let invoices = state
        .db
        .list_invoices(None, None, None, None)
        .map_err(|e| {
            log::error!("dashboard list invoices error: {}", e);
            actix_web::error::ErrorInternalServerError("Failed to load invoices")
        })?;
    let now = Utc::now();
    // Initialize arrays for last 12 months
    let mut months: Vec<String> = Vec::new();
    let mut totals: Vec<f64> = Vec::new();
    let mut paid_total = 0.0;
    let mut unpaid_total = 0.0;
    let mut category_totals: std::collections::HashMap<String, f64> =
        std::collections::HashMap::new();
    for i in (0..12).rev() {
        let dt = now - chrono::Duration::days(30 * i as i64);
        let label = dt.format("%b %Y").to_string();
        months.push(label);
        totals.push(0.0);
    }
    for inv in &invoices {
        // Paid/unpaid
        match inv.status {
            InvoiceStatus::Paid => paid_total += inv.total,
            InvoiceStatus::Unpaid => unpaid_total += inv.total,
        }
        // Month index
        let months_diff = (now.year() * 12 + now.month() as i32) as i32
            - (inv.date.year() * 12 + inv.date.month() as i32);
        if months_diff >= 0 && months_diff < 12 {
            let idx = 11 - months_diff as usize;
            totals[idx] += inv.total;
        }
        // Categories derived from line items (first word of description)
        for item in &inv.items {
            if let Some(first) = item.description.split_whitespace().next() {
                let entry = category_totals.entry(first.to_string()).or_insert(0.0);
                *entry += item.total();
            }
        }
    }
    // Convert category totals to sorted list
    let mut categories: Vec<(String, f64)> = category_totals.into_iter().collect();
    categories.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    categories.truncate(5);
    // Prepare response
    let resp = json!({
        "months": months,
        "totals": totals,
        "paid_total": paid_total,
        "unpaid_total": unpaid_total,
        "categories": categories
    });
    Ok(HttpResponse::Ok().json(resp))
}

/// Create a new profile.  Requires authentication.
#[derive(Deserialize)]
struct SellerInfoInput {
    company_name: String,
    address: String,
    email: String,
    phone: String,
    tax_id: Option<String>,
}

#[derive(Deserialize)]
struct ProfileInput {
    name: String,
    seller_info: SellerInfoInput,
}

#[post("/profiles")]
async fn create_profile(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    body: web::Json<ProfileInput>,
) -> Result<impl Responder> {
    let seller_info = SellerInfo {
        company_name: body.seller_info.company_name.clone(),
        address: body.seller_info.address.clone(),
        email: body.seller_info.email.clone(),
        phone: body.seller_info.phone.clone(),
        tax_id: body.seller_info.tax_id.clone(),
    };
    let profile = Profile::new(body.name.clone(), seller_info);
    state.db.upsert_profile(&profile).map_err(|e| {
        log::error!("create_profile error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to create profile")
    })?;
    // Persist in settings that this profile is accessible by the user
    let mut settings = state.settings.clone();
    settings.seller_profiles.push(profile.id);
    state.db.save_settings(&settings).map_err(|e| {
        log::error!("save settings error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to save settings")
    })?;
    Ok(HttpResponse::Created().json(&profile))
}

/// List all profiles accessible to the authenticated user.
#[get("/profiles")]
async fn list_profiles(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
) -> Result<impl Responder> {
    let profiles = state.db.list_profiles().map_err(|e| {
        log::error!("list_profiles error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to list profiles")
    })?;
    Ok(HttpResponse::Ok().json(profiles))
}

/// Retrieve a single profile by id.
#[get("/profiles/{id}")]
async fn get_profile(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    path: web::Path<Uuid>,
) -> Result<impl Responder> {
    let id = path.into_inner();
    let profile = state.db.get_profile(&id).map_err(|e| match e {
        crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("Profile not found"),
        _ => {
            log::error!("get_profile error: {}", e);
            actix_web::error::ErrorInternalServerError("Failed to get profile")
        }
    })?;
    Ok(HttpResponse::Ok().json(profile))
}

/// Update a profile.
#[put("/profiles/{id}")]
async fn update_profile(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    path: web::Path<Uuid>,
    body: web::Json<ProfileInput>,
) -> Result<impl Responder> {
    let id = path.into_inner();
    let mut profile = state.db.get_profile(&id).map_err(|e| match e {
        crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("Profile not found"),
        _ => actix_web::error::ErrorInternalServerError("Failed to get profile"),
    })?;
    profile.name = body.name.clone();
    profile.seller_info = SellerInfo {
        company_name: body.seller_info.company_name.clone(),
        address: body.seller_info.address.clone(),
        email: body.seller_info.email.clone(),
        phone: body.seller_info.phone.clone(),
        tax_id: body.seller_info.tax_id.clone(),
    };
    profile.updated_at = Utc::now();
    state.db.upsert_profile(&profile).map_err(|e| {
        log::error!("update_profile error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to update profile")
    })?;
    Ok(HttpResponse::Ok().json(profile))
}

/// Delete a profile and all associated records.
#[delete("/profiles/{id}")]
async fn delete_profile(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    path: web::Path<Uuid>,
) -> Result<impl Responder> {
    let id = path.into_inner();
    state.db.delete_profile(&id).map_err(|e| match e {
        crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("Profile not found"),
        _ => actix_web::error::ErrorInternalServerError("Failed to delete profile"),
    })?;
    Ok(HttpResponse::NoContent().finish())
}

/// Create a new client.
#[derive(Deserialize)]
struct ClientInput {
    profile_id: Uuid,
    name: String,
    email: String,
    phone: Option<String>,
    address: Option<String>,
}

#[post("/clients")]
async fn create_client(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    body: web::Json<ClientInput>,
) -> Result<impl Responder> {
    // Ensure profile exists
    state
        .db
        .get_profile(&body.profile_id)
        .map_err(|_| actix_web::error::ErrorBadRequest("Profile not found"))?;
    let client = Client::new(
        body.profile_id,
        body.name.clone(),
        body.email.clone(),
        body.phone.clone(),
        body.address.clone(),
    );
    state.db.upsert_client(&client).map_err(|e| {
        log::error!("create_client error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to create client")
    })?;
    Ok(HttpResponse::Created().json(client))
}

/// List clients optionally filtered by profile and search query.
#[get("/clients")]
async fn list_clients(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    query: web::Query<std::collections::HashMap<String, String>>,
) -> Result<impl Responder> {
    let profile_id = query
        .get("profile_id")
        .and_then(|s| Uuid::parse_str(s).ok());
    let q = query.get("q").map(|s| s.as_str());
    let clients = state.db.list_clients(profile_id.as_ref(), q).map_err(|e| {
        log::error!("list_clients error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to list clients")
    })?;
    Ok(HttpResponse::Ok().json(clients))
}

/// Get a client by id.
#[get("/clients/{id}")]
async fn get_client(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    path: web::Path<Uuid>,
) -> Result<impl Responder> {
    let id = path.into_inner();
    let client = state.db.get_client(&id).map_err(|e| match e {
        crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("Client not found"),
        _ => actix_web::error::ErrorInternalServerError("Failed to get client"),
    })?;
    Ok(HttpResponse::Ok().json(client))
}

/// Update a client.
#[put("/clients/{id}")]
async fn update_client(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    path: web::Path<Uuid>,
    body: web::Json<ClientInput>,
) -> Result<impl Responder> {
    let id = path.into_inner();
    let mut client = state.db.get_client(&id).map_err(|e| match e {
        crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("Client not found"),
        _ => actix_web::error::ErrorInternalServerError("Failed to get client"),
    })?;
    // Validate profile id
    if client.profile_id != body.profile_id {
        return Err(actix_web::error::ErrorBadRequest(
            "Cannot move client to different profile",
        ));
    }
    client.name = body.name.clone();
    client.email = body.email.clone();
    client.phone = body.phone.clone();
    client.address = body.address.clone();
    client.updated_at = Utc::now();
    state.db.upsert_client(&client).map_err(|e| {
        log::error!("update_client error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to update client")
    })?;
    Ok(HttpResponse::Ok().json(client))
}

/// Delete a client and its quotes/invoices.
#[delete("/clients/{id}")]
async fn delete_client(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    path: web::Path<Uuid>,
) -> Result<impl Responder> {
    let id = path.into_inner();
    state.db.delete_client(&id).map_err(|e| match e {
        crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("Client not found"),
        _ => actix_web::error::ErrorInternalServerError("Failed to delete client"),
    })?;
    Ok(HttpResponse::NoContent().finish())
}

/// Create a quote.
#[derive(Deserialize)]
struct QuoteItemInput {
    description: String,
    quantity: f64,
    unit_price: f64,
}

#[derive(Deserialize)]
struct QuoteInput {
    profile_id: Uuid,
    client_id: Uuid,
    items: Vec<QuoteItemInput>,
    terms: Option<String>,
    due_date: Option<String>,
}

#[post("/quotes")]
async fn create_quote(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    body: web::Json<QuoteInput>,
) -> Result<impl Responder> {
    // Validate profile and client existence
    state
        .db
        .get_profile(&body.profile_id)
        .map_err(|_| actix_web::error::ErrorBadRequest("Profile not found"))?;
    let client = state
        .db
        .get_client(&body.client_id)
        .map_err(|_| actix_web::error::ErrorBadRequest("Client not found"))?;
    if client.profile_id != body.profile_id {
        return Err(actix_web::error::ErrorBadRequest(
            "Client does not belong to profile",
        ));
    }
    let items: Vec<LineItem> = body
        .items
        .iter()
        .map(|i| LineItem {
            description: i.description.clone(),
            quantity: i.quantity,
            unit_price: i.unit_price,
        })
        .collect();
    let due_date = match &body.due_date {
        Some(date_str) => match DateTime::parse_from_rfc3339(date_str) {
            Ok(dt) => Some(DateTime::<Utc>::from(dt)),
            Err(_) => return Err(actix_web::error::ErrorBadRequest("Invalid due_date format")),
        },
        None => None,
    };
    let quote = Quote::new(
        body.profile_id,
        body.client_id,
        items,
        body.terms.clone(),
        due_date,
    );
    state.db.upsert_quote(&quote).map_err(|e| {
        log::error!("create_quote error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to create quote")
    })?;
    Ok(HttpResponse::Created().json(quote))
}

/// List quotes
#[get("/quotes")]
async fn list_quotes(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    query: web::Query<std::collections::HashMap<String, String>>,
) -> Result<impl Responder> {
    let profile_id = query
        .get("profile_id")
        .and_then(|s| Uuid::parse_str(s).ok());
    let client_id = query.get("client_id").and_then(|s| Uuid::parse_str(s).ok());
    let status = query.get("status").and_then(|s| match s.as_str() {
        "Draft" | "draft" => Some(QuoteStatus::Draft),
        "Sent" | "sent" => Some(QuoteStatus::Sent),
        "Approved" | "approved" => Some(QuoteStatus::Approved),
        _ => None,
    });
    let q = query.get("q").map(|s| s.as_str());
    let quotes = state
        .db
        .list_quotes(profile_id.as_ref(), client_id.as_ref(), status, q)
        .map_err(|e| {
            log::error!("list_quotes error: {}", e);
            actix_web::error::ErrorInternalServerError("Failed to list quotes")
        })?;
    Ok(HttpResponse::Ok().json(quotes))
}

/// Get a quote by id
#[get("/quotes/{id}")]
async fn get_quote(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    path: web::Path<Uuid>,
) -> Result<impl Responder> {
    let id = path.into_inner();
    let quote = state.db.get_quote(&id).map_err(|e| match e {
        crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("Quote not found"),
        _ => actix_web::error::ErrorInternalServerError("Failed to get quote"),
    })?;
    Ok(HttpResponse::Ok().json(quote))
}

/// Update a quote
#[put("/quotes/{id}")]
async fn update_quote(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    path: web::Path<Uuid>,
    body: web::Json<QuoteInput>,
) -> Result<impl Responder> {
    let id = path.into_inner();
    let mut quote = state.db.get_quote(&id).map_err(|e| match e {
        crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("Quote not found"),
        _ => actix_web::error::ErrorInternalServerError("Failed to get quote"),
    })?;
    // Prevent editing approved quotes
    if quote.status == QuoteStatus::Approved {
        return Err(actix_web::error::ErrorBadRequest(
            "Cannot edit approved quote",
        ));
    }
    if quote.profile_id != body.profile_id || quote.client_id != body.client_id {
        return Err(actix_web::error::ErrorBadRequest(
            "Cannot change profile_id or client_id",
        ));
    }
    quote.items = body
        .items
        .iter()
        .map(|i| LineItem {
            description: i.description.clone(),
            quantity: i.quantity,
            unit_price: i.unit_price,
        })
        .collect();
    quote.terms = body.terms.clone();
    quote.due_date = match &body.due_date {
        Some(ds) => match DateTime::parse_from_rfc3339(ds) {
            Ok(dt) => Some(DateTime::<Utc>::from(dt)),
            Err(_) => return Err(actix_web::error::ErrorBadRequest("Invalid due_date format")),
        },
        None => None,
    };
    quote.updated_at = Utc::now();
    quote.status = QuoteStatus::Draft; // Reset status when edited
    state.db.upsert_quote(&quote).map_err(|e| {
        log::error!("update_quote error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to update quote")
    })?;
    Ok(HttpResponse::Ok().json(quote))
}

/// Delete quote
#[delete("/quotes/{id}")]
async fn delete_quote(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    path: web::Path<Uuid>,
) -> Result<impl Responder> {
    let id = path.into_inner();
    state.db.delete_quote(&id).map_err(|e| match e {
        crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("Quote not found"),
        _ => actix_web::error::ErrorInternalServerError("Failed to delete quote"),
    })?;
    Ok(HttpResponse::NoContent().finish())
}

/// Serve SVG QR code for an invoice
#[get("/invoice/{id}/qr.svg")]
async fn get_invoice_qr_svg(
    state: web::Data<AppState>,
    path: web::Path<String>,
) -> Result<HttpResponse, actix_web::Error> {
    let unique_url = path.into_inner();

    // Check if invoice exists
    if let Ok(invoice) = state.db.get_invoice_by_slug(&unique_url) {
        let invoice_url = format!("/invoice/{}", invoice.unique_url);

        // Generate SVG QR code
        match qr::generate_qr_svg(&invoice_url) {
            Ok(svg) => {
                return Ok(HttpResponse::Ok().content_type("image/svg+xml").body(svg));
            }
            Err(e) => {
                log::error!("Failed to generate SVG QR code: {}", e);
                return Ok(HttpResponse::InternalServerError().body("Failed to generate QR code"));
            }
        }
    }

    Ok(HttpResponse::NotFound().body("Invoice not found"))
}

/// Approve a quote and convert it into an invoice.  Generates a QR
/// code for the invoice URL and stores it in the `data/qr_codes`
/// directory.  Returns the created invoice.
#[post("/quotes/{id}/approve")]
async fn approve_quote(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    path: web::Path<Uuid>,
) -> Result<impl Responder> {
    let quote_id = path.into_inner();
    // Convert quote to invoice (does not persist invoice)
    let mut invoice = state
        .db
        .convert_quote_to_invoice(&quote_id)
        .map_err(|e| match e {
            crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("Quote not found"),
            _ => actix_web::error::ErrorInternalServerError("Failed to convert quote"),
        })?;
    // Generate QR code for invoice URL (public route)
    let invoice_url = format!("/invoice/{}", invoice.unique_url);
    let qr_bytes = qr::generate_qr_png(&invoice_url).map_err(|e| {
        log::error!("generate QR error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to generate QR code")
    })?;
    // Create directory for QR codes
    let qr_dir = Path::new("data/qr_codes");
    if !qr_dir.exists() {
        fs::create_dir_all(qr_dir).map_err(|e| {
            log::error!("create qr dir error: {}", e);
            actix_web::error::ErrorInternalServerError("Failed to create QR directory")
        })?;
    }
    let qr_file_name = format!("{}.png", invoice.unique_url);
    let qr_path = qr_dir.join(&qr_file_name);
    let mut file = fs::File::create(&qr_path).map_err(|e| {
        log::error!("create qr file error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to create QR file")
    })?;
    file.write_all(&qr_bytes).map_err(|e| {
        log::error!("write qr file error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to write QR file")
    })?;
    invoice.qr_code_path = Some(qr_path.to_string_lossy().to_string());

    // In approve_quote function, after generating PNG:
    // Generate SVG QR code as well
    let svg_qr = qr::generate_qr_svg(&invoice_url).map_err(|e| {
        log::error!("generate SVG QR error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to generate SVG QR code")
    })?;

    let svg_file_name = format!("{}.svg", invoice.unique_url);
    let svg_path = qr_dir.join(&svg_file_name);
    let mut svg_file = fs::File::create(&svg_path).map_err(|e| {
        log::error!("create SVG qr file error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to create SVG QR file")
    })?;

    svg_file.write_all(svg_qr.as_bytes()).map_err(|e| {
        log::error!("write SVG qr file error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to write SVG QR file")
    })?;

    // Optionally store the SVG path as well
    invoice.svg_qr_code_path = Some(svg_path.to_string_lossy().to_string());

    // Persist invoice
    state.db.upsert_invoice(&invoice).map_err(|e| {
        log::error!("save invoice error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to save invoice")
    })?;
    Ok(HttpResponse::Created().json(invoice))
}

/// List invoices
#[get("/invoices")]
async fn list_invoices(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    query: web::Query<std::collections::HashMap<String, String>>,
) -> Result<impl Responder> {
    let profile_id = query
        .get("profile_id")
        .and_then(|s| Uuid::parse_str(s).ok());
    let client_id = query.get("client_id").and_then(|s| Uuid::parse_str(s).ok());
    let status = query.get("status").and_then(|s| match s.as_str() {
        "Unpaid" | "unpaid" => Some(InvoiceStatus::Unpaid),
        "Paid" | "paid" => Some(InvoiceStatus::Paid),
        _ => None,
    });
    let q = query.get("q").map(|s| s.as_str());
    let invoices = state
        .db
        .list_invoices(profile_id.as_ref(), client_id.as_ref(), status, q)
        .map_err(|e| {
            log::error!("list_invoices error: {}", e);
            actix_web::error::ErrorInternalServerError("Failed to list invoices")
        })?;
    Ok(HttpResponse::Ok().json(invoices))
}

/// Get an invoice by id.
#[get("/invoices/{id}")]
async fn get_invoice(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    path: web::Path<Uuid>,
) -> Result<impl Responder> {
    let id = path.into_inner();
    let invoice = state.db.get_invoice(&id).map_err(|e| match e {
        crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("Invoice not found"),
        _ => actix_web::error::ErrorInternalServerError("Failed to get invoice"),
    })?;
    Ok(HttpResponse::Ok().json(invoice))
}

/// Mark invoice as paid
#[post("/invoices/{id}/pay")]
async fn mark_invoice_paid(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    path: web::Path<Uuid>,
) -> Result<impl Responder> {
    let id = path.into_inner();
    let invoice = state.db.mark_invoice_paid(&id).map_err(|e| match e {
        crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("Invoice not found"),
        _ => actix_web::error::ErrorInternalServerError("Failed to mark paid"),
    })?;
    Ok(HttpResponse::Ok().json(invoice))
}

/// Download invoice PDF
#[get("/invoices/{id}/pdf")]
async fn download_invoice_pdf(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    path: web::Path<Uuid>,
) -> Result<impl Responder> {
    let id = path.into_inner();
    let invoice = state.db.get_invoice(&id).map_err(|e| match e {
        crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("Invoice not found"),
        _ => actix_web::error::ErrorInternalServerError("Failed to get invoice"),
    })?;
    let client = state
        .db
        .get_client(&invoice.client_id)
        .map_err(|e| match e {
            crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("Client not found"),
            _ => actix_web::error::ErrorInternalServerError("Failed to get client"),
        })?;
    let profile = state
        .db
        .get_profile(&invoice.profile_id)
        .map_err(|e| match e {
            crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("Profile not found"),
            _ => actix_web::error::ErrorInternalServerError("Failed to get profile"),
        })?;
    let pdf_bytes = pdf::generate_invoice_pdf(&invoice, &client, &profile).map_err(|e| {
        log::error!("generate pdf error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to generate PDF")
    })?;
    Ok(HttpResponse::Ok()
        .insert_header((header::CONTENT_TYPE, "application/pdf"))
        .body(pdf_bytes))
}

/// Public view of invoice using the unique URL slug.  Returns an HTML
/// page rendered from a simple template.  No authentication is
/// required to access this endpoint.
#[get("/invoice/{slug}")]
async fn view_invoice_public(
    state: web::Data<AppState>,
    path: web::Path<String>,
) -> Result<impl Responder> {
    let slug = path.into_inner();
    let invoice = state.db.get_invoice_by_slug(&slug).map_err(|e| match e {
        crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("Invoice not found"),
        _ => actix_web::error::ErrorInternalServerError("Failed to get invoice"),
    })?;
    let client = state
        .db
        .get_client(&invoice.client_id)
        .map_err(|e| match e {
            crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("Client not found"),
            _ => actix_web::error::ErrorInternalServerError("Failed to get client"),
        })?;
    let profile = state
        .db
        .get_profile(&invoice.profile_id)
        .map_err(|e| match e {
            crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("Profile not found"),
            _ => actix_web::error::ErrorInternalServerError("Failed to get profile"),
        })?;
    // Load HTML template
    let template_path = Path::new("frontend/invoice_template.html");
    let html = fs::read_to_string(template_path).map_err(|e| {
        log::error!("read template error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to read template")
    })?;
    // Replace placeholders
    let html = html
        .replace("{{INVOICE_NUMBER}}", &invoice.invoice_number)
        .replace(
            "{{INVOICE_DATE}}",
            &invoice.date.format("%Y-%m-%d").to_string(),
        )
        .replace(
            "{{INVOICE_DUE}}",
            &invoice
                .due_date
                .map(|d| d.format("%Y-%m-%d").to_string())
                .unwrap_or_else(|| "-".into()),
        )
        .replace("{{SELLER_NAME}}", &profile.seller_info.company_name)
        .replace("{{SELLER_ADDRESS}}", &profile.seller_info.address)
        .replace("{{SELLER_EMAIL}}", &profile.seller_info.email)
        .replace("{{SELLER_PHONE}}", &profile.seller_info.phone)
        .replace("{{CLIENT_NAME}}", &client.name)
        .replace("{{CLIENT_EMAIL}}", &client.email)
        .replace(
            "{{CLIENT_PHONE}}",
            &client.phone.clone().unwrap_or_default(),
        )
        .replace("{{TOTAL_AMOUNT}}", &format!("{:.2}", invoice.total))
        .replace("{{TERMS}}", &invoice.terms.clone().unwrap_or_default())
        .replace("{{PDF_LINK}}", &format!("/invoices/{}/pdf", invoice.id));
    // Render line items into HTML table rows
    let mut rows = String::new();
    for item in &invoice.items {
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{:.2}</td><td>{:.2}</td></tr>",
            item.description,
            item.quantity,
            item.unit_price,
            item.total()
        ));
    }
    let html = html.replace("{{LINE_ITEMS}}", &rows);
    Ok(HttpResponse::Ok()
        .insert_header((header::CONTENT_TYPE, "text/html; charset=utf-8"))
        .body(html))
}

//  ####       ####      #    #     #    #     ######     #    #     #####      ####
//  ####       ####      #    #     #    #     ######     #    #     #####      ####
// #    #     #    #     ##  ##     ##  ##     #          ##   #       #       #
// #    #     #    #     ##  ##     ##  ##     #          ##   #       #       #
// #          #    #     # ## #     # ## #     #####      # #  #       #        ####
// #          #    #     # ## #     # ## #     #####      # #  #       #        ####
// #          #    #     #    #     #    #     #          #  # #       #            #
// #          #    #     #    #     #    #     #          #  # #       #            #
// #    #     #    #     #    #     #    #     #          #   ##       #       #    #
// #    #     #    #     #    #     #    #     #          #   ##       #       #    #
//  ####       ####      #    #     #    #     ######     #    #       #        ####
//  ####       ####      #    #     #    #     ######     #    #       #        ####

// ---------- Comments ---------- -start
// ---------- Comments ---------- -start
// ---------- Comments ---------- -start
use actix_web::{
    // get, post, delete,
    patch,
    // web, HttpResponse, Responder, Result
};
// use uuid::Uuid;
use crate::models::Comment;
// use crate::auth::AuthenticatedUser;
use std::collections::HashMap;
// use chrono::Utc;

#[get("/pdf/ping")]
async fn pdf_ping() -> impl Responder {
    HttpResponse::Ok().body("pong")
}

// GET /pdf/{id}/comments?scope=public|private
// - public scope works without auth
// - private scope needs auth (otherwise falls back to public)
#[get("/pdf/{id}/comments")]
async fn list_pdf_comments(
    state: web::Data<AppState>,
    user: Option<AuthenticatedUser>, // ← optional
    path: web::Path<Uuid>,
    query: web::Query<HashMap<String, String>>,
) -> Result<impl Responder> {
    let file_id = path.into_inner();
    let scope = query.get("scope").map(|s| s.as_str()).unwrap_or("private");
    let viewer: Option<&str> = match (scope.eq_ignore_ascii_case("public"), &user) {
        (true, _) => None,                          // anyone can see public
        (false, Some(u)) => Some(u.0.sub.as_str()), // private => my public + my private
        (false, None) => None,                      // unauth'd private query => treat as public
    };

    let items = state
        .db
        .list_comments_scoped(&file_id, viewer)
        .map_err(|_| actix_web::error::ErrorInternalServerError("Failed to list comments"))?;
    Ok(HttpResponse::Ok().json(items))
}

#[derive(serde::Deserialize)]
struct NewCommentInput {
    page: i32,
    x: f32,
    y: f32,
    text: String,
    scope: Option<String>, // "public"|"private"
}

// POST /pdf/{id}/comments  (auth required)
#[post("/pdf/{id}/comments")]
async fn create_pdf_comment(
    state: web::Data<AppState>,
    user: AuthenticatedUser, // ← required
    path: web::Path<Uuid>,
    body: web::Json<NewCommentInput>,
) -> Result<impl Responder> {
    let file_id = path.into_inner();

    // ensure file exists
    let _ = state
        .db
        .get_file(&file_id)
        .map_err(|_| actix_web::error::ErrorNotFound("File not found"))?;

    let is_public = matches!(body.scope.as_deref(), Some("public") | Some("Public"));
    let c = Comment::new(
        file_id,
        user.0.sub.clone(), // ← from Claims.sub
        body.page,
        body.x,
        body.y,
        body.text.clone(),
        is_public,
    );
    state
        .db
        .upsert_comment(&c)
        .map_err(|_| actix_web::error::ErrorInternalServerError("Failed to save comment"))?;
    Ok(HttpResponse::Created().json(c))
}

// DELETE /pdf/{id}/comments/{cid}  (author only)
#[delete("/pdf/{id}/comments/{cid}")]
async fn delete_pdf_comment(
    state: web::Data<AppState>,
    user: AuthenticatedUser,
    path: web::Path<(Uuid, Uuid)>,
) -> Result<impl Responder> {
    let (file_id, cid) = path.into_inner();

    // Load comments visible to me (includes my private)
    let mine = state
        .db
        .list_comments_scoped(&file_id, Some(user.0.sub.as_str()))
        .map_err(|_| actix_web::error::ErrorInternalServerError("Failed to load comments"))?;

    let c = mine
        .into_iter()
        .find(|c| c.id == cid)
        .ok_or_else(|| actix_web::error::ErrorNotFound("Comment not found"))?;

    if c.user_id != user.0.sub {
        return Err(actix_web::error::ErrorForbidden("Only author can delete"));
    }

    let _ = state
        .db
        .delete_comment(&file_id, &cid)
        .map_err(|_| actix_web::error::ErrorInternalServerError("Failed to delete"))?;
    Ok(HttpResponse::NoContent().finish())
}

// ---------- Comments ---------- -public
// ---------- Comments ---------- -public
// ---------- Comments ---------- -public

#[derive(serde::Deserialize)]
struct Visibility {
    is_public: bool,
}


// ---------- Comments ---------- -end
// ---------- Comments ---------- -end
// ---------- Comments ---------- -end

// #######  ##   ##        ########   ########
// #######  ##   ##        ########   ########
// ##       ##   ##        ##       ##
// ##       ##   ##        ##       ##
// #####    ##   ##        ######     ########
// #####    ##   ##        ######     ########
// ##       ##   ##        ##                 ##
// ##       ##   ##        ##                 ##
// ##       ##   ##        ##       ##        ##
// ##       ##   ##        ##       ##        ##
// ##       ##   ########  ########   ########
// ##       ##   ########  ########   ########
// ---------- Files ---------- -start
// ---------- Files ---------- -start
// ---------- Files ---------- -start

// use actix_web::{get, web, HttpResponse, Result};
// use std::io::Write;
// use uuid::Uuid;
use zip::CompressionMethod;
// use zip::write::{ExtendedFileOptions, FileOptions, ZipWriter};
use zip::write::{FileOptions, ZipWriter};

#[get("/files/zip")]
async fn files_zip(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    q: web::Query<std::collections::HashMap<String, String>>,
) -> Result<HttpResponse> {
    let ids_str = q.get("ids").ok_or_else(|| actix_web::error::ErrorBadRequest("ids required"))?;
    let ids: Vec<Uuid> = ids_str.split(',').filter_map(|s| Uuid::parse_str(s).ok()).collect();
    if ids.is_empty() {
        return Err(actix_web::error::ErrorBadRequest("no valid ids"));
    }

    let mut buf: Vec<u8> = Vec::new();
    {
        // write into an in-memory Vec via Cursor
        let cursor = std::io::Cursor::new(&mut buf);
        let mut zip = ZipWriter::new(cursor);

        // zip 5.x: FileOptions is generic -> specify the `()` extension type
        let opts: FileOptions<'static, ()> = FileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .unix_permissions(0o644);

        for id in ids {
            let f = state.db.get_file(&id)
                .map_err(|_| actix_web::error::ErrorNotFound("file"))?;
            let path = std::path::Path::new(&f.path);

            // ✅ build a String, not a &str to a temporary
            let name: String = path
                .file_name()
                .and_then(|s| s.to_str())
                .map(|s| s.to_owned())
                .unwrap_or_else(|| id.to_string());

            zip.start_file(&name, opts)
                .map_err(|_| actix_web::error::ErrorInternalServerError("zip start"))?;

            let bytes = std::fs::read(path)
                .map_err(|_| actix_web::error::ErrorInternalServerError("read file"))?;
            zip.write_all(&bytes)
                .map_err(|_| actix_web::error::ErrorInternalServerError("zip write"))?;
        }

        // finishing flushes data into the underlying cursor (&mut Vec<u8>)
        let _ = zip.finish()
            .map_err(|_| actix_web::error::ErrorInternalServerError("zip finish"))?;
    }

    Ok(HttpResponse::Ok()
        .append_header(("Content-Type", "application/zip"))
        .append_header(("Content-Disposition", "attachment; filename=\"files.zip\""))
        .body(buf))
}




// -------------------------------------------------------------------------
// File manager endpoints
// PATCH /files/{id}/visibility  (auth as you prefer)
#[patch("/files/{id}/visibility")]
async fn set_file_visibility(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    path: web::Path<Uuid>,
    body: web::Json<Visibility>,
) -> Result<impl Responder> {
    let id = path.into_inner();
    let _ = state
        .db
        .get_file(&id)
        .map_err(|_| actix_web::error::ErrorNotFound("File not found"))?;

    state
        .db
        .set_file_public(&id, body.is_public)
        .map_err(|_| actix_web::error::ErrorInternalServerError("Failed to update visibility"))?;
    Ok(HttpResponse::NoContent().finish())
}

// GET /public/files/{id}  (no auth)
#[get("/public/files/{id}")]
async fn download_file_public(
    state: web::Data<AppState>,
    path: web::Path<Uuid>,
) -> Result<impl Responder> {
    let id = path.into_inner();
    let entry = state
        .db
        .get_file(&id)
        .map_err(|_| actix_web::error::ErrorNotFound("File not found"))?;
    if !state.db.is_file_public(&id).unwrap_or(false) {
        return Err(actix_web::error::ErrorUnauthorized("Not public"));
    }
    let named = actix_files::NamedFile::open(std::path::PathBuf::from(entry.path))
        .map_err(|_| actix_web::error::ErrorInternalServerError("Failed to open file"))?;
    Ok(named)
}
/// Download a file by id.  Streams the file contents back to the client
/// with an appropriate content type based on the file extension.
#[get("/files/{id}")]
async fn download_file(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    path: web::Path<Uuid>,
) -> Result<impl Responder> {
    let id = path.into_inner();
    let entry = state.db.get_file(&id).map_err(|e| match e {
        crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("File not found"),
        _ => actix_web::error::ErrorInternalServerError("Failed to get file"),
    })?;
    let file_path = PathBuf::from(entry.path.clone());
    let named = NamedFile::open(file_path.clone()).map_err(|e| {
        log::error!("open file error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to open file")
    })?;
    Ok(named)
}

/// List files.  Optional query parameters:
/// - folder: filter by folder name
#[get("/files")]
async fn list_files(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    query: web::Query<std::collections::HashMap<String, String>>,
) -> Result<impl Responder> {
    let folder = query.get("folder").map(|s| s.as_str());
    let files = state.db.list_files(folder).map_err(|e| {
        log::error!("list files error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to list files")
    })?;
    Ok(HttpResponse::Ok().json(files))
}

/// Upload a new file.  Accepts multipart/form-data with at least one
/// file field.  Optional query parameters:
/// - folder: folder name to assign to the uploaded file
/// - tag: category tag to assign to the file
#[post("/files")]
async fn upload_file(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    query: web::Query<std::collections::HashMap<String, String>>,
    mut payload: Multipart,
) -> Result<impl Responder> {
    let folder = query.get("folder").cloned();
    let tag = query.get("tag").cloned();
    // Ensure base directory exists
    let base_dir = Path::new("data/files");
    if !base_dir.exists() {
        fs::create_dir_all(base_dir).map_err(|e| {
            log::error!("create files dir error: {}", e);
            actix_web::error::ErrorInternalServerError("Failed to create files directory")
        })?;
    }
    // Determine folder path
    let target_dir = if let Some(ref f) = folder {
        let p = base_dir.join(f);
        if !p.exists() {
            fs::create_dir_all(&p).map_err(|e| {
                log::error!("create folder dir error: {}", e);
                actix_web::error::ErrorInternalServerError("Failed to create folder directory")
            })?;
        }
        p
    } else {
        base_dir.to_path_buf()
    };
    // Iterate over multipart parts
    while let Some(item) = payload.next().await {
        let mut field = item?;
        let disposition = field.content_disposition().clone();
        if let Some(filename) = disposition.get_filename() {
            // Sanitize filename to prevent directory traversal
            let sanitized = filename.replace('/', "_").replace('\\', "_");
            let filepath = target_dir.join(&sanitized);
            let mut bytes: Vec<u8> = Vec::new();
            while let Some(chunk) = field.next().await {
                let data = chunk?;
                bytes.extend_from_slice(&data);
            }
            // Write file to disk
            let mut file = fs::File::create(&filepath).map_err(|e| {
                log::error!("create uploaded file error: {}", e);
                actix_web::error::ErrorInternalServerError("Failed to save file")
            })?;
            file.write_all(&bytes).map_err(|e| {
                log::error!("write uploaded file error: {}", e);
                actix_web::error::ErrorInternalServerError("Failed to write file")
            })?;
            // Create file entry and persist
            let rel_path = filepath.to_string_lossy().to_string();
            let entry = crate::models::FileEntry::new(
                sanitized,
                folder.clone(),
                bytes.len() as u64,
                tag.clone(),
                rel_path.clone(),
            );
            state.db.upsert_file(&entry).map_err(|e| {
                log::error!("save file entry error: {}", e);
                actix_web::error::ErrorInternalServerError("Failed to save file metadata")
            })?;
            return Ok(HttpResponse::Created().json(entry));
        }
    }
    Err(actix_web::error::ErrorBadRequest("No file provided"))
}


/// Delete a file entry and remove the file from disk.
#[delete("/files/{id}")]
async fn delete_file(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    path: web::Path<Uuid>,
) -> Result<impl Responder> {
    let id = path.into_inner();
    let entry = state.db.delete_file(&id).map_err(|e| match e {
        crate::db::DbError::NotFound => actix_web::error::ErrorNotFound("File not found"),
        _ => actix_web::error::ErrorInternalServerError("Failed to delete file metadata"),
    })?;
    // Remove physical file
    let p = PathBuf::from(entry.path.clone());
    if let Err(e) = fs::remove_file(&p) {
        // Log and ignore if file removal fails
        log::warn!("failed to remove file from disk: {}", e);
    }
    Ok(HttpResponse::NoContent().finish())
}

#[get("/favicon.ico")]
async fn favicon() -> Result<NamedFile> {
    Ok(NamedFile::open("frontend/favicon.ico")?)
}

/// List all folder names.  Only folders that contain files are returned.
// #[get("/folders")]
// async fn list_folders(
//     state: web::Data<AppState>,
//     _user: AuthenticatedUser,
// ) -> Result<impl Responder> {
//     let folders = state.db.list_folders().map_err(|e| {
//         log::error!("list folders error: {}", e);
//         actix_web::error::ErrorInternalServerError("Failed to list folders")
//     })?;
//     Ok(HttpResponse::Ok().json(folders))
// }

// routes.rs
// use actix_web::{get, web, HttpResponse, Responder};
// use serde::Serialize;

#[derive(Serialize)]
struct FolderItem {
    owner: String,
    folder: String,     // path relative to owner (e.g. "2026/NewSub")
    shared: bool,       // false = owned
}

// public
// #[get("/folders")]
// async fn list_folders(state: web::Data<AppState>, _user: AuthenticatedUser) -> impl Responder {
//     match state.db.list_all_folders() {
//         Ok(list) => HttpResponse::Ok().json(list),
//         Err(_) => HttpResponse::InternalServerError().finish(),
//     }
// }

#[get("/folders")]
async fn list_folders(
    state: web::Data<AppState>,
    user: AuthenticatedUser,
    q: web::Query<std::collections::HashMap<String,String>>,
) -> impl Responder {
    let scope = q.get("scope").map(|s| s.as_str()).unwrap_or("all");
    let me = user.0.sub;

    let mut items: Vec<FolderItem> = Vec::new();

    if scope != "shared" {
        match state.db.list_folders_for_owner(&me) {
            Ok(list) => items.extend(list.into_iter().map(|f| FolderItem{ owner: me.clone(), folder: f, shared: false })),
            Err(e) => { log::error!("list_folders_for_owner: {}", e); }
        }
    }

    if scope != "owned" {
        match state.db.list_folders_shared_with(&me) {
            Ok(list) => items.extend(list.into_iter().map(|(own,f)| FolderItem{ owner: own, folder: f, shared: true })),
            Err(e) => { log::error!("list_folders_shared_with: {}", e); }
        }
    }

    // Optional: sort by owner then folder
    items.sort_by(|a,b| a.owner.cmp(&b.owner).then(a.folder.cmp(&b.folder)));
    HttpResponse::Ok().json(items)
}
/// List all folder names.  Only folders that contain files are returned.
#[get("/folders_by_owner")]
async fn list_folders_for_owner(
    state: web::Data<AppState>,
    user: AuthenticatedUser,
) -> Result<impl Responder> {
    // tie folder to the creator (or your team/org id if you have one in claims)
    let owner = &user.0.sub;
    let folders = state.db.list_folders_for_owner(owner).map_err(|e| {
        log::error!("list folders error: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to list folders")
    })?;
    Ok(HttpResponse::Ok().json(folders))
}

// for files
//  use serde::Deserialize;
//  use actix_web::{post, web, HttpResponse, Result};
//  use uuid::Uuid;

// POST /folders  { name: String }
#[derive(Deserialize)]
struct NewFolder {
    name: String,
}



#[get("/folders/summary")]
async fn folders_summary(state: web::Data<AppState>, _user: AuthenticatedUser) -> impl Responder {
    match state.db.folders_summary() {
        Ok(rows) => HttpResponse::Ok().json(rows),
        Err(_)   => HttpResponse::InternalServerError().finish(),
    }
}

// sanitize: only letters, numbers, space, _ - /, max 128
fn sanitize_folder(raw: &str) -> Result<String, actix_web::Error> {
    let s = raw.trim().trim_matches('/');
    if s.is_empty() || s.len() > 128 {
        return Err(actix_web::error::ErrorBadRequest("Invalid folder name"));
    }
    if !s.chars().all(|c| c.is_alphanumeric() || " _-//".contains(c)) {
        return Err(actix_web::error::ErrorBadRequest("Invalid characters in folder name"));
    }
    Ok(s.to_string())
}

// this is shared folders with everyone
// #[post("/folders")]
// async fn create_folder(
//     state: web::Data<AppState>,
//     _user: AuthenticatedUser,
//     body: web::Json<NewFolder>,
// ) -> Result<HttpResponse> {
//     let name = body.name.trim();
//     if name.is_empty() {
//         return Err(actix_web::error::ErrorBadRequest("Folder name required"));
//     }
//     // persist empty folder marker (many apps derive folders from files; we store a marker so empty folders exist)
//     state
//         .db
//         .create_folder(name)
//         .map_err(|_| actix_web::error::ErrorInternalServerError("Failed to create folder"))?;
//     Ok(HttpResponse::Created().finish())
// }
// #[post("/folders")]
// async fn create_folder(
//     state: web::Data<AppState>,
//     user: AuthenticatedUser,
//     body: web::Json<NewFolder>,
// ) -> Result<HttpResponse> {
//     let name = sanitize_folder(&body.name)?;
//     // tie folder to the creator (or your team/org id if you have one in claims)
//     let owner = &user.0.sub;

//     match state.db.create_folder_for_owner(owner, &name) {
//         Ok(()) => Ok(HttpResponse::Created().json(serde_json::json!({ "name": name }))),
//         Err(DbError::AlreadyExists) => Err(actix_web::error::ErrorConflict("Folder already exists")),
//         Err(_) => Err(actix_web::error::ErrorInternalServerError("Failed to create folder")),
//     }
// }
// routes.rs
// use serde::Deserialize;
// use actix_web::{post, get, web, HttpResponse, Responder, Result};
// use crate::auth::AuthenticatedUser;

// #[derive(Deserialize)]
// struct NewFolder { name: String }

// Helper: decide where files live on disk.
// Adjust to your config. If you already have a canonical root in Settings, use it.
fn files_root(_state: &AppState) -> std::path::PathBuf {
    // TODO: replace with your real field (e.g. state.settings.files_dir.clone().into())
    std::path::PathBuf::from("data/files")
}
#[post("/folders")]
async fn create_folder(
    state: web::Data<AppState>,
    user: AuthenticatedUser,            // secures route
    body: web::Json<NewFolder>,
) -> Result<impl Responder> {
    let name = sanitize_folder(&body.name)?;      // e.g. "2026/NewSub"
    let owner = &user.0.sub;

    // persist for this owner only
    match state.db.create_folder_for_owner(owner, &name) {
        Ok(()) => {
            // OPTIONAL: create on disk under data/files/<owner>/<name>
            let disk_path = files_root(&state).join(owner).join(&name);
            if let Err(err) = std::fs::create_dir_all(&disk_path) {
                log::warn!("create_dir_all({:?}) failed: {}", disk_path, err);
            }
            Ok(HttpResponse::Created().json(serde_json::json!({ "name": name })))
        }
        Err(DbError::AlreadyExists) => Err(actix_web::error::ErrorConflict("Folder already exists")),
        Err(_) => Err(actix_web::error::ErrorInternalServerError("Failed to create folder")),
    }
}


// POST /files/move  { ids: [Uuid], target_folder: String }
#[derive(Deserialize)]
struct FileBulkOp {
    ids: Vec<Uuid>,
    target_folder: String,
}

#[post("/files/move")]
async fn files_move(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    body: web::Json<FileBulkOp>,
) -> Result<HttpResponse> {
    state
        .db
        .move_files(&body.ids, &body.target_folder)
        .map_err(|_| actix_web::error::ErrorInternalServerError("Move failed"))?;
    Ok(HttpResponse::NoContent().finish())
}

// POST /files/copy  { ids: [Uuid], target_folder: String }
#[post("/files/copy")]
async fn files_copy(
    state: web::Data<AppState>,
    _user: AuthenticatedUser,
    body: web::Json<FileBulkOp>,
) -> Result<HttpResponse> {
    state
        .db
        .copy_files(&body.ids, &body.target_folder)
        .map_err(|_| actix_web::error::ErrorInternalServerError("Copy failed"))?;
    Ok(HttpResponse::NoContent().finish())
}

// ---------- Files ---------- -end
// ---------- Files ---------- -end
// ---------- Files ---------- -end
