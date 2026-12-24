use std::collections::HashSet;
use std::path::PathBuf;

use chrono::Utc;
use opendepot_p2p::ContentEngine;
use opendepot_store::{DownloadRecord, GamePropertiesRecord, InstalledGameRecord};
use tauri::{AppHandle, State};
use tracing::warn;

use crate::local_host::{LocalGameMetadataPatch, scan_game_folder_blocking};
use crate::metadata::{
    download_and_cache_artwork, import_custom_artwork, scan_root_games_folder_blocking,
    search_artwork_candidates,
};
use crate::models::{
    AddLocalGameRequest, ArtworkCandidateView, ArtworkUrlsResult, BulkScanGameCandidate,
    BulkScanResult, CatalogEntryView, FolderScanResult, InstalledGameView, ShareInfo,
    UpdateLocalGameRequest,
};
use crate::state::{
    AppState, TrackedDownload, catalog_entry_to_view, emit_if_window_exists, expand_tilde_path,
};

#[tauri::command]
pub async fn pick_folder() -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let output = tokio::process::Command::new("osascript")
            .args([
                "-e",
                "POSIX path of (choose folder with prompt \"Select game folder\")",
            ])
            .output()
            .await
            .map_err(|e| format!("failed to open macOS folder picker: {e}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        let cleaned = if raw.len() > 1 {
            raw.trim_end_matches('/').to_string()
        } else {
            raw
        };
        Ok(Some(cleaned))
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const SCRIPT: &str = concat!(
            "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; ",
            "$picked = $null; ",
            "try { ",
            "$cs = 'using System; using System.Runtime.InteropServices; ",
            "[ComImport, Guid(\"DC1C5A9C-E88A-4dde-A5A1-60F82A20AEF7\")] internal class WinFolderDialogCom {} ",
            "[ComImport, Guid(\"43826D1E-E718-42EE-BC55-A1E261C37BFE\"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)] ",
            "internal interface WinShellItemCom { ",
            "void BindToHandler(IntPtr ctx, ref Guid bhid, ref Guid riid, out IntPtr outObj); ",
            "void GetParent(out WinShellItemCom parentItem); ",
            "void GetDisplayName(uint nameKind, [MarshalAs(UnmanagedType.LPWStr)] out string outName); ",
            "void GetAttributes(uint mask, out uint outAttribs); ",
            "void Compare(WinShellItemCom other, uint hint, out int order); ",
            "} ",
            "[ComImport, Guid(\"d57c7288-d4ad-4768-be02-9d969532d960\"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)] ",
            "internal interface WinFileOpenDialogCom { ",
            "[PreserveSig] int Show(IntPtr ownerHwnd); ",
            "void SetFileTypes(uint count, IntPtr specs); ",
            "void SetFileTypeIndex(uint index); ",
            "void GetFileTypeIndex(out uint index); ",
            "void Advise(IntPtr eventsPtr, out uint cookie); ",
            "void Unadvise(uint cookie); ",
            "void SetOptions(uint flags); ",
            "void GetOptions(out uint flags); ",
            "void SetDefaultFolder(WinShellItemCom item); ",
            "void SetFolder(WinShellItemCom item); ",
            "void GetFolder(out WinShellItemCom item); ",
            "void GetCurrentSelection(out WinShellItemCom item); ",
            "void SetFileName([MarshalAs(UnmanagedType.LPWStr)] string name); ",
            "void GetFileName([MarshalAs(UnmanagedType.LPWStr)] out string name); ",
            "void SetTitle([MarshalAs(UnmanagedType.LPWStr)] string title); ",
            "void SetOkButtonLabel([MarshalAs(UnmanagedType.LPWStr)] string label); ",
            "void SetFileNameLabel([MarshalAs(UnmanagedType.LPWStr)] string label); ",
            "void GetResult(out WinShellItemCom item); ",
            "void AddPlace(WinShellItemCom item, int placement); ",
            "void SetDefaultExtension([MarshalAs(UnmanagedType.LPWStr)] string ext); ",
            "void Close(int hr); ",
            "void SetClientGuid(ref Guid guid); ",
            "void ClearClientData(); ",
            "void SetFilter(IntPtr filter); ",
            "void GetResults(out IntPtr arrayPtr); ",
            "void GetSelectedItems(out IntPtr arrayPtr); ",
            "} ",
            "public static class PeerdeckFolderChooser { ",
            "public static string Run() { ",
            "WinFileOpenDialogCom dlg = (WinFileOpenDialogCom)new WinFolderDialogCom(); ",
            "try { ",
            "uint opts; dlg.GetOptions(out opts); ",
            "dlg.SetOptions(opts | 0x20u | 0x40u); ",
            "dlg.SetTitle(\"Choose folder\"); ",
            "if (dlg.Show(IntPtr.Zero) == 0) { ",
            "WinShellItemCom res; dlg.GetResult(out res); ",
            "try { string p; res.GetDisplayName(0x80058000u, out p); return p ?? \"\"; } ",
            "finally { Marshal.ReleaseComObject(res); } ",
            "} ",
            "return \"\"; ",
            "} finally { Marshal.ReleaseComObject(dlg); } ",
            "} }'; ",
            "Add-Type -TypeDefinition $cs -ErrorAction Stop; ",
            "$picked = [PeerdeckFolderChooser]::Run(); ",
            "} catch { ",
            "Add-Type -AssemblyName System.Windows.Forms; ",
            "[System.Windows.Forms.Application]::EnableVisualStyles(); ",
            "$f = New-Object System.Windows.Forms.FolderBrowserDialog; ",
            "$f.Description = 'Choose folder'; ",
            "if ($f.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { $picked = $f.SelectedPath; } ",
            "} ",
            "if ($picked) { Write-Output $picked }"
        );
        let output = tokio::task::spawn_blocking(move || {
            std::process::Command::new("powershell")
                .creation_flags(CREATE_NO_WINDOW)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-STA",
                    "-Command",
                    SCRIPT,
                ])
                .output()
        })
        .await
        .map_err(|e| format!("failed to join Windows folder picker task: {e}"))?
        .map_err(|e| format!("failed to open Windows folder picker: {e}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(raw))
    }

    #[cfg(target_os = "linux")]
    {
        let output = tokio::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--directory",
                "--title=Select game folder",
            ])
            .output()
            .await
            .map_err(|e| format!("failed to open Linux folder picker: {e}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(raw))
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        Ok(None)
    }
}

