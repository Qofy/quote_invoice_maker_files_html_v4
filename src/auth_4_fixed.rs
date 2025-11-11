use crate::models::Settings;
use actix_web::dev::Payload;
use actix_web::{
    error::ErrorUnauthorized,
    Error,
    FromRequest,
    HttpRequest,
};
use paseto::tokens::{PasetoBuilder, validate_local_token};
use serde::{Deserialize, Serialize};
use std::future::{ready, Ready};
use chrono::{Utc, Duration};
use serde_json::json;
use anyhow::Result;

use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use argon2::password_hash::{SaltString, rand_core::OsRng};

#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub iss: String,
    pub exp: i64,
    pub iat: i64,
}

impl Claims {
    pub fn new(sub: String, settings: &Settings, expires_in_seconds: i64) -> Self {
        let now = Utc::now().timestamp();
        Claims {
            sub,
            iss: settings.issuer.clone(),
            exp: now + expires_in_seconds,
            iat: now,
        }
    }
}

pub fn create_token(
    sub: &str,
    settings: &Settings,
    expires_in_seconds: i64,
) -> Result<String> {
    let now = Utc::now();
    let exp = now + Duration::seconds(expires_in_seconds);

    let claims = Claims::new(sub.to_string(), settings, expires_in_seconds);

    let token = PasetoBuilder::new()
        .set_encryption_key(settings.jwt_secret.as_bytes())
        .set_issued_at(&now)
        .set_expiration(&exp)
        .set_claim("sub", json!(claims.sub))
        .set_claim("iss", json!(claims.iss))
        .set_claim("exp", json!(claims.exp))
        .set_claim("iat", json!(claims.iat))
        .build()?;

    Ok(token)
}

pub fn verify_token(token: &str, settings: &Settings) -> Result<Claims> {
    let json_value = validate_local_token(
        token,
        None,
        settings.jwt_secret.as_bytes(),
        &Utc
    )?;

    let claims: Claims = serde_json::from_value(json_value)?;
    Ok(claims)
}

pub struct AuthenticatedUser(pub Claims);

impl FromRequest for AuthenticatedUser {
    type Error = Error;
    type Future = Ready<Result<Self, Self::Error>>;

    fn from_request(req: &HttpRequest, _: &mut Payload) -> Self::Future {
        let settings = req
            .app_data::<crate::state::AppState>()
            .map(|state| state.settings.clone());

        let settings = if let Some(s) = settings {
            s
        } else {
            return ready(Err(ErrorUnauthorized("Missing app settings")));
        };

        if let Some(auth_header) = req.headers().get(actix_web::http::header::AUTHORIZATION) {
            if let Ok(auth_str) = auth_header.to_str() {
                if let Some(token) = auth_str.strip_prefix("Bearer ") {
                    match verify_token(token, &settings) {
                        Ok(claims) => return ready(Ok(AuthenticatedUser(claims))),
                        Err(_) => return ready(Err(ErrorUnauthorized("Invalid token"))),
                    }
                }
            }
        }

        ready(Err(ErrorUnauthorized("Authorization header missing")))
    }
}

/// Hash password securely with Argon2
pub fn hash_password(password: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    let argon2 = Argon2::default();
    let hash = argon2
        .hash_password(password.as_bytes(), &salt)
        .unwrap()
        .to_string();
    hash
}

/// Verify password against Argon2 hash
pub fn verify_password(password: &str, hash: &str) -> bool {
    let parsed_hash = PasswordHash::new(hash).unwrap();
    Argon2::default().verify_password(password.as_bytes(), &parsed_hash).is_ok()
}
