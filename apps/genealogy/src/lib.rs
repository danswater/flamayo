//! Genealogy web app: Person CRUD over SQLite.

pub mod error;
pub mod person;
pub mod routes;

use std::str::FromStr;

use axum::Router;
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

/// Open (creating if needed) the database at `url` and apply migrations.
pub async fn connect(url: &str) -> anyhow::Result<SqlitePool> {
    let options = SqliteConnectOptions::from_str(url)?;
    let pool = SqlitePoolOptions::new().connect_with(options).await?;
    sqlx::migrate!().run(&pool).await?;
    Ok(pool)
}

/// Build the application router.
pub fn app(pool: SqlitePool) -> Router {
    routes::router(pool)
}