#[tauri::command]
pub async fn pick_image_file() -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let output = tokio::process::Command::new("osascript")
            .args([
                "-e",
                "POSIX path of (choose file with prompt \"Select image\" of type {\"public.png\", \"public.jpeg\", \"org.webmproject.webp\"})",
            ])
            .output()
            .await
            .map_err(|e| format!("failed to open macOS image picker: {e}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(raw))
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const SCRIPT: &str = concat!(
            "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; ",
            "Add-Type -AssemblyName System.Windows.Forms; ",
            "[System.Windows.Forms.Application]::EnableVisualStyles(); ",
            "$d = New-Object System.Windows.Forms.OpenFileDialog; ",
            "$d.AutoUpgradeEnabled = $true; ",
            "$d.Filter = 'Images (*.png;*.jpg;*.jpeg;*.webp)|*.png;*.jpg;*.jpeg;*.webp'; ",
            "$d.Title = 'Select image'; ",
            "if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { Write-Output $d.FileName }"
        );
        let output = tokio::task::spawn_blocking(move || {
            std::process::Command::new("powershell")
                .creation_flags(CREATE_NO_WINDOW)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-STA",
                    "-Command",
                    SCRIPT,
                ])
                .output()
        })
        .await
        .map_err(|e| format!("failed to join Windows image picker task: {e}"))?
        .map_err(|e| format!("failed to open Windows image picker: {e}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(raw))
    }

    #[cfg(target_os = "linux")]
    {
        let output = tokio::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--title=Select image",
                "--file-filter=Images | *.png *.jpg *.jpeg *.webp",
            ])
            .output()
            .await
            .map_err(|e| format!("failed to open Linux image picker: {e}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(raw))
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        Ok(None)
    }
}

