use anyhow::{Context, Result};
use axum::Router;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use opendepot_spec::validate_safe_relative_path;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::fs;
use tokio::net::TcpListener;

#[derive(Clone)]
struct MirrorState {
    root: Arc<PathBuf>,
}

pub async fn run_mirror_server(source_dir: PathBuf, bind: &str, port: u16) -> Result<()> {
    let canonical_root = std::fs::canonicalize(&source_dir)
        .with_context(|| format!("source directory not found: {}", source_dir.display()))?;
    let state = MirrorState {
        root: Arc::new(canonical_root),
    };

    let app = Router::new()
        .route("/", get(handle_root))
        .route("/{*path}", get(handle_file))
        .with_state(state);

    let addr: SocketAddr = format!("{bind}:{port}")
        .parse()
        .with_context(|| format!("invalid bind address {bind}:{port}"))?;
    let listener = TcpListener::bind(addr)
        .await
        .with_context(|| format!("failed to bind {addr}"))?;

    println!("serving {} on http://{}", source_dir.display(), addr);
    axum::serve(listener, app).await?;
    Ok(())
}

async fn handle_root(State(state): State<MirrorState>) -> Response {
    let payload = serde_json::json!({
        "service": "opendepot-mirror",
        "source_dir": state.root.display().to_string(),
        "endpoints": [
            "/source.json",
            "/revocations.json",
            "/catalog.json",
            "/catalog.json.zst",
            "/manifests/<game_id>/<version>.json",
            "/torrents/<file>.torrent"
        ]
    });
    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        )],
        payload.to_string(),
    )
        .into_response()
}

async fn handle_file(State(state): State<MirrorState>, AxumPath(rel): AxumPath<String>) -> Response {
    let trimmed = rel.trim_start_matches('/');
    if validate_safe_relative_path(trimmed).is_err() {
        return (StatusCode::BAD_REQUEST, "unsafe path").into_response();
    }

    let full_path = state.root.join(trimmed);
    let canonical_file = match tokio::fs::canonicalize(&full_path).await {
        Ok(p) => p,
        Err(_) => return (StatusCode::NOT_FOUND, "not found").into_response(),
    };

    if !canonical_file.starts_with(state.root.as_ref()) {
        return (StatusCode::FORBIDDEN, "forbidden").into_response();
    }

    match fs::read(&canonical_file).await {
        Ok(bytes) => {
            let content_type = guess_content_type(trimmed);
            (
                StatusCode::OK,
                [(header::CONTENT_TYPE, HeaderValue::from_static(content_type))],
                bytes,
            )
                .into_response()
        }
        Err(_) => (StatusCode::NOT_FOUND, "not found").into_response(),
    }
}

fn guess_content_type(path: &str) -> &'static str {
    if path.ends_with(".json") {
        "application/json"
    } else if path.ends_with(".zst") {
        "application/zstd"
    } else if path.ends_with(".torrent") {
        "application/x-bittorrent"
    } else if path.ends_with(".txt") || path.ends_with(".md") {
        "text/plain; charset=utf-8"
    } else {
        "application/octet-stream"
    }
}
