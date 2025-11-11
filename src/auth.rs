// auth.rs
use crate::models::Settings;
use actix_web::{
    dev::Payload, error::ErrorUnauthorized, http::header, web, Error, FromRequest, HttpRequest,
};
use anyhow::{anyhow, Result};
use chrono::{DateTime, Duration, Utc};
use paseto::tokens::{validate_local_token, PasetoBuilder, TimeBackend};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::future::{ready, Ready};

use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use password_hash::{rand_core::OsRng, PasswordHash, SaltString};
use sha2::{Digest, Sha256};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Claims {
    pub sub: String,
    pub iss: String,
    pub exp: i64,
    pub iat: i64,
}

// impl Claims {
//     pub fn new(sub: String, settings: &Settings, expires_in_seconds: i64) -> Self {
//         let now = Utc::now().timestamp();
//         Self {
//             sub,
//             iss: settings.issuer.clone(),
//             exp: now + expires_in_seconds,
//             iat: now,
//         }
//     }
// }

fn paseto_key(secret: &str) -> [u8; 32] {
    let digest = Sha256::digest(secret.as_bytes());
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest[..32]);
    key
}

pub fn create_token(sub: &str, settings: &Settings, expires_in_seconds: i64) -> Result<String> {
    let now = Utc::now();
    let exp = now + Duration::seconds(expires_in_seconds);
    // let claims = Claims::new(sub.to_string(), settings, expires_in_seconds);
    let key = paseto_key(&settings.jwt_secret);

    // Do NOT add custom "exp"/"iat" claims; builder sets standard ones.
    PasetoBuilder::new()
        .set_encryption_key(&key)
        .set_issued_at(Some(now))
        .set_expiration(&exp)
        .set_claim("sub", sub.into())
        .set_claim("iss", settings.issuer.clone().into())
        .build()
        .map_err(|e| anyhow!(e.to_string()))
}

pub fn verify_token(token: &str, settings: &crate::models::Settings) -> Result<Claims> {
    let key = paseto_key(&settings.jwt_secret);
    let v: Value = validate_local_token(token, None, &key, &TimeBackend::Chrono)
        .map_err(|e| anyhow!(e.to_string()))?;

    let sub = v
        .get("sub")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("missing sub"))?
        .to_string();
    let iss = v
        .get("iss")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let iat = parse_ts(v.get("iat")).ok_or_else(|| anyhow!("missing/invalid iat"))?;
    let exp = parse_ts(v.get("exp")).ok_or_else(|| anyhow!("missing/invalid exp"))?;

    Ok(Claims { sub, iss, iat, exp })
}

fn parse_ts(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::String(s) => DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|dt| dt.timestamp()),
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        _ => None,
    }
}

#[allow(dead_code)]
pub struct AuthenticatedUser(pub Claims);

impl FromRequest for AuthenticatedUser {
    type Error = Error;
    type Future = Ready<Result<Self, Self::Error>>;

    fn from_request(req: &HttpRequest, _: &mut Payload) -> Self::Future {
        let state = match req.app_data::<web::Data<crate::state::AppState>>() {
            Some(s) => s.clone(),
            None => return ready(Err(ErrorUnauthorized("Missing app state"))),
        };
        let settings = &state.settings;

        if let Some(token) = bearer_from_header(req).or_else(|| access_token_from_query(req)) {
            match verify_token(&token, settings) {
                Ok(claims) => return ready(Ok(AuthenticatedUser(claims))),
                Err(e) => {
                    log::warn!("token verify failed: {}", e);
                    return ready(Err(ErrorUnauthorized("Invalid or expired token")));
                }
            }
        }
        ready(Err(ErrorUnauthorized("Authorization header missing")))
    }
}

fn bearer_from_header(req: &HttpRequest) -> Option<String> {
    let h = req.headers().get(header::AUTHORIZATION)?;
    let s = h.to_str().ok()?;
    let mut parts = s.splitn(2, ' ');
    let scheme = parts.next()?.trim();
    let token = parts.next()?.trim();
    if scheme.eq_ignore_ascii_case("bearer") && !token.is_empty() {
        Some(token.to_string())
    } else {
        None
    }
}

fn access_token_from_query(req: &HttpRequest) -> Option<String> {
    // supports ?access_token=... as a fallback (handy for .rest/manual testing)
    req.query_string()
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find_map(|(k, v)| {
            if k == "access_token" && !v.is_empty() {
                Some(v.to_string())
            } else {
                None
            }
        })
}

// impl FromRequest for AuthenticatedUser {
//     type Error = Error;
//     type Future = Ready<Result<Self, Self::Error>>;
//
//     fn from_request(req: &HttpRequest, _: &mut Payload) -> Self::Future {
//         let settings = match req.app_data::<crate::state::AppState>() {
//             Some(s) => s.settings.clone(),
//             None => return ready(Err(ErrorUnauthorized("Missing app settings"))),
//         };
//
//         if let Some(auth) = req.headers().get(actix_web::http::header::AUTHORIZATION) {
//             if let Ok(auth_str) = auth.to_str() {
//                 if let Some(token) = auth_str.strip_prefix("Bearer ") {
//                     return match verify_token(token, &settings) {
//                         Ok(claims) => ready(Ok(AuthenticatedUser(claims))),
//                         Err(_) => ready(Err(ErrorUnauthorized("Invalid token"))),
//                     };
//                 }
//             }
//         }
//         ready(Err(ErrorUnauthorized("Authorization header missing")))
//     }
// }

pub fn hash_password(password: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .unwrap()
        .to_string()
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    let parsed = PasswordHash::new(hash).unwrap();
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}
