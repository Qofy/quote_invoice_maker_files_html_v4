use crate::db::Database;
use crate::models::Settings;
use std::sync::Arc;

/// Global application state shared across all request handlers.  Contains
/// an atomic reference to the database and a copy of runtime settings.
#[derive(Clone)]
pub struct AppState {
    pub db: Arc<Database>,
    pub settings: Settings,
}
