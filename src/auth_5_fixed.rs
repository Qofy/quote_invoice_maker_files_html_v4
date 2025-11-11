use crate::models::Settings;
use actix_web::{dev::Payload, error::ErrorUnauthorized, Error, FromRequest, HttpRequest};
use paseto::tokens::{validate_local_token, PasetoBuilder};
use serde::{Deserialize, Serialize};
use serde_json::json;
use chrono::{Utc, Duration};
use std::future::{ready, Ready};
use anyhow::{Result, anyhow};

use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use password_hash::{SaltString, PasswordHash, rand_core::OsRng};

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
        Self {
            sub,
            iss: settings.issuer.clone(),
            exp: now + expires_in_seconds,
            iat: now,
        }
    }
}

pub fn create_token(sub: &str, settings: &Settings, expires_in_seconds: i64) -> Result<String> {
    let now = Utc::now();
    let exp = now + Duration::seconds(expires_in_seconds);
    let claims = Claims::new(sub.to_string(), settings, expires_in_seconds);

    let token = PasetoBuilder::new()
        .set_encryption_key(settings.jwt_secret.as_bytes())
        .set_issued_at(Some(now))
        .set_expiration(&exp)
        .set_claim("sub", json!(claims.sub))
        .set_claim("iss", json!(claims.iss))
        .set_claim("exp", json!(claims.exp))
        .set_claim("iat", json!(claims.iat))
        .build()
        .map_err(|e| anyhow!(e.to_string()))?;

    Ok(token)
}

pub fn verify_token(token: &str, settings: &Settings) -> Result<Claims> {
    let claims_json = validate_local_token(
        token,
        None,
        settings.jwt_secret.as_bytes(),
        &paseto::tokens::TimeBackend::default(),
    )
    .map_err(|e| anyhow!(e.to_string()))?;

    let claims: Claims = serde_json::from_value(claims_json)?;
    Ok(claims)
}

pub struct AuthenticatedUser(pub Claims);

impl FromRequest for AuthenticatedUser {
    type Error = Error;
    type Future = Ready<Result<Self, Self::Error>>;

    fn from_request(req: &HttpRequest, _: &mut Payload) -> Self::Future {
        let settings = req
            .app_data::<crate::state::AppState>()
            .map(|s| s.settings.clone());

        let settings = if let Some(s) = settings {
            s
        } else {
            return ready(Err(ErrorUnauthorized("Missing app settings")));
        };

        if let Some(auth) = req.headers().get(actix_web::http::header::AUTHORIZATION) {
            if let Ok(auth_str) = auth.to_str() {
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

pub fn hash_password(password: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .unwrap()
        .to_string()
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    let parsed = PasswordHash::new(hash).unwrap();
    Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok()
}
