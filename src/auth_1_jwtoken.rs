use crate::models::Settings;
use actix_web::dev::Payload;
use actix_web::{
    error::ErrorUnauthorized,
    Error,
    FromRequest,
    // HttpMessage,
    HttpRequest,
};
use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use std::future::{ready, Ready};
use std::time::{SystemTime, UNIX_EPOCH};

use hex;
use sha2::{Digest, Sha256};

/// Claims stored inside a JWT.  Additional custom fields can be added
/// here as needed, such as roles or permissions.
#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub iss: String,
    pub exp: usize,
    pub iat: usize,
}

impl Claims {
    pub fn new(sub: String, settings: &Settings, expires_in_seconds: u64) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as usize;
        Claims {
            sub,
            iss: settings.issuer.clone(),
            exp: (now as u64 + expires_in_seconds) as usize,
            iat: now,
        }
    }
}

/// Generate a signed JWT for a user.  The `sub` claim uniquely
/// identifies the subject of the token.  Tokens expire after the
/// provided number of seconds.
pub fn create_token(
    sub: &str,
    settings: &Settings,
    expires_in_seconds: u64,
) -> Result<String, jsonwebtoken::errors::Error> {
    let claims = Claims::new(sub.to_string(), settings, expires_in_seconds);
    let header = Header::default();
    encode(
        &header,
        &claims,
        &EncodingKey::from_secret(settings.jwt_secret.as_bytes()),
    )
}

/// Verify a JWT and return the contained claims.
pub fn verify_token(
    token: &str,
    settings: &Settings,
) -> Result<Claims, jsonwebtoken::errors::Error> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_exp = true;
    let token_data = decode::<Claims>(
        token,
        &DecodingKey::from_secret(settings.jwt_secret.as_bytes()),
        &validation,
    )?;
    Ok(token_data.claims)
}

/// Extractor for authenticated routes.  Wraps a `Claims` object which
/// identifies the user.  If the request lacks a valid Bearer token
/// the request will be rejected with a 401 Unauthorized response.
pub struct AuthenticatedUser(pub Claims);
// pub struct AuthenticatedUser();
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

/// Hash a plain text password using SHA‑256 and return the result as
/// a lowercase hexadecimal string.  Note: In production systems you
/// should use a slow password hashing algorithm such as Argon2 or
/// bcrypt.  SHA‑256 is used here purely for simplicity.
pub fn hash_password(password: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(password.as_bytes());
    let result = hasher.finalize();
    hex::encode(result)
}

/// Verify that a plain text password matches the stored hash.
pub fn verify_password(password: &str, hash: &str) -> bool {
    hash_password(password) == hash
}