#[tauri::command]
pub async fn pick_json_file() -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let output = tokio::process::Command::new("osascript")
            .args([
                "-e",
                "POSIX path of (choose file with prompt \"Select JSON catalog\" of type {\"public.json\", \"public.plain-text\"})",
            ])
            .output()
            .await
            .map_err(|e| format!("failed to open macOS JSON file picker: {e}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(raw))
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const SCRIPT: &str = concat!(
            "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; ",
            "Add-Type -AssemblyName System.Windows.Forms; ",
            "[System.Windows.Forms.Application]::EnableVisualStyles(); ",
            "$d = New-Object System.Windows.Forms.OpenFileDialog; ",
            "$d.AutoUpgradeEnabled = $true; ",
            "$d.Filter = 'JSON catalogs (*.json)|*.json|All files (*.*)|*.*'; ",
            "$d.Title = 'Select JSON catalog'; ",
            "if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { Write-Output $d.FileName }"
        );
        let output = tokio::task::spawn_blocking(move || {
            std::process::Command::new("powershell")
                .creation_flags(CREATE_NO_WINDOW)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-STA",
                    "-Command",
                    SCRIPT,
                ])
                .output()
        })
        .await
        .map_err(|e| format!("failed to join Windows JSON file picker task: {e}"))?
        .map_err(|e| format!("failed to open Windows JSON file picker: {e}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(raw))
    }

    #[cfg(target_os = "linux")]
    {
        let zenity_res = tokio::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--title=Select JSON catalog",
                "--file-filter=JSON catalogs | *.json",
                "--file-filter=All files | *",
            ])
            .output()
            .await;

        let output = match zenity_res {
            Ok(out) => out,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                tokio::process::Command::new("kdialog")
                    .args([
                        "--getopenfilename",
                        ".",
                        "*.json|JSON catalogs (*.json)",
                        "--title",
                        "Select JSON catalog",
                    ])
                    .output()
                    .await
                    .map_err(|e| format!("failed to open Linux JSON file picker: {e}"))?
            }
            Err(err) => {
                return Err(format!("failed to open Linux JSON file picker: {err}"));
            }
        };
        if !output.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(raw))
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        Ok(None)
    }
}

#[tauri::command]
pub async fn scan_game_folder(folder_path: String) -> Result<FolderScanResult, String> {
    let trimmed = folder_path.trim().to_string();
    if trimmed.is_empty() {
        return Err("folder path cannot be empty".to_string());
    }
    let path = expand_tilde_path(&trimmed);
    tokio::task::spawn_blocking(move || scan_game_folder_blocking(&path))
        .await
        .map_err(|e| format!("folder scan task failed: {e}"))?
}

#[tauri::command]
pub async fn scan_games_root(
    state: State<'_, AppState>,
    root_path: String,
) -> Result<BulkScanResult, String> {
    let trimmed = root_path.trim().to_string();
    if trimmed.is_empty() {
        return Err("root folder path cannot be empty".to_string());
    }
    let expanded = expand_tilde_path(&trimmed);
    let existing_folders: Vec<String> = state
        .local_host
        .load_local_games()
        .unwrap_or_default()
        .into_iter()
        .map(|g| g.folder_path)
        .collect();

    let scan_root = expanded.clone();
    let items = tokio::task::spawn_blocking(move || {
        scan_root_games_folder_blocking(&scan_root, &existing_folders)
    })
    .await
    .map_err(|e| format!("bulk scan task failed: {e}"))??;

    let games = items
        .into_iter()
        .filter(|item| !item.already_shared)
        .map(|item| BulkScanGameCandidate {
            folder_path: item.folder_path,
            suggested_title: item.suggested_title,
            suggested_game_id: item.suggested_game_id,
            platform: item.platform,
            total_size_bytes: item.total_size_bytes,
            file_count: item.file_count,
            executables: item.executables,
        })
        .collect();

    Ok(BulkScanResult {
        root_path: expanded.to_string_lossy().to_string(),
        games,
    })
}

