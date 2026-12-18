use std::net::Ipv4Addr;

use axum::Router;
use axum::extract::State as AxumState;
use axum::http::StatusCode;
use axum::response::Json;
use axum::routing::{get, post};
use serde::Deserialize;
use serde_json::{Value, json};
use tauri::{AppHandle, Manager};
use tokio::net::TcpListener;
use tracing::{error, info};

use crate::commands;
use crate::commands_artwork;
use crate::models::AddLocalGameRequest;
use crate::state::AppState;

const DEV_CONTROL_PORT: u16 = 19421;

#[derive(Debug, Deserialize)]
struct ScanFolderBody {
    folder_path: String,
}

#[derive(Debug, Deserialize)]
struct AddSourceHttpsBody {
    url: String,
}

#[derive(Debug, Deserialize)]
struct AddSourceIrohBody {
    code: String,
}

#[derive(Debug, Deserialize)]
struct InstallGameBody {
    source_id: String,
    game_id: String,
    #[serde(default)]
    target_folder_id: Option<String>,
}

pub fn spawn_if_enabled(app: AppHandle) {
    if std::env::var("OPENDEPOT_DEV_CONTROL").as_deref() != Ok("1") {
        return;
    }

    let port = std::env::var("OPENDEPOT_DEV_CONTROL_PORT")
        .ok()
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(DEV_CONTROL_PORT);

    tauri::async_runtime::spawn(async move {
        let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
            Ok(l) => l,
            Err(err) => {
                error!(error = %err, port, "failed to bind dev control API");
                return;
            }
        };

        let router = Router::new()
            .route("/health", get(health_handler))
            .route("/share-info", get(share_info_handler))
            .route("/sources", get(sources_handler))
            .route("/library", get(library_handler))
            .route("/downloads", get(downloads_handler))
            .route("/scan-folder", post(scan_folder_handler))
            .route("/add-local-game", post(add_local_game_handler))
            .route("/add-source-https", post(add_source_https_handler))
            .route("/add-source-iroh", post(add_source_iroh_handler))
            .route("/install-game", post(install_game_handler))
            .with_state(app);

        info!(port, "dev control API listening on 127.0.0.1");
        if let Err(err) = axum::serve(listener, router).await {
            error!(error = %err, "dev control API exited");
        }
    });
}

fn err_response(err: String) -> (StatusCode, Json<Value>) {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": err })))
}

async fn health_handler() -> Json<Value> {
    Json(json!({ "ok": true }))
}

async fn share_info_handler(
    AxumState(app): AxumState<AppHandle>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let info = commands_artwork::get_share_info(app.state::<AppState>())
        .await
        .map_err(err_response)?;
    Ok(Json(serde_json::to_value(info).unwrap_or_default()))
}

async fn sources_handler(
    AxumState(app): AxumState<AppHandle>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let sources = commands::list_sources(app.state::<AppState>())
        .await
        .map_err(err_response)?;
    Ok(Json(serde_json::to_value(sources).unwrap_or_default()))
}

async fn library_handler(
    AxumState(app): AxumState<AppHandle>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let games = commands::list_installed_games(app.state::<AppState>())
        .await
        .map_err(err_response)?;
    Ok(Json(serde_json::to_value(games).unwrap_or_default()))
}

async fn downloads_handler(
    AxumState(app): AxumState<AppHandle>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let dls = commands::list_downloads(app.state::<AppState>())
        .await
        .map_err(err_response)?;
    Ok(Json(serde_json::to_value(dls).unwrap_or_default()))
}

async fn scan_folder_handler(
    Json(body): Json<ScanFolderBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let result = commands_artwork::scan_game_folder(body.folder_path)
        .await
        .map_err(err_response)?;
    Ok(Json(serde_json::to_value(result).unwrap_or_default()))
}

async fn add_local_game_handler(
    AxumState(app): AxumState<AppHandle>,
    Json(body): Json<AddLocalGameRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let entry = commands_artwork::add_local_game(app.clone(), app.state::<AppState>(), body)
        .await
        .map_err(err_response)?;
    Ok(Json(serde_json::to_value(entry).unwrap_or_default()))
}

async fn add_source_https_handler(
    AxumState(app): AxumState<AppHandle>,
    Json(body): Json<AddSourceHttpsBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let src = commands::add_source_https(app.clone(), app.state::<AppState>(), body.url)
        .await
        .map_err(err_response)?;
    Ok(Json(serde_json::to_value(src).unwrap_or_default()))
}

async fn add_source_iroh_handler(
    AxumState(app): AxumState<AppHandle>,
    Json(body): Json<AddSourceIrohBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let src = commands::add_source_iroh(app.clone(), app.state::<AppState>(), body.code)
        .await
        .map_err(err_response)?;
    Ok(Json(serde_json::to_value(src).unwrap_or_default()))
}

async fn install_game_handler(
    AxumState(app): AxumState<AppHandle>,
    Json(body): Json<InstallGameBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let dl = commands::install_game(
        app.clone(),
        app.state::<AppState>(),
        body.source_id,
        body.game_id,
        body.target_folder_id,
    )
    .await
    .map_err(err_response)?;
    Ok(Json(serde_json::to_value(dl).unwrap_or_default()))
}
