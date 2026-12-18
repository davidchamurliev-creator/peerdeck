pub mod saves;
pub mod screenshots;
pub mod trophies;

pub use saves::{
    BackupEntry, DEFAULT_MAX_BACKUPS, MAX_SNAPSHOT_FILES, MAX_SNAPSHOT_UNCOMPRESSED_BYTES,
    SaveSnapshotBundle, SaveSnapshotMeta, SaveSyncDecision, SavesError, compare_snapshots,
    create_save_snapshot, detect_known_save_dir, list_backups, restore_save_snapshot,
    store_rolling_backup,
};
pub use screenshots::{
    ScreenshotEntry, delete_screenshot, import_screenshot, list_screenshots,
    scan_and_import_folder,
};
pub use trophies::{
    GameTrophyState, TrophyDefinition, TrophyProgress, TrophySummary, TrophyTier,
    TrophyUnlockedEvent, TrophyWatcher, load_game_trophies, merge_trophy_states,
    process_trophy_trigger_file, save_game_trophies, summarize_trophies, unlock_trophy,
    watch_trophy_trigger_file,
};