#[tauri::command]
pub async fn add_local_game(
    app: AppHandle,
    state: State<'_, AppState>,
    request: AddLocalGameRequest,
) -> Result<CatalogEntryView, String> {
    let expanded_folder = expand_tilde_path(request.folder_path.trim());
    let normalized_request = AddLocalGameRequest {
        folder_path: expanded_folder.to_string_lossy().to_string(),
        ..request
    };

    let iroh_node = match state.ensure_iroh_node().await {
        Ok(node) => Some(node),
        Err(err) => {
            warn!(error = %err, "iroh node unavailable while adding local game");
            None
        }
    };

    let mut resolved_cover = normalized_request.cover_url.clone();
    let mut resolved_hero = normalized_request.hero_url.clone();
    let slug_id = crate::local_host::slugify_game_id(
        if normalized_request.game_id.trim().is_empty() {
            normalized_request.title.trim()
        } else {
            normalized_request.game_id.trim()
        },
    );

    if normalized_request.auto_fetch_artwork.unwrap_or(true) {
        let steam_app_id = normalized_request.steam_app_id.filter(|&id| id > 0);
        if (resolved_cover.is_none() || resolved_hero.is_none())
            && let Some(app_id) = steam_app_id
        {
            let library_folders = state.store.list_library_folders().unwrap_or_default();
            let source_dir = state.local_host.source_dir().to_path_buf();
            let slug_for_local = slug_id.clone();
            let need_cover = resolved_cover.is_none();
            let need_hero = resolved_hero.is_none();

            if let Ok((local_cover_rel, local_hero_rel)) =
                tokio::task::spawn_blocking(move || {
                    let steam_roots =
                        crate::commands_storage::collect_steam_vdf_roots(&library_folders);
                    let (cover_path, hero_path) =
                        opendepot_runner::find_local_steam_artwork(&steam_roots, app_id);
                    let imported_cover = if need_cover {
                        cover_path.and_then(|path| {
                            let is_safe = std::fs::symlink_metadata(&path)
                                .map(|m| !m.file_type().is_symlink() && m.file_type().is_file())
                                .unwrap_or(false);
                            if !is_safe {
                                return None;
                            }
                            import_custom_artwork(&source_dir, &slug_for_local, "cover", &path)
                                .ok()
                        })
                    } else {
                        None
                    };
                    let imported_hero = if need_hero {
                        hero_path.and_then(|path| {
                            let is_safe = std::fs::symlink_metadata(&path)
                                .map(|m| !m.file_type().is_symlink() && m.file_type().is_file())
                                .unwrap_or(false);
                            if !is_safe {
                                return None;
                            }
                            import_custom_artwork(&source_dir, &slug_for_local, "hero", &path).ok()
                        })
                    } else {
                        None
                    };
                    (imported_cover, imported_hero)
                })
                .await
            {
                if resolved_cover.is_none() {
                    resolved_cover = local_cover_rel;
                }
                if resolved_hero.is_none() {
                    resolved_hero = local_hero_rel;
                }
            }
        }

        let needs_online_fetch =
            resolved_cover.is_none() || (steam_app_id.is_some() && resolved_hero.is_none());
        if needs_online_fetch {
            let sgdb_key = state.settings.read().await.steamgriddb_api_key.clone();
            if let Ok(candidates) =
                search_artwork_candidates(&normalized_request.title, sgdb_key.as_deref()).await
                && let Some(best) = candidates.first()
            {
                let cover_to_fetch = if resolved_cover.is_none() {
                    Some(best.cover_url.as_str())
                } else {
                    None
                };
                let hero_to_fetch = if resolved_hero.is_none() {
                    best.hero_url.as_deref()
                } else {
                    None
                };
                if let Ok(cached) = download_and_cache_artwork(
                    state.local_host.source_dir(),
                    &slug_id,
                    cover_to_fetch,
                    hero_to_fetch,
                )
                .await
                {
                    if resolved_cover.is_none() {
                        resolved_cover = cached
                            .cover_rel_path
                            .or_else(|| Some(best.cover_url.clone()));
                    }
                    if resolved_hero.is_none() {
                        resolved_hero = cached.hero_rel_path.or_else(|| best.hero_url.clone());
                    }
                } else {
                    if resolved_cover.is_none() {
                        resolved_cover = Some(best.cover_url.clone());
                    }
                    if resolved_hero.is_none() {
                        resolved_hero = best.hero_url.clone();
                    }
                }
            }
        }
    }

    let engine = state.ensure_engine().await?;
    let (bundle, shared_game, progress) = state
        .local_host
        .add_and_share_game(&engine, &normalized_request, resolved_cover, resolved_hero)
        .await?;

    if let Some(ref node) = iroh_node {
        node.set_catalog_source_dir(state.local_host.source_dir().to_path_buf())
            .await;
        node.register_shared_game(
            shared_game.game_id.clone(),
            shared_game.version.clone(),
            PathBuf::from(&shared_game.folder_path),
        )
        .await;
    }

    let source_doc = bundle.source.clone();
    let sync_result = state.verify_and_ingest_bundle(bundle, None)?;

    let existing_installed = state
        .store
        .get_installed_game(&sync_result.source_id, &shared_game.game_id)
        .ok()
        .flatten();
    let seeded_playtime = normalized_request.playtime_seconds.unwrap_or(0);
    let playtime_seconds = existing_installed
        .as_ref()
        .map(|rec| rec.playtime_seconds.max(seeded_playtime))
        .unwrap_or(seeded_playtime);
    let installed_record = InstalledGameRecord {
        source_id: sync_result.source_id.clone(),
        game_id: shared_game.game_id.clone(),
        version: shared_game.version.clone(),
        platform: shared_game.platform.clone(),
        title: shared_game.title.clone(),
        install_path: shared_game.folder_path.clone(),
        size_bytes: shared_game.total_size_bytes,
        playtime_seconds,
        last_played_at: existing_installed.and_then(|rec| rec.last_played_at),
        installed_at: Utc::now(),
    };
    state
        .store
        .upsert_installed_game(&installed_record)
        .map_err(|e| e.to_string())?;

    let download_id = format!("seed-{}-{}", shared_game.game_id, shared_game.version);
    let download_record = DownloadRecord {
        download_id: download_id.clone(),
        source_id: sync_result.source_id.clone(),
        game_id: shared_game.game_id.clone(),
        title: shared_game.title.clone(),
        version: shared_game.version.clone(),
        platform: shared_game.platform.clone(),
        infohash: progress.infohash,
        state: "seeding".to_string(),
        progress_percent: 100.0,
        downloaded_bytes: shared_game.total_size_bytes,
        total_bytes: shared_game.total_size_bytes,
        install_path: shared_game.folder_path.clone(),
        error_message: None,
        updated_at: Utc::now(),
    };
    state
        .store
        .upsert_download(&download_record)
        .map_err(|e| e.to_string())?;

    {
        let mut guard = state.downloads.write().await;
        guard.insert(
            download_id,
            TrackedDownload {
                record: download_record,
                download_speed_bps: progress.download_speed_bps,
                upload_speed_bps: progress.upload_speed_bps,
                peers: progress.peers,
                connection_type: Some("lan_direct".to_string()),
                target_folder_id: None,
                external_download_key: None,
                finalizing: false,
            },
        );
    }

    if let Ok(source_views) = state.build_source_views() {
        emit_if_window_exists(&app, "sources-updated", source_views);
    }
    if let Ok(installed_views) = state.build_installed_views() {
        emit_if_window_exists(&app, "library-updated", installed_views);
    }
    crate::tray::refresh_tray_recent_games(&app);
    let dl_views = state.build_download_views().await;
    emit_if_window_exists(&app, "downloads-updated", dl_views);

    if let Some(dht) = state.ensure_dht_client() {
        let peers_for_dht: Vec<String> = state
            .store
            .list_swarm_peers_for_source(&sync_result.source_id)
            .unwrap_or_default()
            .into_iter()
            .map(|p| p.peer_node_id)
            .collect();
        let source_dir = state.local_host.source_dir().to_path_buf();
        let keys_dir = state.local_host.keys_dir().to_path_buf();
        let self_iroh = state.local_host.iroh_node_id();
        drop(tokio::task::spawn_blocking(move || {
            let temp_host = crate::local_host::LocalHost::from_dirs(source_dir, keys_dir, self_iroh);
            let _ = temp_host.publish_dht_swarm_pointer(&dht, peers_for_dht);
        }));
    }

    let entries = state
        .store
        .search_catalog("", Some(&sync_result.source_id), None)
        .map_err(|e| e.to_string())?;
    let entry = entries
        .into_iter()
        .find(|item| item.entry.game_id == shared_game.game_id)
        .map(|item| item.entry)
        .ok_or_else(|| "added local game missing from catalog".to_string())?;
    let manifest = state
        .store
        .get_manifest(
            &sync_result.source_id,
            &entry.game_id,
            &entry.version,
            &entry.platform,
        )
        .map_err(|e| e.to_string())?;
    let mut installed_keys = HashSet::new();
    installed_keys.insert((sync_result.source_id.clone(), shared_game.game_id.clone()));

    Ok(catalog_entry_to_view(
        &state,
        &source_doc,
        &entry,
        manifest.as_ref(),
        None,
        &installed_keys,
    ))
}

