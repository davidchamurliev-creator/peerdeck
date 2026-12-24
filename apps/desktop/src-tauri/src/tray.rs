use std::collections::HashMap;
use std::sync::atomic::Ordering;

use opendepot_spec::RevocationList;
use opendepot_store::Store;
use tauri::menu::{Menu, MenuBuilder, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::window::Color;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tracing::{error, info, warn};

use crate::models::TrayLaunchGameEvent;
use crate::state::{
    AppState, emit_if_window_exists, find_revocation_reason, is_external_like_source_id,
};

const TRAY_ID: &str = "peerdeck-tray";
const MENU_OPEN: &str = "open";
const MENU_SYNC: &str = "sync";
const MENU_QUIT: &str = "quit";
const MENU_LAUNCH_PREFIX: &str = "launch::";
const MAX_TRAY_RECENT_GAMES: usize = 5;
const MAX_TRAY_TITLE_CHARS: usize = 56;

#[derive(Debug, Clone, PartialEq, Eq)]
struct TrayRecentGame {
    source_id: String,
    game_id: String,
    title: String,
}

fn sanitize_tray_title(raw: &str, fallback_game_id: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let base = if cleaned.is_empty() {
        fallback_game_id.trim().to_string()
    } else {
        cleaned
    };
    let char_count = base.chars().count();
    if char_count <= MAX_TRAY_TITLE_CHARS {
        base
    } else {
        let prefix: String = base.chars().take(MAX_TRAY_TITLE_CHARS - 3).collect();
        format!("{prefix}...")
    }
}

fn select_top_recent_games(store: &Store) -> Vec<TrayRecentGame> {
    let records = store.list_installed_games().unwrap_or_default();
    let mut revocation_cache: HashMap<String, Option<RevocationList>> = HashMap::new();
    let mut candidates = Vec::new();

    for rec in records {
        if !is_external_like_source_id(&rec.source_id) {
            let rev = revocation_cache
                .entry(rec.source_id.clone())
                .or_insert_with(|| store.get_revocations(&rec.source_id).ok().flatten());
            if find_revocation_reason(rev.as_ref(), &rec.game_id, &rec.version, &rec.platform)
                .is_some()
            {
                continue;
            }
        }
        candidates.push(rec);
    }

    candidates.sort_by(|a, b| {
        b.last_played_at
            .cmp(&a.last_played_at)
            .then_with(|| b.playtime_seconds.cmp(&a.playtime_seconds))
            .then_with(|| {
                a.title
                    .to_ascii_lowercase()
                    .cmp(&b.title.to_ascii_lowercase())
            })
            .then_with(|| a.game_id.cmp(&b.game_id))
    });

    candidates
        .into_iter()
        .take(MAX_TRAY_RECENT_GAMES)
        .map(|rec| TrayRecentGame {
            source_id: rec.source_id,
            title: sanitize_tray_title(&rec.title, &rec.game_id),
            game_id: rec.game_id,
        })
        .collect()
}

fn build_tray_menu(
    app: &AppHandle,
    recent: &[TrayRecentGame],
) -> tauri::Result<Menu<tauri::Wry>> {
    let open_item = MenuItem::with_id(app, MENU_OPEN, "Open Peerdeck", true, None::<&str>)?;
    let sync_item = MenuItem::with_id(app, MENU_SYNC, "Sync All Sources", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, MENU_QUIT, "Quit Peerdeck", true, None::<&str>)?;

    let mut builder = MenuBuilder::new(app).item(&open_item).separator();

    if !recent.is_empty() {
        for (idx, entry) in recent.iter().enumerate() {
            let item_id = format!("{MENU_LAUNCH_PREFIX}{idx}");
            let label = format!("Launch: {}", entry.title);
            let launch_item = MenuItem::with_id(app, item_id, label, true, None::<&str>)?;
            builder = builder.item(&launch_item);
        }
        builder = builder.separator();
    }

    builder.item(&sync_item).item(&quit_item).build()
}

pub fn refresh_tray_recent_games(app: &AppHandle) {
    let state = app.state::<AppState>();
    let recent = select_top_recent_games(&state.store);
    if let Ok(mut guard) = state.tray_recent_games.lock() {
        *guard = recent
            .iter()
            .map(|entry| (entry.source_id.clone(), entry.game_id.clone()))
            .collect();
    }
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    match build_tray_menu(app, &recent) {
        Ok(menu) => {
            if let Err(err) = tray.set_menu(Some(menu)) {
                warn!(error = %err, "failed to update tray menu with recent games");
            }
        }
        Err(err) => {
            warn!(error = %err, "failed to build tray menu with recent games");
        }
    }
}

pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let state = app.state::<AppState>();
    let recent = select_top_recent_games(&state.store);
    if let Ok(mut guard) = state.tray_recent_games.lock() {
        *guard = recent
            .iter()
            .map(|entry| (entry.source_id.clone(), entry.game_id.clone()))
            .collect();
    }
    let menu = build_tray_menu(app, &recent)?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .tooltip("Peerdeck")
        .show_menu_on_left_click(false)
        .on_menu_event(|app_handle, event| match event.id.as_ref() {
            MENU_OPEN => {
                open_or_focus_main_window(app_handle);
            }
            MENU_SYNC => {
                let handle = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    let state = handle.state::<AppState>();
                    match state.sync_all_stored_sources().await {
                        Ok(results) => {
                            info!(count = results.len(), "tray sync completed");
                            if let Ok(views) = state.build_source_views() {
                                emit_if_window_exists(&handle, "sources-updated", views);
                            }
                        }
                        Err(err) => {
                            error!(error = %err, "tray sync failed");
                        }
                    }
                });
            }
            MENU_QUIT => {
                let state = app_handle.state::<AppState>();
                state.allow_exit.store(true, Ordering::SeqCst);
                app_handle.exit(0);
            }
            id if id.starts_with(MENU_LAUNCH_PREFIX) => {
                if let Some(idx_str) = id.strip_prefix(MENU_LAUNCH_PREFIX)
                    && let Ok(idx) = idx_str.parse::<usize>()
                {
                    let target = {
                        let state = app_handle.state::<AppState>();
                        state
                            .tray_recent_games
                            .lock()
                            .ok()
                            .and_then(|list| list.get(idx).cloned())
                    };
                    if let Some((source_id, game_id)) = target {
                        open_or_focus_main_window(app_handle);
                        emit_if_window_exists(
                            app_handle,
                            "tray-launch-game",
                            TrayLaunchGameEvent { source_id, game_id },
                        );
                    }
                }
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                open_or_focus_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    let _tray = builder.build(app)?;
    state.tray_active.store(true, Ordering::SeqCst);
    Ok(())
}

pub fn configure_main_window_chrome(main_win: &WebviewWindow) {
    let _ = main_win;
    #[cfg(not(target_os = "macos"))]
    {
        let _ = main_win.set_decorations(false);
    }
    #[cfg(target_os = "windows")]
    {
        let _ = main_win.set_shadow(true);
    }
}

pub fn open_or_focus_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        configure_main_window_chrome(&window);
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }

    let mut builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("Peerdeck")
        .inner_size(1280.0, 820.0)
        .min_inner_size(960.0, 640.0)
        .resizable(true)
        .background_color(Color(0x0a, 0x0b, 0x0e, 0xff));

    #[cfg(target_os = "macos")]
    {
        builder = builder
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true);
    }
    #[cfg(not(target_os = "macos"))]
    {
        builder = builder.decorations(false);
    }
    #[cfg(target_os = "windows")]
    {
        builder = builder.shadow(true);
    }

    match builder.build() {
        Ok(window) => {
            configure_main_window_chrome(&window);
            let _ = window.set_focus();
        }
        Err(err) => {
            error!(error = %err, "failed to recreate main window");
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, Utc};
    use opendepot_spec::{RevocationList, RevocationPayload, RevokedRelease, SCHEMA_VERSION};
    use opendepot_store::{InstalledGameRecord, Store};

    use super::select_top_recent_games;

    fn make_installed(
        source_id: &str,
        game_id: &str,
        title: &str,
        playtime_seconds: u64,
        last_played_at: Option<chrono::DateTime<Utc>>,
    ) -> InstalledGameRecord {
        InstalledGameRecord {
            source_id: source_id.to_string(),
            game_id: game_id.to_string(),
            version: "1.0.0".to_string(),
            platform: "linux-x64".to_string(),
            title: title.to_string(),
            install_path: format!("/games/{game_id}"),
            size_bytes: 1024,
            playtime_seconds,
            last_played_at,
            installed_at: Utc::now(),
        }
    }

    #[test]
    fn tray_recent_games_sorts_most_recent_skips_revoked_and_caps_at_five() {
        let store = Store::open_in_memory().unwrap();
        let now = Utc::now();

        let games = vec![
            make_installed(
                "src-main",
                "revoked-newest",
                "Revoked Game",
                99_999,
                Some(now),
            ),
            make_installed(
                "src-main",
                "game-1",
                "Alpha Recent",
                120,
                Some(now - Duration::minutes(10)),
            ),
            make_installed(
                "src-main",
                "game-2",
                "Beta Second",
                500,
                Some(now - Duration::hours(1)),
            ),
            make_installed(
                "src-main",
                "game-3",
                "Gamma Third",
                300,
                Some(now - Duration::hours(2)),
            ),
            make_installed(
                "src-main",
                "game-4",
                "Delta Unplayed High",
                4_000,
                None,
            ),
            make_installed(
                "src-main",
                "game-5",
                "Epsilon Unplayed Mid",
                2_000,
                None,
            ),
            make_installed(
                "src-main",
                "game-6",
                "Zeta Unplayed Low",
                100,
                None,
            ),
        ];

        for g in &games {
            store.upsert_installed_game(g).unwrap();
        }

        let rev = RevocationList {
            payload: RevocationPayload {
                schema_version: SCHEMA_VERSION,
                source_id: "src-main".to_string(),
                seq: 1,
                expires_at: now + Duration::days(30),
                revoked_releases: vec![RevokedRelease {
                    game_id: "revoked-newest".to_string(),
                    version: "1.0.0".to_string(),
                    platform: "linux-x64".to_string(),
                    reason: "compromised build".to_string(),
                    revoked_at: now,
                }],
                revoked_keys: Vec::new(),
            },
            signatures: Vec::new(),
        };
        store.save_revocations("src-main", &rev).unwrap();

        let top = select_top_recent_games(&store);
        assert_eq!(top.len(), 5);
        let ids: Vec<&str> = top.iter().map(|e| e.game_id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["game-1", "game-2", "game-3", "game-4", "game-5"]
        );
        assert!(!ids.contains(&"revoked-newest"));
        assert!(!ids.contains(&"game-6"));
    }
}
