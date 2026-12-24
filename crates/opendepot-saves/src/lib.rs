pub mod saves;
pub mod screenshots;
pub mod trophies;

pub use saves::{
    BackupEntry, DEFAULT_MAX_BACKUPS, MAX_SNAPSHOT_FILES, MAX_SNAPSHOT_UNCOMPRESSED_BYTES,
    SaveBackupDiff, SaveDiffFile, SaveDiffStatus, SaveSearchRoots, SaveSnapshotBundle,
    SaveSnapshotMeta, SaveSyncDecision, SavesError, auto_detect_save_folder,
    auto_detect_save_folder_in, compare_snapshots, create_save_snapshot, detect_known_save_dir,
    diff_save_bundle_against_dir, list_backups, restore_save_snapshot, store_rolling_backup,
};
pub use screenshots::{
    ScreenshotEntry, delete_screenshot, import_screenshot, list_screenshots,
    scan_and_import_folder,
};
pub use trophies::{
    GameTrophyState, MAX_EMULATOR_ACHIEVEMENT_FILE_BYTES, MAX_TROPHY_WIRE_BYTES,
    ParsedEmulatorAchievement, TrophyDefinition, TrophyProgress, TrophySummary, TrophyTier,
    TrophyUnlockEvent, TrophyUnlockedEvent, TrophyWatcher, discover_emulator_achievement_files,
    export_trophy_progress_bytes, import_and_merge_trophy_progress, load_game_trophies,
    merge_trophy_states, parse_emulator_achievements, process_trophy_trigger_file,
    save_cached_trophy_definitions, save_game_trophies, summarize_trophies,
    sync_local_emulator_trophies, tier_from_rarity, unlock_trophy, watch_trophy_trigger_file,
};