#[tauri::command]
pub async fn unshare_local_game(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
) -> Result<(), String> {
    let mut local_source_id = state.local_host.read_existing_source_id();
    let (removed, maybe_bundle) = state.local_host.unshare_game(&game_id).await?;
    if let Some(shared) = removed {
        if let Some(node) = state.iroh.lock().await.clone() {
            node.unregister_shared_game(&shared.game_id, &shared.version)
                .await;
        }
        if let Some(engine) = state.engine.lock().await.clone() {
            let _ = engine.remove(&shared.infohash, false).await;
        }
        let seed_ids: Vec<String> = {
            let guard = state.downloads.read().await;
            guard
                .values()
                .filter(|d| d.record.game_id == shared.game_id && d.record.state == "seeding")
                .map(|d| d.record.download_id.clone())
                .collect()
        };
        if !seed_ids.is_empty() {
            let mut guard = state.downloads.write().await;
            for dl_id in seed_ids {
                guard.remove(&dl_id);
                let _ = state.store.remove_download(&dl_id);
            }
        }
    }

    if let Some(bundle) = maybe_bundle {
        if local_source_id.is_none() {
            local_source_id = Some(bundle.source.payload.source_id.clone());
        }
        if let Err(err) = state.verify_and_ingest_bundle(bundle, None) {
            warn!(game_id = %game_id, error = %err, "failed to ingest updated local catalog after unshare");
        }
    }

    if let Some(ref sid) = local_source_id {
        let _ = state.store.remove_installed_game(sid, &game_id);
    }

    if let Ok(views) = state.build_source_views() {
        emit_if_window_exists(&app, "sources-updated", views);
    }
    if let Ok(views) = state.build_installed_views() {
        emit_if_window_exists(&app, "library-updated", views);
    }
    let dl_views = state.build_download_views().await;
    emit_if_window_exists(&app, "downloads-updated", dl_views);

    if let Some(dht) = state.ensure_dht_client()
        && let Some(source_id) = state.local_host.read_existing_source_id()
    {
        let peers_for_dht: Vec<String> = state
            .store
            .list_swarm_peers_for_source(&source_id)
            .unwrap_or_default()
            .into_iter()
            .map(|p| p.peer_node_id)
            .collect();
        let source_dir = state.local_host.source_dir().to_path_buf();
        let keys_dir = state.local_host.keys_dir().to_path_buf();
        let self_iroh = state.local_host.iroh_node_id();
        drop(tokio::task::spawn_blocking(move || {
            let temp_host =
                crate::local_host::LocalHost::from_dirs(source_dir, keys_dir, self_iroh);
            let _ = temp_host.publish_dht_swarm_pointer(&dht, peers_for_dht);
        }));
    }
    Ok(())
}

