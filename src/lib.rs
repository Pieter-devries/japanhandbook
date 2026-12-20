pub mod areas;
pub mod citations;
pub mod client;
pub mod config;
pub mod content;
pub mod crypto;
pub mod db;
pub mod error;
pub mod http_client;
pub mod http_server;
pub mod i18n;
pub mod logger;
pub mod models;
pub mod my_number_guard;
pub mod packets;
pub mod rate_limit;
pub mod rules;
pub mod seeds;
pub mod services;
pub mod telemetry;
pub mod web_ui;
pub mod web_ui_extras;
pub mod web_ui_ops;
pub mod web_ui_visuals;
pub mod wire_opt;

use std::sync::Arc;

use config::Config;
use db::Db;
use error::ApiResult;
use http_server::{start_server, AppState, RunningServer};
use logger::Logger;

pub fn build_app_state(config: Config, logger: Logger) -> ApiResult<Arc<AppState>> {
    let db = Db::open(&config.db_path())?;
    db.migrate()?;
    if config.seed {
        let all_guides = seeds::all_kanto_guides();
        let _ = db.seed_guides(&all_guides)?;
    }
    Ok(Arc::new(AppState::new(config, db, logger)))
}

pub fn boot_server(config: Config, logger: Logger) -> Result<RunningServer, String> {
    let state = build_app_state(config, logger).map_err(|e| e.to_string())?;
    start_server(state)
}
