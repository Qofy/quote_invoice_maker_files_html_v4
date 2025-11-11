use crate::models::Settings;
use actix_web::dev::Payload;
use actix_web::{
    error::ErrorUnauthorized,
    Error,
    FromRequest,
    HttpRequest,
};
use paseto::{tokens::{PasetoBuilder, validate_local_token, TimeBackend}, V2_LOCAL};
use serde::{Deserialize, Serialize};
use std::future::{ready, Ready};
use time::{OffsetDateTime, Duration};

use hex;
use sha2::{Digest, Sha256};

#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub iss: String,
    pub exp: i64,
    pub iat: i64,
}

impl Claims {
    pub fn new(sub: String, settings: &Settings, expires_in_seconds: i64) -> Self {
        let now = OffsetDateTime::now_utc().unix_timestamp();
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
) -> Result<String, anyhow::Error> {
    let now = OffsetDateTime::now_utc();
    let exp = now + Duration::seconds(expires_in_seconds);

    let claims = Claims::new(sub.to_string(), settings, expires_in_seconds);

    let token = PasetoBuilder::new()
        .set_encryption_key(settings.jwt_secret.as_bytes())
        .set_issued_at(Some(now))
        .set_expiration(exp)
        .set_claim("sub", &claims.sub)?
        .set_claim("iss", &claims.iss)?
        .set_claim("exp", &claims.exp)?
        .set_claim("iat", &claims.iat)?
        .build()?;

    Ok(token)
}

pub fn verify_token(
    token: &str,
    settings: &Settings,
) -> Result<Claims, anyhow::Error> {
    let json = validate_local_token(
        token,
        None,
        settings.jwt_secret.as_bytes(),
        &TimeBackend::Chrono,
    )?;

    let claims: Claims = serde_json::from_str(&json)?;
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

pub fn hash_password(password: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(password.as_bytes());
    let result = hasher.finalize();
    hex::encode(result)
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    hash_password(password) == hash
}