#[tauri::command]
pub async fn update_local_game(
    app: AppHandle,
    state: State<'_, AppState>,
    request: UpdateLocalGameRequest,
) -> Result<CatalogEntryView, String> {
    let patch = LocalGameMetadataPatch {
        title: Some(request.title.clone()),
        version: Some(request.version.clone()),
        executable: Some(request.executable.clone()),
        genres: Some(request.genres.clone()),
        summary: Some(request.summary.clone()),
        cover_url: None,
        hero_url: None,
    };

    let updated = state
        .local_host
        .update_game_metadata(&request.game_id, patch)
        .await?
        .ok_or_else(|| format!("local shared game not found: {}", request.game_id))?;

    let (bundle, shared_game) = updated;
    let source_doc = bundle.source.clone();
    let sync = state.verify_and_ingest_bundle(bundle, None)?;

    if let Ok(Some(mut inst)) = state
        .store
        .get_installed_game(&sync.source_id, &shared_game.game_id)
    {
        inst.title = shared_game.title.clone();
        inst.version = shared_game.version.clone();
        let _ = state.store.upsert_installed_game(&inst);
    }

    if let Ok(views) = state.build_source_views() {
        emit_if_window_exists(&app, "sources-updated", views);
    }
    if let Ok(views) = state.build_installed_views() {
        emit_if_window_exists(&app, "library-updated", views);
    }

    let entry = state
        .store
        .search_catalog("", Some(&sync.source_id), None)
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|item| item.entry.game_id == shared_game.game_id)
        .map(|item| item.entry)
        .ok_or_else(|| "updated game missing from catalog".to_string())?;
    let manifest = state
        .store
        .get_manifest(
            &sync.source_id,
            &entry.game_id,
            &entry.version,
            &entry.platform,
        )
        .map_err(|e| e.to_string())?;
    let mut installed_keys = HashSet::new();
    installed_keys.insert((sync.source_id, shared_game.game_id));

    Ok(catalog_entry_to_view(
        &state,
        &source_doc,
        &entry,
        manifest.as_ref(),
        None,
        &installed_keys,
    ))
}

