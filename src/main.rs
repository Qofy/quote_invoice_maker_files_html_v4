//! Entry point and CLI for the quote and invoice management system.
//!
//! By default the application starts the Actix Web server.  Use the
//! `list-routes`, `export` and `import` subcommands to inspect routes
//! and export/import the database from JSON files.  The server
//! provides JWT-based authentication and a minimal REST API for
//! managing profiles, clients, quotes and invoices.

mod auth;
mod db;
mod models;
mod pdf;
mod qr;
mod routes;
mod state;

use actix_cors::Cors;
use actix_web::{middleware::Logger, web, App, HttpServer};
use clap::{Parser, Subcommand};
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;

use crate::db::Database;
use crate::state::AppState;

#[derive(Parser)]
#[command(name = "quote_invoice_maker")]
#[command(author = "Your Name <you@example.com>")]
#[command(version = "0.1.0")]
#[command(about = "Manage quotes and invoices via a REST API", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Start the HTTP server
    Serve {
        /// Address to listen on (default: 127.0.0.1)
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        /// Port to listen on (default: 8080)
        #[arg(long, default_value_t = 8080)]
        port: u16,
    },
    /// List API routes
    ListRoutes,
    /// Export the database contents to a JSON file
    Export {
        /// File path to write JSON data
        file: PathBuf,
    },
    /// Import data from a JSON file into the database
    Import {
        /// File path to read JSON data
        file: PathBuf,
    },
}

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    // Initialize logger from environment
    env_logger::init_from_env(env_logger::Env::new().default_filter_or("info"));
    let cli = Cli::parse();
    // Ensure data directory exists
    fs::create_dir_all("data").expect("Failed to create data directory");
    // Open database
    let db = Database::open("data/db").expect("Failed to open database");
    match cli.command {
        Some(Commands::Serve { host, port }) => {
            // Default to serve if no subcommand given
            let settings = db.load_settings().unwrap_or_default();
            let state = AppState {
                db: Arc::new(db),
                settings,
            };
            let bind_address = format!("{}:{}", host, port);
            log::info!("Starting server on {}", bind_address);
            HttpServer::new(move || {
                App::new()
                    .app_data(web::Data::new(state.clone()))
                    .wrap(Logger::default())
                    .wrap(
                        Cors::default()
                            .allow_any_origin()
                            .allow_any_method()
                            .allow_any_header()
                            .max_age(3600),
                    )
                    .configure(routes::configure)
            })
            .bind(bind_address)?
            .run()
            .await
        }
        None => {
            // Default values
            let host = "127.0.0.1";
            let port = 8080;
            let settings = db.load_settings().unwrap_or_default();
            let state = AppState {
                db: Arc::new(db),
                settings,
            };
            let bind_address = format!("{}:{}", host, port);
            log::info!("Starting server on {}", bind_address);
            HttpServer::new(move || {
                App::new()
                    .app_data(web::Data::new(state.clone()))
                    .wrap(Logger::default())
                    .wrap(
                        Cors::default()
                            .allow_any_origin()
                            .allow_any_method()
                            .allow_any_header()
                            .max_age(3600),
                    )
                    .configure(routes::configure)
            })
            .bind(bind_address)?
            .run()
            .await
        }

        Some(Commands::ListRoutes) => {
            // Hard-coded list of routes for CLI display.  Keep this in
            // sync with `routes.rs` when adding or removing routes.
            let routes = vec![
                "/health",
                "/login",
                "/profiles (GET, POST)",
                "/profiles/{id} (GET, PUT, DELETE)",
                "/clients (GET, POST)",
                "/clients/{id} (GET, PUT, DELETE)",
                "/quotes (GET, POST)",
                "/quotes/{id} (GET, PUT, DELETE)",
                "/quotes/{id}/approve (POST)",
                "/invoices (GET)",
                "/invoices/{id} (GET)",
                "/invoices/{id}/pay (POST)",
                "/invoices/{id}/pdf (GET)",
                "/invoice/{slug} (GET) – public",
                "/static/* – static files",
            ];
            println!("Available routes:");
            for r in routes {
                println!("{}", r);
            }
            Ok(())
        }
        Some(Commands::Export { file }) => {
            let json = db.export_json().map_err(|e| {
                println!("Error exporting database: {}", e);
                std::io::Error::new(std::io::ErrorKind::Other, "export failed")
            })?;
            let mut f = std::fs::File::create(&file)?;
            f.write_all(json.as_bytes())?;
            println!("Exported database to {}", file.display());
            Ok(())
        }
        Some(Commands::Import { file }) => {
            let mut f = std::fs::File::open(&file)?;
            let mut contents = String::new();
            f.read_to_string(&mut contents)?;
            db.import_json(&contents).map_err(|e| {
                println!("Error importing database: {}", e);
                std::io::Error::new(std::io::ErrorKind::Other, "import failed")
            })?;
            println!("Imported database from {}", file.display());
            Ok(())
        }
    }
}