#[tauri::command]
pub async fn stop_seeding_local_game(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
) -> Result<(), String> {
    let maybe_updated = state.local_host.stop_seeding_local_game(&game_id)?;
    if let Some(shared) = maybe_updated {
        if let Some(node) = state.iroh.lock().await.clone() {
            node.unregister_shared_game(&shared.game_id, &shared.version)
                .await;
        }
        if let Some(engine) = state.engine.lock().await.clone() {
            let _ = engine.remove(&shared.infohash, false).await;
        }
        let seed_ids: Vec<String> = {
            let guard = state.downloads.read().await;
            guard
                .values()
                .filter(|d| d.record.game_id == shared.game_id && d.record.state == "seeding")
                .map(|d| d.record.download_id.clone())
                .collect()
        };
        if !seed_ids.is_empty() {
            let mut guard = state.downloads.write().await;
            for dl_id in seed_ids {
                guard.remove(&dl_id);
                let _ = state.store.remove_download(&dl_id);
            }
        }
    }

    let dl_views = state.build_download_views().await;
    emit_if_window_exists(&app, "downloads-updated", dl_views);

    if let Some(dht) = state.ensure_dht_client()
        && let Some(source_id) = state.local_host.read_existing_source_id()
    {
        let peers_for_dht: Vec<String> = state
            .store
            .list_swarm_peers_for_source(&source_id)
            .unwrap_or_default()
            .into_iter()
            .map(|p| p.peer_node_id)
            .collect();
        let source_dir = state.local_host.source_dir().to_path_buf();
        let keys_dir = state.local_host.keys_dir().to_path_buf();
        let self_iroh = state.local_host.iroh_node_id();
        drop(tokio::task::spawn_blocking(move || {
            let temp_host =
                crate::local_host::LocalHost::from_dirs(source_dir, keys_dir, self_iroh);
            let _ = temp_host.publish_dht_swarm_pointer(&dht, peers_for_dht);
        }));
    }
    Ok(())
}

fn enrich_share_info_with_swarm(state: &AppState, mut info: ShareInfo) -> ShareInfo {
    if let Some(origin) = state.local_host.iroh_node_id() {
        let root_pk = state.local_host.root_public_key_hex();
        let peers: Vec<String> = if info.source_id.is_empty() {
            Vec::new()
        } else {
            state
                .store
                .list_swarm_peers_for_source(&info.source_id)
                .unwrap_or_default()
                .into_iter()
                .map(|p| p.peer_node_id)
                .collect()
        };
        let sid = if info.source_id.is_empty() {
            None
        } else {
            Some(info.source_id.as_str())
        };
        info.swarm_share_code = opendepot_p2p::IrohNode::format_swarm_share_code(
            &origin,
            root_pk.as_deref(),
            &peers,
            sid,
        );
    }
    info
}

#[tauri::command]
pub async fn get_share_info(state: State<'_, AppState>) -> Result<ShareInfo, String> {
    let info = state.local_host.share_info();
    Ok(enrich_share_info_with_swarm(&state, info))
}

#[tauri::command]
pub async fn start_local_sharing(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ShareInfo, String> {
    let _ = state.ensure_iroh_node().await;
    let engine = state.ensure_engine().await?;
    let p2p_port = engine.listen_port().unwrap_or(0);
    let _ = state.local_host.ensure_source_ready(p2p_port).await?;
    let _ = state.resume_local_sharing(&app).await;
    let info = state.local_host.share_info();
    Ok(enrich_share_info_with_swarm(&state, info))
}

#[tauri::command]
pub async fn search_artwork(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<ArtworkCandidateView>, String> {
    let sgdb_key = state.settings.read().await.steamgriddb_api_key.clone();
    let candidates = search_artwork_candidates(&query, sgdb_key.as_deref()).await?;
    let views = candidates
        .into_iter()
        .map(|item| {
            let (provider_label, source_label) = if item.provider == "steamgriddb" {
                ("SteamGridDB".to_string(), "SteamGridDB Community".to_string())
            } else {
                ("Steam Store".to_string(), "Steam Store HD".to_string())
            };
            ArtworkCandidateView {
                id: format!("{}-{}", item.provider, item.external_id),
                title: item.title,
                provider: provider_label,
                cover_url: item.cover_url,
                hero_url: item.hero_url,
                source_label,
            }
        })
        .collect();
    Ok(views)
}

#[tauri::command]
pub async fn apply_game_artwork(
    app: AppHandle,
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
    cover_url: Option<String>,
    hero_url: Option<String>,
) -> Result<Option<InstalledGameView>, String> {
    let cached = download_and_cache_artwork(
        state.local_host.source_dir(),
        &game_id,
        cover_url.as_deref(),
        hero_url.as_deref(),
    )
    .await?;

    let mut props = state
        .store
        .get_game_properties(&source_id, &game_id)
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| GamePropertiesRecord {
            source_id: source_id.clone(),
            game_id: game_id.clone(),
            ..Default::default()
        });

    if let Some(ref rel) = cached.cover_rel_path {
        props.custom_cover_path = Some(rel.clone());
    }
    if let Some(ref rel) = cached.hero_rel_path {
        props.custom_hero_path = Some(rel.clone());
    }
    state
        .store
        .upsert_game_properties(&props)
        .map_err(|e| e.to_string())?;

    if cached.cover_rel_path.is_some() || cached.hero_rel_path.is_some() {
        let patch = LocalGameMetadataPatch {
            title: None,
            version: None,
            executable: None,
            genres: None,
            summary: None,
            cover_url: cached.cover_rel_path.map(Some),
            hero_url: cached.hero_rel_path.map(Some),
        };
        if let Ok(Some((bundle, _))) = state.local_host.update_game_metadata(&game_id, patch).await {
            let _ = state.verify_and_ingest_bundle(bundle, None);
            if let Ok(src_views) = state.build_source_views() {
                emit_if_window_exists(&app, "sources-updated", src_views);
            }
        }
    }

    let views = state.build_installed_views()?;
    emit_if_window_exists(&app, "library-updated", views.clone());
    Ok(views
        .into_iter()
        .find(|v| v.source_id == source_id && v.game_id == game_id))
}

#[tauri::command]
pub async fn upload_custom_artwork(
    app: AppHandle,
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
    kind: String,
    file_path: String,
) -> Result<ArtworkUrlsResult, String> {
    let source_dir = state.local_host.source_dir().to_path_buf();
    let gid = game_id.clone();
    let k = kind.clone();
    let src = expand_tilde_path(file_path.trim());

    let rel_path = tokio::task::spawn_blocking(move || {
        import_custom_artwork(&source_dir, &gid, &k, &src)
    })
    .await
    .map_err(|e| format!("artwork import task failed: {e}"))??;

    let mut props = state
        .store
        .get_game_properties(&source_id, &game_id)
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| GamePropertiesRecord {
            source_id: source_id.clone(),
            game_id: game_id.clone(),
            ..Default::default()
        });

    if kind == "cover" {
        props.custom_cover_path = Some(rel_path.clone());
    } else if kind == "hero" {
        props.custom_hero_path = Some(rel_path.clone());
    }
    state
        .store
        .upsert_game_properties(&props)
        .map_err(|e| e.to_string())?;

    let patch = LocalGameMetadataPatch {
        title: None,
        version: None,
        executable: None,
        genres: None,
        summary: None,
        cover_url: if kind == "cover" {
            Some(Some(rel_path.clone()))
        } else {
            None
        },
        hero_url: if kind == "hero" {
            Some(Some(rel_path))
        } else {
            None
        },
    };
    if let Ok(Some((bundle, _))) = state.local_host.update_game_metadata(&game_id, patch).await {
        let _ = state.verify_and_ingest_bundle(bundle, None);
        if let Ok(src_views) = state.build_source_views() {
            emit_if_window_exists(&app, "sources-updated", src_views);
        }
    }

    if let Ok(views) = state.build_installed_views() {
        emit_if_window_exists(&app, "library-updated", views);
    }

    Ok(ArtworkUrlsResult {
        cover_url: state.resolve_artwork_display_url(props.custom_cover_path.as_deref()),
        hero_url: state.resolve_artwork_display_url(props.custom_hero_path.as_deref()),
    })
}
