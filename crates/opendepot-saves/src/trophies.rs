use crate::saves::{SavesError, atomic_write_file, parent_dir_for_sibling, validate_game_id};
use chrono::{DateTime, Utc};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cmp::Ordering as CmpOrdering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use walkdir::WalkDir;

const MAX_TRIGGER_FILE_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_EMULATOR_ACHIEVEMENT_FILE_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_TROPHY_WIRE_BYTES: usize = 4 * 1024 * 1024;
const MAX_DISCOVERY_DEPTH: usize = 3;
const MAX_DISCOVERY_ENTRIES: usize = 50_000;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum TrophyTier {
    #[serde(alias = "Bronze")]
    Bronze,
    #[serde(alias = "Silver")]
    Silver,
    #[serde(alias = "Gold")]
    Gold,
    #[serde(alias = "Platinum")]
    Platinum,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TrophyDefinition {
    pub id: String,
    pub title: String,
    pub description: String,
    pub tier: TrophyTier,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub icon_path: Option<String>,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub icon_gray_url: Option<String>,
    #[serde(default)]
    pub global_rarity_percent: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrophyProgress {
    pub id: String,
    pub unlocked: bool,
    pub unlocked_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub progress_current: Option<u64>,
    #[serde(default)]
    pub progress_target: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GameTrophyState {
    pub game_id: String,
    pub definitions: Vec<TrophyDefinition>,
    pub progress: Vec<TrophyProgress>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TrophySummary {
    pub total: usize,
    pub unlocked: usize,
    pub bronze: usize,
    pub silver: usize,
    pub gold: usize,
    pub platinum: bool,
    pub completion_percent: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TrophyUnlockedEvent {
    pub game_id: String,
    pub trophy: TrophyDefinition,
    pub unlocked_at: DateTime<Utc>,
}

pub type TrophyUnlockEvent = TrophyUnlockedEvent;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParsedEmulatorAchievement {
    pub id: String,
    pub unlocked: bool,
    pub unlocked_at: Option<DateTime<Utc>>,
}

pub fn tier_from_rarity(rarity_percent: f64) -> TrophyTier {
    if rarity_percent < 5.0 {
        TrophyTier::Gold
    } else if rarity_percent < 20.0 {
        TrophyTier::Silver
    } else {
        TrophyTier::Bronze
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum DefinitionsFileFormat {
    List(Vec<TrophyDefinition>),
    WrappedTrophies { trophies: Vec<TrophyDefinition> },
    WrappedAchievements { achievements: Vec<TrophyDefinition> },
    WrappedDefinitions { definitions: Vec<TrophyDefinition> },
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum PersistedTrophyFile {
    FullState(GameTrophyState),
    ProgressList(Vec<TrophyProgress>),
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum TriggerFileFormat {
    Ids(Vec<String>),
    Object { unlocked: Vec<String> },
}

fn read_bounded_file(path: &Path, max_bytes: u64) -> Result<Vec<u8>, SavesError> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Err(SavesError::SymlinkRejected(path.display().to_string()));
    }
    if meta.len() > max_bytes {
        return Err(SavesError::ArchiveTooLarge {
            limit_bytes: max_bytes,
        });
    }
    Ok(fs::read(path)?)
}

fn read_definitions_file(path: &Path) -> Result<Vec<TrophyDefinition>, SavesError> {
    let raw = read_bounded_file(path, MAX_TRIGGER_FILE_BYTES)?;
    let parsed: DefinitionsFileFormat = serde_json::from_slice(&raw)?;
    Ok(match parsed {
        DefinitionsFileFormat::List(list) => list,
        DefinitionsFileFormat::WrappedTrophies { trophies } => trophies,
        DefinitionsFileFormat::WrappedAchievements { achievements } => achievements,
        DefinitionsFileFormat::WrappedDefinitions { definitions } => definitions,
    })
}

fn read_game_definitions(game_install_dir: &Path) -> Result<Option<Vec<TrophyDefinition>>, SavesError> {
    for candidate in ["peerdeck_trophies.json", "peerdeck-trophies.json"] {
        let path = game_install_dir.join(candidate);
        if path.is_file() {
            return Ok(Some(read_definitions_file(&path)?));
        }
    }
    let achievements_path = game_install_dir.join("achievements.json");
    if achievements_path.is_file()
        && let Ok(defs) = read_definitions_file(&achievements_path)
        && !defs.is_empty()
    {
        return Ok(Some(defs));
    }
    Ok(None)
}

fn read_cached_trophy_definitions(
    trophies_dir: &Path,
    game_id: &str,
) -> Result<Option<Vec<TrophyDefinition>>, SavesError> {
    validate_game_id(game_id)?;
    let schema_path = trophies_dir.join(format!("{game_id}.schema.json"));
    match fs::symlink_metadata(&schema_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(SavesError::SymlinkRejected(
                    schema_path.display().to_string(),
                ));
            }
            if !meta.is_file() {
                return Ok(None);
            }
            Ok(Some(read_definitions_file(&schema_path)?))
        }
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(SavesError::Io(err)),
    }
}

pub fn save_cached_trophy_definitions(
    trophies_dir: &Path,
    game_id: &str,
    defs: &[TrophyDefinition],
) -> Result<(), SavesError> {
    validate_game_id(game_id)?;
    fs::create_dir_all(trophies_dir)?;
    let schema_path = trophies_dir.join(format!("{game_id}.schema.json"));
    atomic_write_file(&schema_path, &serde_json::to_vec_pretty(defs)?)?;
    Ok(())
}

pub fn save_game_trophies(
    trophy_store_dir: &Path,
    state: &GameTrophyState,
) -> Result<PathBuf, SavesError> {
    validate_game_id(&state.game_id)?;
    fs::create_dir_all(trophy_store_dir)?;
    let store_path = trophy_store_dir.join(format!("{}.json", state.game_id));
    atomic_write_file(&store_path, &serde_json::to_vec_pretty(state)?)?;
    Ok(store_path)
}

pub fn load_game_trophies(
    game_install_dir: &Path,
    trophy_store_dir: &Path,
    game_id: &str,
) -> Result<GameTrophyState, SavesError> {
    validate_game_id(game_id)?;

    let install_defs = read_game_definitions(game_install_dir)?;
    let cached_defs = if install_defs.is_none() {
        read_cached_trophy_definitions(trophy_store_dir, game_id)?
    } else {
        None
    };

    let store_path = trophy_store_dir.join(format!("{game_id}.json"));
    let (stored_defs, stored_progress) = if store_path.is_file() {
        let raw = read_bounded_file(&store_path, MAX_TRIGGER_FILE_BYTES)?;
        match serde_json::from_slice::<PersistedTrophyFile>(&raw)? {
            PersistedTrophyFile::FullState(st) => (st.definitions, st.progress),
            PersistedTrophyFile::ProgressList(prog) => (Vec::new(), prog),
        }
    } else {
        (Vec::new(), Vec::new())
    };

    let raw_definitions = if let Some(defs) = install_defs {
        defs
    } else if let Some(defs) = cached_defs {
        defs
    } else {
        let mut fallback_defs = stored_defs;
        let mut seen: HashSet<String> = fallback_defs.iter().map(|d| d.id.clone()).collect();
        for path in discover_emulator_achievement_files(game_install_dir, None) {
            if let Ok(entries) = parse_emulator_achievements(&path) {
                for entry in entries {
                    if entry.unlocked && seen.insert(entry.id.clone()) {
                        fallback_defs.push(fallback_definition_for_id(&entry.id));
                    }
                }
            }
        }
        fallback_defs
    };
    let mut definitions = Vec::with_capacity(raw_definitions.len());
    let mut seen_def_ids = HashSet::new();
    for def in raw_definitions {
        if seen_def_ids.insert(def.id.clone()) {
            definitions.push(def);
        }
    }

    let mut progress_map: HashMap<String, TrophyProgress> = HashMap::new();
    for entry in stored_progress {
        progress_map
            .entry(entry.id.clone())
            .and_modify(|existing| *existing = merge_single_progress(existing, &entry))
            .or_insert(entry);
    }

    let mut progress = Vec::with_capacity(definitions.len());
    let mut seen_ids = HashSet::new();

    for def in &definitions {
        seen_ids.insert(def.id.clone());
        if let Some(existing) = progress_map.remove(&def.id) {
            progress.push(existing);
        } else {
            progress.push(TrophyProgress {
                id: def.id.clone(),
                unlocked: false,
                unlocked_at: None,
                progress_current: None,
                progress_target: None,
            });
        }
    }

    let mut extras: Vec<TrophyProgress> = progress_map
        .into_values()
        .filter(|p| !seen_ids.contains(&p.id))
        .collect();
    extras.sort_by(|a, b| a.id.cmp(&b.id));
    progress.extend(extras);

    Ok(GameTrophyState {
        game_id: game_id.to_string(),
        definitions,
        progress,
    })
}

fn mark_unlocked(progress: &mut Vec<TrophyProgress>, trophy_id: &str, now: DateTime<Utc>) -> bool {
    if let Some(entry) = progress.iter_mut().find(|p| p.id == trophy_id) {
        if entry.unlocked {
            return false;
        }
        entry.unlocked = true;
        entry.unlocked_at = Some(now);
        if let Some(target) = entry.progress_target {
            entry.progress_current = Some(target);
        }
        true
    } else {
        progress.push(TrophyProgress {
            id: trophy_id.to_string(),
            unlocked: true,
            unlocked_at: Some(now),
            progress_current: None,
            progress_target: None,
        });
        true
    }
}

fn is_unlocked(progress: &[TrophyProgress], trophy_id: &str) -> bool {
    progress
        .iter()
        .any(|p| p.id == trophy_id && p.unlocked)
}

pub fn unlock_trophy(
    trophy_store_dir: &Path,
    state: &mut GameTrophyState,
    trophy_id: &str,
    now: DateTime<Utc>,
) -> Result<Vec<TrophyUnlockedEvent>, SavesError> {
    validate_game_id(&state.game_id)?;

    let target_def = state
        .definitions
        .iter()
        .find(|d| d.id == trophy_id)
        .cloned()
        .ok_or_else(|| SavesError::TrophyNotFound(trophy_id.to_string()))?;

    let mut events = Vec::new();

    if mark_unlocked(&mut state.progress, trophy_id, now) {
        events.push(TrophyUnlockedEvent {
            game_id: state.game_id.clone(),
            trophy: target_def,
            unlocked_at: now,
        });
    }

    let non_platinum_ids: Vec<&str> = state
        .definitions
        .iter()
        .filter(|d| d.tier != TrophyTier::Platinum)
        .map(|d| d.id.as_str())
        .collect();

    if !non_platinum_ids.is_empty()
        && non_platinum_ids
            .iter()
            .all(|id| is_unlocked(&state.progress, id))
    {
        let platinum_defs: Vec<TrophyDefinition> = state
            .definitions
            .iter()
            .filter(|d| d.tier == TrophyTier::Platinum)
            .cloned()
            .collect();

        for plat_def in platinum_defs {
            if mark_unlocked(&mut state.progress, &plat_def.id, now) {
                events.push(TrophyUnlockedEvent {
                    game_id: state.game_id.clone(),
                    trophy: plat_def,
                    unlocked_at: now,
                });
            }
        }
    }

    if !events.is_empty() {
        save_game_trophies(trophy_store_dir, state)?;
    }

    Ok(events)
}

fn merge_single_progress(local: &TrophyProgress, remote: &TrophyProgress) -> TrophyProgress {
    let unlocked = local.unlocked || remote.unlocked;
    let unlocked_at = if unlocked {
        match (local.unlocked_at, remote.unlocked_at) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    } else {
        None
    };

    let progress_current = match (local.progress_current, remote.progress_current) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };

    let progress_target = match (local.progress_target, remote.progress_target) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };

    TrophyProgress {
        id: local.id.clone(),
        unlocked,
        unlocked_at,
        progress_current,
        progress_target,
    }
}

fn tier_rank(tier: TrophyTier) -> u8 {
    match tier {
        TrophyTier::Bronze => 0,
        TrophyTier::Silver => 1,
        TrophyTier::Gold => 2,
        TrophyTier::Platinum => 3,
    }
}

fn canonical_rarity_cmp(a: Option<f64>, b: Option<f64>) -> CmpOrdering {
    match (a.filter(|v| v.is_finite()), b.filter(|v| v.is_finite())) {
        (Some(x), Some(y)) => {
            let nx = if x == 0.0 { 0.0 } else { x };
            let ny = if y == 0.0 { 0.0 } else { y };
            nx.total_cmp(&ny)
        }
        (Some(_), None) => CmpOrdering::Greater,
        (None, Some(_)) => CmpOrdering::Less,
        (None, None) => CmpOrdering::Equal,
    }
}

fn cmp_definitions(a: &TrophyDefinition, b: &TrophyDefinition) -> CmpOrdering {
    let a_has_icon = a.icon_url.is_some() || a.icon_path.is_some();
    let b_has_icon = b.icon_url.is_some() || b.icon_path.is_some();
    a_has_icon
        .cmp(&b_has_icon)
        .then_with(|| a.icon_url.is_some().cmp(&b.icon_url.is_some()))
        .then_with(|| a.icon_path.is_some().cmp(&b.icon_path.is_some()))
        .then_with(|| {
            a.global_rarity_percent
                .filter(|v| v.is_finite())
                .is_some()
                .cmp(&b.global_rarity_percent.filter(|v| v.is_finite()).is_some())
        })
        .then_with(|| a.description.len().cmp(&b.description.len()))
        .then_with(|| a.title.len().cmp(&b.title.len()))
        .then_with(|| a.title.cmp(&b.title))
        .then_with(|| a.description.cmp(&b.description))
        .then_with(|| a.icon_url.cmp(&b.icon_url))
        .then_with(|| a.icon_gray_url.cmp(&b.icon_gray_url))
        .then_with(|| a.icon_path.cmp(&b.icon_path))
        .then_with(|| canonical_rarity_cmp(a.global_rarity_percent, b.global_rarity_percent))
        .then_with(|| a.hidden.cmp(&b.hidden))
        .then_with(|| tier_rank(a.tier).cmp(&tier_rank(b.tier)))
        .then_with(|| a.id.cmp(&b.id))
}

fn merge_definition_pair(a: &TrophyDefinition, b: &TrophyDefinition) -> TrophyDefinition {
    if cmp_definitions(b, a) == CmpOrdering::Greater {
        b.clone()
    } else {
        a.clone()
    }
}

pub fn merge_trophy_states(local: &GameTrophyState, remote: &GameTrophyState) -> GameTrophyState {
    let game_id = if local.game_id.is_empty() {
        remote.game_id.clone()
    } else if remote.game_id.is_empty() {
        local.game_id.clone()
    } else {
        local
            .game_id
            .as_str()
            .min(remote.game_id.as_str())
            .to_string()
    };

    let mut def_map: BTreeMap<String, TrophyDefinition> = BTreeMap::new();
    for def in local.definitions.iter().chain(remote.definitions.iter()) {
        def_map
            .entry(def.id.clone())
            .and_modify(|existing| *existing = merge_definition_pair(existing, def))
            .or_insert_with(|| def.clone());
    }
    let definitions: Vec<TrophyDefinition> = def_map.into_values().collect();

    let mut merged_map: BTreeMap<String, TrophyProgress> = BTreeMap::new();
    for entry in local.progress.iter().chain(remote.progress.iter()) {
        merged_map
            .entry(entry.id.clone())
            .and_modify(|existing| *existing = merge_single_progress(existing, entry))
            .or_insert_with(|| entry.clone());
    }

    for def in &definitions {
        merged_map
            .entry(def.id.clone())
            .or_insert_with(|| TrophyProgress {
                id: def.id.clone(),
                unlocked: false,
                unlocked_at: None,
                progress_current: None,
                progress_target: None,
            });
    }

    let non_platinum_ids: Vec<&str> = definitions
        .iter()
        .filter(|d| d.tier != TrophyTier::Platinum)
        .map(|d| d.id.as_str())
        .collect();

    if !non_platinum_ids.is_empty()
        && non_platinum_ids
            .iter()
            .all(|id| merged_map.get(*id).is_some_and(|p| p.unlocked))
    {
        let derived_plat_at = non_platinum_ids
            .iter()
            .filter_map(|id| merged_map.get(*id).and_then(|p| p.unlocked_at))
            .max();

        for def in definitions.iter().filter(|d| d.tier == TrophyTier::Platinum) {
            let entry = merged_map
                .entry(def.id.clone())
                .or_insert_with(|| TrophyProgress {
                    id: def.id.clone(),
                    unlocked: false,
                    unlocked_at: None,
                    progress_current: None,
                    progress_target: None,
                });
            entry.unlocked = true;
            entry.unlocked_at = match (entry.unlocked_at, derived_plat_at) {
                (Some(existing), Some(derived)) => Some(existing.min(derived)),
                (Some(existing), None) => Some(existing),
                (None, Some(derived)) => Some(derived),
                (None, None) => None,
            };
            if let Some(target) = entry.progress_target {
                entry.progress_current = Some(entry.progress_current.map_or(target, |c| c.max(target)));
            }
        }
    }

    let progress: Vec<TrophyProgress> = merged_map.into_values().collect();

    GameTrophyState {
        game_id,
        definitions,
        progress,
    }
}

pub fn summarize_trophies(state: &GameTrophyState) -> TrophySummary {
    let total = state.definitions.len();
    let unlocked_ids: HashSet<&str> = state
        .progress
        .iter()
        .filter(|p| p.unlocked)
        .map(|p| p.id.as_str())
        .collect();

    let mut unlocked = 0usize;
    let mut bronze = 0usize;
    let mut silver = 0usize;
    let mut gold = 0usize;
    let mut platinum = false;

    for def in &state.definitions {
        if unlocked_ids.contains(def.id.as_str()) {
            unlocked += 1;
            match def.tier {
                TrophyTier::Bronze => bronze += 1,
                TrophyTier::Silver => silver += 1,
                TrophyTier::Gold => gold += 1,
                TrophyTier::Platinum => platinum = true,
            }
        }
    }

    let completion_percent = if total == 0 {
        0.0
    } else {
        (unlocked as f64 / total as f64) * 100.0
    };

    TrophySummary {
        total,
        unlocked,
        bronze,
        silver,
        gold,
        platinum,
        completion_percent,
    }
}

pub fn process_trophy_trigger_file(
    trigger_file: &Path,
    trophy_store_dir: &Path,
    state: &mut GameTrophyState,
    now: DateTime<Utc>,
) -> Result<Vec<TrophyUnlockedEvent>, SavesError> {
    let meta = match fs::symlink_metadata(trigger_file) {
        Ok(m) => m,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(SavesError::Io(err)),
    };
    if meta.file_type().is_symlink() {
        return Err(SavesError::SymlinkRejected(
            trigger_file.display().to_string(),
        ));
    }
    if !meta.is_file() {
        return Ok(Vec::new());
    }
    if meta.len() > MAX_TRIGGER_FILE_BYTES {
        return Err(SavesError::ArchiveTooLarge {
            limit_bytes: MAX_TRIGGER_FILE_BYTES,
        });
    }
    let raw = fs::read(trigger_file)?;
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let parsed: TriggerFileFormat = serde_json::from_slice(&raw)?;
    let ids = match parsed {
        TriggerFileFormat::Ids(ids) => ids,
        TriggerFileFormat::Object { unlocked } => unlocked,
    };

    let mut all_events = Vec::new();
    for id in ids {
        if state.definitions.iter().any(|d| d.id == id) {
            let mut unlocked = unlock_trophy(trophy_store_dir, state, &id, now)?;
            all_events.append(&mut unlocked);
        }
    }
    Ok(all_events)
}

pub struct TrophyWatcher {
    watcher: Option<RecommendedWatcher>,
    watch_dir: PathBuf,
    watch_path: PathBuf,
    stopped: Arc<AtomicBool>,
}

impl TrophyWatcher {
    pub fn watch_path(&self) -> &Path {
        &self.watch_path
    }

    pub fn stop(mut self) {
        self.shutdown_inner();
    }

    fn shutdown_inner(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
        if let Some(mut watcher) = self.watcher.take() {
            let _ = watcher.unwatch(&self.watch_dir);
        }
    }
}

impl Drop for TrophyWatcher {
    fn drop(&mut self) {
        self.shutdown_inner();
    }
}

pub fn watch_trophy_trigger_file(
    trigger_file: PathBuf,
    trophy_store_dir: PathBuf,
    state: Arc<Mutex<GameTrophyState>>,
) -> Result<(TrophyWatcher, mpsc::UnboundedReceiver<TrophyUnlockedEvent>), SavesError> {
    {
        let guard = state
            .lock()
            .map_err(|_| SavesError::InvalidDirectory("trophy state lock poisoned".to_string()))?;
        validate_game_id(&guard.game_id)?;
    }

    let watch_dir = parent_dir_for_sibling(&trigger_file)?;
    fs::create_dir_all(&watch_dir)?;

    let target_filename = trigger_file
        .file_name()
        .map(|n| n.to_os_string())
        .ok_or_else(|| SavesError::InvalidDirectory(trigger_file.display().to_string()))?;

    let (tx, rx) = mpsc::unbounded_channel();
    let trigger_for_cb = trigger_file.clone();
    let stopped = Arc::new(AtomicBool::new(false));
    let stopped_for_cb = Arc::clone(&stopped);

    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if stopped_for_cb.load(Ordering::SeqCst) || tx.is_closed() {
            return;
        }
        let Ok(event) = res else {
            return;
        };
        if !matches!(
            event.kind,
            EventKind::Create(_) | EventKind::Modify(_) | EventKind::Any
        ) {
            return;
        }
        let matches_target = event
            .paths
            .iter()
            .any(|p| p.file_name() == Some(target_filename.as_os_str()));
        if !matches_target {
            return;
        }
        let Ok(mut guard) = state.lock() else {
            return;
        };
        if stopped_for_cb.load(Ordering::SeqCst) || tx.is_closed() {
            return;
        }
        match process_trophy_trigger_file(&trigger_for_cb, &trophy_store_dir, &mut guard, Utc::now()) {
            Ok(events) => {
                for ev in events {
                    if tx.send(ev).is_err() {
                        break;
                    }
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, path = %trigger_for_cb.display(), "failed to process trophy trigger file");
            }
        }
    })?;

    watcher.watch(&watch_dir, RecursiveMode::NonRecursive)?;

    Ok((
        TrophyWatcher {
            watcher: Some(watcher),
            watch_dir,
            watch_path: trigger_file,
            stopped,
        },
        rx,
    ))
}

fn earliest_timestamp(a: Option<DateTime<Utc>>, b: Option<DateTime<Utc>>) -> Option<DateTime<Utc>> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) => Some(x),
        (None, Some(y)) => Some(y),
        (None, None) => None,
    }
}

fn humanize_achievement_id(id: &str) -> String {
    let trimmed = id.trim();
    let stripped = trimmed
        .strip_prefix("ACHIEVEMENT_")
        .or_else(|| trimmed.strip_prefix("achievement_"))
        .or_else(|| trimmed.strip_prefix("ACH_"))
        .or_else(|| trimmed.strip_prefix("ach_"))
        .unwrap_or(trimmed);
    let words: Vec<String> = stripped
        .split(['_', '-', '.'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => {
                    let mut out = String::new();
                    for ch in first.to_uppercase() {
                        out.push(ch);
                    }
                    out.push_str(&chars.as_str().to_lowercase());
                    out
                }
                None => String::new(),
            }
        })
        .collect();
    if words.is_empty() {
        trimmed.to_string()
    } else {
        words.join(" ")
    }
}

fn fallback_definition_for_id(id: &str) -> TrophyDefinition {
    TrophyDefinition {
        id: id.to_string(),
        title: humanize_achievement_id(id),
        description: String::new(),
        tier: TrophyTier::Bronze,
        hidden: false,
        icon_path: None,
        icon_url: None,
        icon_gray_url: None,
        global_rarity_percent: None,
    }
}

fn parse_bool_str(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn parse_unix_timestamp(raw: i64) -> Option<DateTime<Utc>> {
    if raw <= 0 {
        return None;
    }
    if raw > 10_000_000_000 {
        DateTime::from_timestamp_millis(raw)
    } else {
        DateTime::from_timestamp(raw, 0)
    }
}

fn parse_timestamp_str(raw: &str) -> Option<DateTime<Utc>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(num) = trimmed.parse::<i64>() {
        return parse_unix_timestamp(num);
    }
    DateTime::parse_from_rfc3339(trimmed)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn parse_json_bool(val: &Value) -> Option<bool> {
    match val {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => {
            if let Some(v) = n.as_i64() {
                Some(v != 0)
            } else if let Some(v) = n.as_u64() {
                Some(v != 0)
            } else {
                n.as_f64().filter(|v| v.is_finite()).map(|v| v != 0.0)
            }
        }
        Value::String(s) => parse_bool_str(s),
        _ => None,
    }
}

fn parse_json_timestamp(val: &Value) -> Option<DateTime<Utc>> {
    match val {
        Value::Number(n) => {
            if let Some(v) = n.as_i64() {
                parse_unix_timestamp(v)
            } else if let Some(v) = n.as_u64() {
                i64::try_from(v).ok().and_then(parse_unix_timestamp)
            } else {
                n.as_f64()
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .and_then(|v| parse_unix_timestamp(v as i64))
            }
        }
        Value::String(s) => parse_timestamp_str(s),
        _ => None,
    }
}

fn get_object_field_ci<'a>(
    obj: &'a serde_json::Map<String, Value>,
    keys: &[&str],
) -> Option<&'a Value> {
    for key in keys {
        if let Some(val) = obj.get(*key) {
            return Some(val);
        }
    }
    for (k, v) in obj {
        let lower = k.to_ascii_lowercase();
        if keys.iter().any(|candidate| *candidate == lower) {
            return Some(v);
        }
    }
    None
}

fn insert_or_merge_parsed(
    entries: &mut BTreeMap<String, ParsedEmulatorAchievement>,
    id: String,
    unlocked: bool,
    unlocked_at: Option<DateTime<Utc>>,
) {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return;
    }
    let normalized_time = if unlocked { unlocked_at } else { None };
    entries
        .entry(trimmed.to_string())
        .and_modify(|existing| {
            let combined_unlocked = existing.unlocked || unlocked;
            let combined_time = if combined_unlocked {
                earliest_timestamp(existing.unlocked_at, normalized_time)
            } else {
                None
            };
            existing.unlocked = combined_unlocked;
            existing.unlocked_at = combined_time;
        })
        .or_insert_with(|| ParsedEmulatorAchievement {
            id: trimmed.to_string(),
            unlocked,
            unlocked_at: normalized_time,
        });
}

fn parse_json_achievement_object(
    obj: &serde_json::Map<String, Value>,
) -> Option<(bool, Option<DateTime<Utc>>)> {
    let flag_val = get_object_field_ci(obj, &["earned", "achieved", "unlocked", "state"])?;
    let unlocked = parse_json_bool(flag_val)?;
    let ts = if unlocked {
        get_object_field_ci(
            obj,
            &[
                "earned_time",
                "unlock_time",
                "unlocktime",
                "timestamp",
                "time",
            ],
        )
        .and_then(parse_json_timestamp)
    } else {
        None
    };
    Some((unlocked, ts))
}

fn parse_json_achievements_value(
    val: &Value,
    entries: &mut BTreeMap<String, ParsedEmulatorAchievement>,
) {
    match val {
        Value::Array(items) => {
            for item in items {
                let Some(obj) = item.as_object() else {
                    continue;
                };
                let Some(id_val) = get_object_field_ci(
                    obj,
                    &["name", "id", "apiname", "api_name", "achievement_id"],
                ) else {
                    continue;
                };
                let Some(id) = id_val.as_str() else {
                    continue;
                };
                if let Some((unlocked, unlocked_at)) = parse_json_achievement_object(obj) {
                    insert_or_merge_parsed(entries, id.to_string(), unlocked, unlocked_at);
                }
            }
        }
        Value::Object(map) => {
            if let Some(inner) = get_object_field_ci(map, &["achievements"]) {
                let is_container = match inner {
                    Value::Array(_) => true,
                    Value::Object(inner_obj) => parse_json_achievement_object(inner_obj).is_none(),
                    _ => false,
                };
                if is_container {
                    parse_json_achievements_value(inner, entries);
                    return;
                }
            }
            for (key, item) in map {
                match item {
                    Value::Object(obj) => {
                        if let Some((unlocked, unlocked_at)) = parse_json_achievement_object(obj) {
                            insert_or_merge_parsed(entries, key.clone(), unlocked, unlocked_at);
                        }
                    }
                    Value::Bool(flag) => {
                        insert_or_merge_parsed(entries, key.clone(), *flag, None);
                    }
                    Value::Number(num) => {
                        if let Some(v) = num.as_i64()
                            && v >= 1_000_000_000
                            && let Some(ts) = parse_unix_timestamp(v)
                        {
                            insert_or_merge_parsed(entries, key.clone(), true, Some(ts));
                        } else if let Some(flag) = parse_json_bool(item) {
                            insert_or_merge_parsed(entries, key.clone(), flag, None);
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

fn parse_ini_achievements(text: &str) -> Vec<ParsedEmulatorAchievement> {
    let mut entries: BTreeMap<String, ParsedEmulatorAchievement> = BTreeMap::new();
    let mut current_section: Option<String> = None;
    let mut section_unlocked: Option<bool> = None;
    let mut section_time: Option<DateTime<Utc>> = None;

    let flush_section = |entries: &mut BTreeMap<String, ParsedEmulatorAchievement>,
                         section: &mut Option<String>,
                         unlocked: &mut Option<bool>,
                         time: &mut Option<DateTime<Utc>>| {
        if let (Some(sec), Some(is_unlocked)) = (section.take(), unlocked.take()) {
            let ts = if is_unlocked { time.take() } else { None };
            insert_or_merge_parsed(entries, sec, is_unlocked, ts);
        } else {
            *section = None;
            *unlocked = None;
            *time = None;
        }
    };

    for raw_line in text.lines() {
        let line = raw_line.trim().trim_start_matches('\u{feff}').trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') && line.len() >= 2 {
            flush_section(
                &mut entries,
                &mut current_section,
                &mut section_unlocked,
                &mut section_time,
            );
            let sec = line[1..line.len() - 1].trim().trim_matches('"').trim();
            if !sec.is_empty() {
                current_section = Some(sec.to_string());
            }
            continue;
        }
        let Some((raw_key, raw_val)) = line.split_once('=') else {
            continue;
        };
        let key = raw_key.trim().trim_matches('"').trim();
        let val = raw_val.trim().trim_matches('"').trim();
        if key.is_empty() {
            continue;
        }

        let is_flat_section = current_section.as_deref().is_some_and(|s| {
            matches!(
                s.to_ascii_lowercase().as_str(),
                "steamachievements" | "achievements" | "unlocked" | "achievement_data"
            )
        });

        if is_flat_section || current_section.is_none() {
            if key.eq_ignore_ascii_case("count") {
                continue;
            }
            if let Some(flag) = parse_bool_str(val) {
                insert_or_merge_parsed(&mut entries, key.to_string(), flag, None);
            } else if let Ok(ts_num) = val.parse::<i64>()
                && ts_num >= 1_000_000_000
                && let Some(ts) = parse_unix_timestamp(ts_num)
            {
                insert_or_merge_parsed(&mut entries, key.to_string(), true, Some(ts));
            }
            continue;
        }

        match key.to_ascii_lowercase().as_str() {
            "achieved" | "unlocked" | "earned" | "state" => {
                if let Some(flag) = parse_bool_str(val) {
                    section_unlocked = Some(section_unlocked.unwrap_or(false) || flag);
                }
            }
            "unlocktime" | "unlock_time" | "time" | "timestamp" | "earned_time" | "earnedtime" => {
                if let Some(ts) = parse_timestamp_str(val) {
                    section_time = earliest_timestamp(section_time, Some(ts));
                }
            }
            _ => {}
        }
    }

    flush_section(
        &mut entries,
        &mut current_section,
        &mut section_unlocked,
        &mut section_time,
    );

    entries.into_values().collect()
}

pub fn parse_emulator_achievements(
    path: &Path,
) -> Result<Vec<ParsedEmulatorAchievement>, SavesError> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(SavesError::Io(err)),
    };
    if meta.file_type().is_symlink() {
        return Err(SavesError::SymlinkRejected(path.display().to_string()));
    }
    if !meta.is_file() {
        return Ok(Vec::new());
    }
    if meta.len() > MAX_EMULATOR_ACHIEVEMENT_FILE_BYTES {
        return Err(SavesError::ArchiveTooLarge {
            limit_bytes: MAX_EMULATOR_ACHIEVEMENT_FILE_BYTES,
        });
    }

    let raw = fs::read(path)?;
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let decoded = String::from_utf8_lossy(&raw);
    let text = decoded.trim_start_matches('\u{feff}').trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }

    let ext_lower = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());

    match ext_lower.as_deref() {
        Some("json") => {
            let value: Value = serde_json::from_str(text)?;
            let mut entries = BTreeMap::new();
            parse_json_achievements_value(&value, &mut entries);
            Ok(entries.into_values().collect())
        }
        Some("ini") => Ok(parse_ini_achievements(text)),
        _ => {
            if let Ok(value) = serde_json::from_str::<Value>(text) {
                let mut entries = BTreeMap::new();
                parse_json_achievements_value(&value, &mut entries);
                Ok(entries.into_values().collect())
            } else {
                Ok(parse_ini_achievements(text))
            }
        }
    }
}

fn is_emulator_achievement_filename(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "achievements.json" | "achievements.ini" | "stats.ini"
    )
}

fn push_existing_regular_file(path: PathBuf, out: &mut BTreeSet<PathBuf>) {
    if let Ok(meta) = fs::symlink_metadata(&path)
        && !meta.file_type().is_symlink()
        && meta.is_file()
    {
        out.insert(path);
    }
}

fn scan_dir_for_achievement_files(root: &Path, out: &mut BTreeSet<PathBuf>) {
    let Ok(meta) = fs::symlink_metadata(root) else {
        return;
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return;
    }

    let mut inspected = 0usize;
    let iter = WalkDir::new(root)
        .max_depth(MAX_DISCOVERY_DEPTH)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| !entry.path_is_symlink());

    for entry in iter.flatten() {
        inspected += 1;
        if inspected > MAX_DISCOVERY_ENTRIES {
            break;
        }
        if entry.path_is_symlink() || !entry.file_type().is_file() {
            continue;
        }
        if let Some(name) = entry.file_name().to_str()
            && is_emulator_achievement_filename(name)
        {
            out.insert(entry.into_path());
        }
    }
}

pub fn discover_emulator_achievement_files(
    install_dir: &Path,
    steam_app_id: Option<u64>,
) -> Vec<PathBuf> {
    let mut found: BTreeSet<PathBuf> = BTreeSet::new();

    scan_dir_for_achievement_files(install_dir, &mut found);
    for subdir in ["steam_settings", "Engine", "Profile"] {
        scan_dir_for_achievement_files(&install_dir.join(subdir), &mut found);
    }

    if let Some(app_id) = steam_app_id {
        let app_str = app_id.to_string();

        for env_key in ["APPDATA", "LOCALAPPDATA"] {
            if let Some(base) = env::var_os(env_key).map(PathBuf::from) {
                push_existing_regular_file(
                    base.join("Goldberg SteamEmu Saves")
                        .join(&app_str)
                        .join("achievements.json"),
                    &mut found,
                );
                push_existing_regular_file(
                    base.join("GSE Saves")
                        .join(&app_str)
                        .join("achievements.json"),
                    &mut found,
                );
                push_existing_regular_file(
                    base.join("Steam")
                        .join("CODEX")
                        .join(&app_str)
                        .join("achievements.ini"),
                    &mut found,
                );
                push_existing_regular_file(
                    base.join("Steam")
                        .join("RUNE")
                        .join(&app_str)
                        .join("achievements.ini"),
                    &mut found,
                );
                push_existing_regular_file(
                    base.join("OnlineFix")
                        .join(&app_str)
                        .join("Stats")
                        .join("Achievements.ini"),
                    &mut found,
                );
                push_existing_regular_file(
                    base.join("OnlineFix")
                        .join(&app_str)
                        .join("Stats")
                        .join("achievements.ini"),
                    &mut found,
                );
                push_existing_regular_file(
                    base.join("EMPRESS")
                        .join(&app_str)
                        .join("remote")
                        .join(&app_str)
                        .join("achievements.json"),
                    &mut found,
                );
            }
        }

        if let Some(public_dir) = env::var_os("PUBLIC").map(PathBuf::from) {
            let docs = public_dir.join("Documents");
            push_existing_regular_file(
                docs.join("Steam")
                    .join("CODEX")
                    .join(&app_str)
                    .join("achievements.ini"),
                &mut found,
            );
            push_existing_regular_file(
                docs.join("Steam")
                    .join("RUNE")
                    .join(&app_str)
                    .join("achievements.ini"),
                &mut found,
            );
            push_existing_regular_file(
                docs.join("OnlineFix")
                    .join(&app_str)
                    .join("Stats")
                    .join("Achievements.ini"),
                &mut found,
            );
            push_existing_regular_file(
                docs.join("OnlineFix")
                    .join(&app_str)
                    .join("Stats")
                    .join("achievements.ini"),
                &mut found,
            );
            push_existing_regular_file(
                docs.join("EMPRESS")
                    .join(&app_str)
                    .join("remote")
                    .join(&app_str)
                    .join("achievements.json"),
                &mut found,
            );
        }

        if let Some(xdg) = env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
            push_existing_regular_file(
                xdg.join("Goldberg SteamEmu Saves")
                    .join(&app_str)
                    .join("achievements.json"),
                &mut found,
            );
            push_existing_regular_file(
                xdg.join("GSE Saves")
                    .join(&app_str)
                    .join("achievements.json"),
                &mut found,
            );
        }

        for home_key in ["HOME", "USERPROFILE"] {
            if let Some(home) = env::var_os(home_key).map(PathBuf::from) {
                push_existing_regular_file(
                    home.join(".local")
                        .join("share")
                        .join("Goldberg SteamEmu Saves")
                        .join(&app_str)
                        .join("achievements.json"),
                    &mut found,
                );
                push_existing_regular_file(
                    home.join(".local")
                        .join("share")
                        .join("GSE Saves")
                        .join(&app_str)
                        .join("achievements.json"),
                    &mut found,
                );
                push_existing_regular_file(
                    home.join("Library")
                        .join("Application Support")
                        .join("Goldberg SteamEmu Saves")
                        .join(&app_str)
                        .join("achievements.json"),
                    &mut found,
                );
                push_existing_regular_file(
                    home.join("Library")
                        .join("Application Support")
                        .join("GSE Saves")
                        .join(&app_str)
                        .join("achievements.json"),
                    &mut found,
                );
                push_existing_regular_file(
                    home.join("Documents")
                        .join("Steam")
                        .join("CODEX")
                        .join(&app_str)
                        .join("achievements.ini"),
                    &mut found,
                );
                push_existing_regular_file(
                    home.join("Documents")
                        .join("Steam")
                        .join("RUNE")
                        .join(&app_str)
                        .join("achievements.ini"),
                    &mut found,
                );
            }
        }
    }

    found.into_iter().collect()
}

fn states_equivalent(a: &GameTrophyState, b: &GameTrophyState) -> bool {
    if a.game_id != b.game_id
        || a.definitions.len() != b.definitions.len()
        || a.progress.len() != b.progress.len()
    {
        return false;
    }
    let a_defs: BTreeMap<&str, &TrophyDefinition> =
        a.definitions.iter().map(|d| (d.id.as_str(), d)).collect();
    let b_defs: BTreeMap<&str, &TrophyDefinition> =
        b.definitions.iter().map(|d| (d.id.as_str(), d)).collect();
    if a_defs != b_defs {
        return false;
    }
    let a_prog: BTreeMap<&str, &TrophyProgress> =
        a.progress.iter().map(|p| (p.id.as_str(), p)).collect();
    let b_prog: BTreeMap<&str, &TrophyProgress> =
        b.progress.iter().map(|p| (p.id.as_str(), p)).collect();
    a_prog == b_prog
}

fn collect_newly_unlocked_events(
    before: &GameTrophyState,
    after: &GameTrophyState,
    fallback_now: DateTime<Utc>,
) -> Vec<TrophyUnlockedEvent> {
    let previously_unlocked: HashSet<&str> = before
        .progress
        .iter()
        .filter(|p| p.unlocked)
        .map(|p| p.id.as_str())
        .collect();
    let def_map: HashMap<&str, &TrophyDefinition> = after
        .definitions
        .iter()
        .map(|d| (d.id.as_str(), d))
        .collect();

    let mut non_platinum = Vec::new();
    let mut platinum = Vec::new();

    for entry in &after.progress {
        if !entry.unlocked || previously_unlocked.contains(entry.id.as_str()) {
            continue;
        }
        let trophy = def_map
            .get(entry.id.as_str())
            .map(|d| (*d).clone())
            .unwrap_or_else(|| fallback_definition_for_id(&entry.id));
        let event = TrophyUnlockedEvent {
            game_id: after.game_id.clone(),
            unlocked_at: entry.unlocked_at.unwrap_or(fallback_now),
            trophy,
        };
        if event.trophy.tier == TrophyTier::Platinum {
            platinum.push(event);
        } else {
            non_platinum.push(event);
        }
    }

    non_platinum.extend(platinum);
    non_platinum
}

pub fn sync_local_emulator_trophies(
    install_dir: &Path,
    trophies_dir: &Path,
    game_id: &str,
    steam_app_id: Option<u64>,
) -> Result<Vec<TrophyUnlockedEvent>, SavesError> {
    validate_game_id(game_id)?;

    let local_state = load_game_trophies(install_dir, trophies_dir, game_id)?;
    let has_official_schema = read_game_definitions(install_dir)?.is_some()
        || read_cached_trophy_definitions(trophies_dir, game_id)?.is_some();

    let files = discover_emulator_achievement_files(install_dir, steam_app_id);
    if files.is_empty() {
        return Ok(Vec::new());
    }

    let mut discovered: BTreeMap<String, Option<DateTime<Utc>>> = BTreeMap::new();
    for path in files {
        match parse_emulator_achievements(&path) {
            Ok(entries) => {
                for entry in entries {
                    if !entry.unlocked {
                        continue;
                    }
                    discovered
                        .entry(entry.id)
                        .and_modify(|existing| {
                            *existing = earliest_timestamp(*existing, entry.unlocked_at);
                        })
                        .or_insert(entry.unlocked_at);
                }
            }
            Err(err) => {
                tracing::warn!(
                    error = %err,
                    path = %path.display(),
                    "skipping unreadable emulator achievement file"
                );
            }
        }
    }

    if discovered.is_empty() {
        return Ok(Vec::new());
    }

    let now = Utc::now();
    let exact_def_ids: HashSet<&str> = local_state
        .definitions
        .iter()
        .map(|d| d.id.as_str())
        .collect();
    let lower_def_map: HashMap<String, String> = local_state
        .definitions
        .iter()
        .map(|d| (d.id.to_ascii_lowercase(), d.id.clone()))
        .collect();

    let mut remote_definitions = Vec::new();
    let mut remote_progress = Vec::new();

    for (raw_id, unlocked_at) in discovered {
        let resolved_id = if exact_def_ids.contains(raw_id.as_str()) {
            Some(raw_id)
        } else if let Some(canonical) = lower_def_map.get(&raw_id.to_ascii_lowercase()) {
            Some(canonical.clone())
        } else if !has_official_schema {
            remote_definitions.push(fallback_definition_for_id(&raw_id));
            Some(raw_id)
        } else {
            None
        };

        if let Some(id) = resolved_id {
            remote_progress.push(TrophyProgress {
                id,
                unlocked: true,
                unlocked_at: Some(unlocked_at.unwrap_or(now)),
                progress_current: None,
                progress_target: None,
            });
        }
    }

    if remote_progress.is_empty() {
        return Ok(Vec::new());
    }

    let remote_state = GameTrophyState {
        game_id: game_id.to_string(),
        definitions: remote_definitions,
        progress: remote_progress,
    };

    let merged = merge_trophy_states(&local_state, &remote_state);
    let events = collect_newly_unlocked_events(&local_state, &merged, now);

    let store_path = trophies_dir.join(format!("{game_id}.json"));
    if !states_equivalent(&local_state, &merged) || !store_path.is_file() {
        save_game_trophies(trophies_dir, &merged)?;
    }

    Ok(events)
}

pub fn export_trophy_progress_bytes(
    trophies_dir: &Path,
    game_id: &str,
) -> Result<Vec<u8>, SavesError> {
    validate_game_id(game_id)?;

    let store_path = trophies_dir.join(format!("{game_id}.json"));
    let state = if store_path.is_file() {
        let raw = read_bounded_file(&store_path, MAX_TROPHY_WIRE_BYTES as u64)?;
        match serde_json::from_slice::<PersistedTrophyFile>(&raw)? {
            PersistedTrophyFile::FullState(mut st) => {
                st.game_id = game_id.to_string();
                st
            }
            PersistedTrophyFile::ProgressList(progress) => GameTrophyState {
                game_id: game_id.to_string(),
                definitions: read_cached_trophy_definitions(trophies_dir, game_id)?
                    .unwrap_or_default(),
                progress,
            },
        }
    } else {
        GameTrophyState {
            game_id: game_id.to_string(),
            definitions: read_cached_trophy_definitions(trophies_dir, game_id)?
                .unwrap_or_default(),
            progress: Vec::new(),
        }
    };

    let bytes = serde_json::to_vec(&state)?;
    if bytes.len() > MAX_TROPHY_WIRE_BYTES {
        return Err(SavesError::ArchiveTooLarge {
            limit_bytes: MAX_TROPHY_WIRE_BYTES as u64,
        });
    }
    Ok(bytes)
}

pub fn import_and_merge_trophy_progress(
    install_dir: &Path,
    trophies_dir: &Path,
    game_id: &str,
    remote_bytes: &[u8],
) -> Result<Vec<TrophyUnlockedEvent>, SavesError> {
    validate_game_id(game_id)?;

    if remote_bytes.len() > MAX_TROPHY_WIRE_BYTES {
        return Err(SavesError::ArchiveTooLarge {
            limit_bytes: MAX_TROPHY_WIRE_BYTES as u64,
        });
    }

    let remote_state = match serde_json::from_slice::<PersistedTrophyFile>(remote_bytes)? {
        PersistedTrophyFile::FullState(mut st) => {
            if !st.game_id.is_empty() && st.game_id != game_id {
                return Err(SavesError::InvalidGameId(st.game_id));
            }
            st.game_id = game_id.to_string();
            st
        }
        PersistedTrophyFile::ProgressList(progress) => GameTrophyState {
            game_id: game_id.to_string(),
            definitions: Vec::new(),
            progress,
        },
    };

    let local_state = load_game_trophies(install_dir, trophies_dir, game_id)?;
    let merged = merge_trophy_states(&local_state, &remote_state);
    let events = collect_newly_unlocked_events(&local_state, &merged, Utc::now());

    let store_path = trophies_dir.join(format!("{game_id}.json"));
    if !states_equivalent(&local_state, &merged) || !store_path.is_file() {
        save_game_trophies(trophies_dir, &merged)?;
    }

    Ok(events)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use tempfile::tempdir;
    use tokio::time::{Duration, timeout};

    fn sample_definitions() -> Vec<TrophyDefinition> {
        vec![
            TrophyDefinition {
                id: "first_step".to_string(),
                title: "First Step".to_string(),
                description: "Complete tutorial".to_string(),
                tier: TrophyTier::Bronze,
                hidden: false,
                icon_path: Some("icons/bronze.png".to_string()),
                icon_url: None,
                icon_gray_url: None,
                global_rarity_percent: None,
            },
            TrophyDefinition {
                id: "boss_slayer".to_string(),
                title: "Boss Slayer".to_string(),
                description: "Defeat the first boss".to_string(),
                tier: TrophyTier::Silver,
                hidden: false,
                icon_path: None,
                icon_url: None,
                icon_gray_url: None,
                global_rarity_percent: None,
            },
            TrophyDefinition {
                id: "speedrun".to_string(),
                title: "Lightning".to_string(),
                description: "Finish under 1 hour".to_string(),
                tier: TrophyTier::Gold,
                hidden: true,
                icon_path: None,
                icon_url: None,
                icon_gray_url: None,
                global_rarity_percent: None,
            },
            TrophyDefinition {
                id: "master".to_string(),
                title: "True Master".to_string(),
                description: "Unlock all trophies".to_string(),
                tier: TrophyTier::Platinum,
                hidden: false,
                icon_path: None,
                icon_url: None,
                icon_gray_url: None,
                global_rarity_percent: None,
            },
        ]
    }

    #[test]
    fn load_unlock_and_platinum_auto_award() {
        let dir = tempdir().unwrap();
        let install_dir = dir.path().join("game");
        let store_dir = dir.path().join("store");
        fs::create_dir_all(&install_dir).unwrap();

        fs::write(
            install_dir.join("peerdeck-trophies.json"),
            serde_json::to_vec_pretty(&sample_definitions()).unwrap(),
        )
        .unwrap();

        let mut state = load_game_trophies(&install_dir, &store_dir, "celeste").unwrap();
        assert_eq!(state.definitions.len(), 4);
        assert_eq!(state.progress.len(), 4);
        assert_eq!(summarize_trophies(&state).unlocked, 0);

        let t1 = Utc.with_ymd_and_hms(2026, 1, 10, 12, 0, 0).unwrap();
        let ev1 = unlock_trophy(&store_dir, &mut state, "first_step", t1).unwrap();
        assert_eq!(ev1.len(), 1);
        assert_eq!(ev1[0].trophy.id, "first_step");

        let ev_dup = unlock_trophy(&store_dir, &mut state, "first_step", t1).unwrap();
        assert!(ev_dup.is_empty());

        let t2 = Utc.with_ymd_and_hms(2026, 1, 10, 13, 0, 0).unwrap();
        let ev2 = unlock_trophy(&store_dir, &mut state, "boss_slayer", t2).unwrap();
        assert_eq!(ev2.len(), 1);
        assert!(!summarize_trophies(&state).platinum);

        let t3 = Utc.with_ymd_and_hms(2026, 1, 10, 14, 0, 0).unwrap();
        let ev3 = unlock_trophy(&store_dir, &mut state, "speedrun", t3).unwrap();
        assert_eq!(ev3.len(), 2);
        assert_eq!(ev3[0].trophy.id, "speedrun");
        assert_eq!(ev3[1].trophy.id, "master");
        assert_eq!(ev3[1].trophy.tier, TrophyTier::Platinum);

        let summary = summarize_trophies(&state);
        assert_eq!(summary.total, 4);
        assert_eq!(summary.unlocked, 4);
        assert_eq!(summary.bronze, 1);
        assert_eq!(summary.silver, 1);
        assert_eq!(summary.gold, 1);
        assert!(summary.platinum);
        assert!((summary.completion_percent - 100.0).abs() < f64::EPSILON);

        let reloaded = load_game_trophies(&install_dir, &store_dir, "celeste").unwrap();
        assert_eq!(reloaded, state);
    }

    #[test]
    fn load_supports_achievements_json_wrapper() {
        let dir = tempdir().unwrap();
        let install_dir = dir.path().join("game");
        let store_dir = dir.path().join("store");
        fs::create_dir_all(&install_dir).unwrap();

        let wrapped = serde_json::json!({
            "achievements": sample_definitions()
        });
        fs::write(
            install_dir.join("achievements.json"),
            serde_json::to_vec(&wrapped).unwrap(),
        )
        .unwrap();

        let state = load_game_trophies(&install_dir, &store_dir, "hades").unwrap();
        assert_eq!(state.definitions.len(), 4);
    }

    #[test]
    fn crdt_merge_is_commutative_and_preserves_earliest_and_max_progress() {
        let defs = sample_definitions();
        let t_early = Utc.with_ymd_and_hms(2026, 1, 1, 10, 0, 0).unwrap();
        let t_late = Utc.with_ymd_and_hms(2026, 1, 5, 18, 30, 0).unwrap();

        let local = GameTrophyState {
            game_id: "hades".to_string(),
            definitions: defs.clone(),
            progress: vec![
                TrophyProgress {
                    id: "first_step".to_string(),
                    unlocked: true,
                    unlocked_at: Some(t_late),
                    progress_current: Some(10),
                    progress_target: Some(10),
                },
                TrophyProgress {
                    id: "boss_slayer".to_string(),
                    unlocked: false,
                    unlocked_at: None,
                    progress_current: Some(3),
                    progress_target: Some(10),
                },
                TrophyProgress {
                    id: "speedrun".to_string(),
                    unlocked: true,
                    unlocked_at: Some(t_early),
                    progress_current: None,
                    progress_target: None,
                },
            ],
        };

        let remote = GameTrophyState {
            game_id: "hades".to_string(),
            definitions: defs,
            progress: vec![
                TrophyProgress {
                    id: "first_step".to_string(),
                    unlocked: true,
                    unlocked_at: Some(t_early),
                    progress_current: Some(10),
                    progress_target: Some(10),
                },
                TrophyProgress {
                    id: "boss_slayer".to_string(),
                    unlocked: false,
                    unlocked_at: None,
                    progress_current: Some(7),
                    progress_target: Some(10),
                },
                TrophyProgress {
                    id: "speedrun".to_string(),
                    unlocked: false,
                    unlocked_at: None,
                    progress_current: None,
                    progress_target: None,
                },
            ],
        };

        let merged_lr = merge_trophy_states(&local, &remote);
        let merged_rl = merge_trophy_states(&remote, &local);
        assert_eq!(merged_lr, merged_rl);

        let p_first = merged_lr.progress.iter().find(|p| p.id == "first_step").unwrap();
        assert!(p_first.unlocked);
        assert_eq!(p_first.unlocked_at, Some(t_early));

        let p_boss = merged_lr.progress.iter().find(|p| p.id == "boss_slayer").unwrap();
        assert!(!p_boss.unlocked);
        assert_eq!(p_boss.progress_current, Some(7));

        let p_speed = merged_lr.progress.iter().find(|p| p.id == "speedrun").unwrap();
        assert!(p_speed.unlocked);
        assert_eq!(p_speed.unlocked_at, Some(t_early));
    }

    #[tokio::test]
    async fn watcher_detects_trigger_file_and_emits_unlock_event() {
        let dir = tempdir().unwrap();
        let install_dir = dir.path().join("game");
        let store_dir = dir.path().join("store");
        fs::create_dir_all(&install_dir).unwrap();

        fs::write(
            install_dir.join("peerdeck-trophies.json"),
            serde_json::to_vec(&sample_definitions()).unwrap(),
        )
        .unwrap();

        let state = load_game_trophies(&install_dir, &store_dir, "celeste").unwrap();
        let shared = Arc::new(Mutex::new(state));
        let trigger_path = install_dir.join("peerdeck-trophies-trigger.json");

        let (_watcher, mut rx) =
            watch_trophy_trigger_file(trigger_path.clone(), store_dir, Arc::clone(&shared))
                .unwrap();

        tokio::time::sleep(Duration::from_millis(100)).await;
        fs::write(&trigger_path, br#"{"unlocked":["first_step"]}"#).unwrap();

        let event = timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("watcher timed out")
            .expect("channel closed");
        assert_eq!(event.game_id, "celeste");
        assert_eq!(event.trophy.id, "first_step");
    }

    #[test]
    fn crdt_merge_is_associative_idempotent_and_awards_platinum() {
        let defs = sample_definitions();
        let mut reversed_defs = defs.clone();
        reversed_defs.reverse();

        let t1 = Utc.with_ymd_and_hms(2026, 2, 1, 10, 0, 0).unwrap();
        let t2 = Utc.with_ymd_and_hms(2026, 2, 2, 10, 0, 0).unwrap();
        let t3 = Utc.with_ymd_and_hms(2026, 2, 3, 10, 0, 0).unwrap();
        let t4 = Utc.with_ymd_and_hms(2026, 2, 4, 10, 0, 0).unwrap();

        let peer_a = GameTrophyState {
            game_id: "celeste".to_string(),
            definitions: defs.clone(),
            progress: vec![
                TrophyProgress {
                    id: "first_step".to_string(),
                    unlocked: true,
                    unlocked_at: Some(t1),
                    progress_current: None,
                    progress_target: None,
                },
                TrophyProgress {
                    id: "boss_slayer".to_string(),
                    unlocked: true,
                    unlocked_at: Some(t2),
                    progress_current: None,
                    progress_target: None,
                },
            ],
        };

        let peer_b = GameTrophyState {
            game_id: "celeste".to_string(),
            definitions: reversed_defs,
            progress: vec![TrophyProgress {
                id: "speedrun".to_string(),
                unlocked: true,
                unlocked_at: Some(t4),
                progress_current: None,
                progress_target: None,
            }],
        };

        let peer_c = GameTrophyState {
            game_id: "celeste".to_string(),
            definitions: defs,
            progress: vec![TrophyProgress {
                id: "speedrun".to_string(),
                unlocked: true,
                unlocked_at: Some(t3),
                progress_current: None,
                progress_target: None,
            }],
        };

        let ab = merge_trophy_states(&peer_a, &peer_b);
        let ba = merge_trophy_states(&peer_b, &peer_a);
        assert_eq!(ab, ba);
        assert_eq!(merge_trophy_states(&ab, &ab), ab);

        let plat_ab = ab.progress.iter().find(|p| p.id == "master").unwrap();
        assert!(plat_ab.unlocked);
        assert_eq!(plat_ab.unlocked_at, Some(t4));

        let ab_c = merge_trophy_states(&ab, &peer_c);
        let a_bc = merge_trophy_states(&peer_a, &merge_trophy_states(&peer_b, &peer_c));
        assert_eq!(ab_c, a_bc);
        assert_eq!(merge_trophy_states(&ab_c, &ab_c), ab_c);

        let plat_abc = ab_c.progress.iter().find(|p| p.id == "master").unwrap();
        assert!(plat_abc.unlocked);
        assert_eq!(plat_abc.unlocked_at, Some(t3));
    }

    #[tokio::test]
    async fn watcher_clean_shutdown_closes_channel_and_stops_processing() {
        let dir = tempdir().unwrap();
        let install_dir = dir.path().join("game");
        let store_dir = dir.path().join("store");
        fs::create_dir_all(&install_dir).unwrap();

        fs::write(
            install_dir.join("peerdeck-trophies.json"),
            serde_json::to_vec(&sample_definitions()).unwrap(),
        )
        .unwrap();

        let state = load_game_trophies(&install_dir, &store_dir, "celeste").unwrap();
        let shared = Arc::new(Mutex::new(state));
        let trigger_path = install_dir.join("peerdeck-trophies-trigger.json");

        let (watcher, mut rx) =
            watch_trophy_trigger_file(trigger_path.clone(), store_dir, Arc::clone(&shared))
                .unwrap();

        watcher.stop();

        let closed = timeout(Duration::from_secs(2), rx.recv())
            .await
            .expect("channel did not close on stop");
        assert!(closed.is_none());

        fs::write(&trigger_path, br#"{"unlocked":["first_step"]}"#).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let guard = shared.lock().unwrap();
        assert_eq!(summarize_trophies(&guard).unlocked, 0);
    }

    #[test]
    fn trophies_reject_unsafe_game_id() {
        let dir = tempdir().unwrap();
        let install_dir = dir.path().join("game");
        let store_dir = dir.path().join("store");
        fs::create_dir_all(&install_dir).unwrap();

        assert!(matches!(
            load_game_trophies(&install_dir, &store_dir, "../escape").unwrap_err(),
            SavesError::InvalidGameId(_)
        ));
        let bad_state = GameTrophyState {
            game_id: "CON".to_string(),
            definitions: Vec::new(),
            progress: Vec::new(),
        };
        assert!(matches!(
            save_game_trophies(&store_dir, &bad_state).unwrap_err(),
            SavesError::InvalidGameId(_)
        ));
    }

    #[test]
    fn parses_goldberg_json_object_and_array_formats() {
        let dir = tempdir().unwrap();

        let obj_path = dir.path().join("achievements.json");
        let obj_payload = serde_json::json!({
            "ACH_WIN": { "earned": true, "earned_time": 1_700_000_000_i64 },
            "ACH_SECRET": { "unlocked": true, "timestamp": 1_700_000_120_i64 },
            "ACH_LOCKED": { "earned": false, "earned_time": 0 }
        });
        fs::write(&obj_path, serde_json::to_vec(&obj_payload).unwrap()).unwrap();

        let parsed_obj = parse_emulator_achievements(&obj_path).unwrap();
        assert_eq!(parsed_obj.len(), 3);

        let win = parsed_obj.iter().find(|a| a.id == "ACH_WIN").unwrap();
        assert!(win.unlocked);
        assert_eq!(
            win.unlocked_at,
            DateTime::from_timestamp(1_700_000_000, 0)
        );

        let secret = parsed_obj.iter().find(|a| a.id == "ACH_SECRET").unwrap();
        assert!(secret.unlocked);
        assert_eq!(
            secret.unlocked_at,
            DateTime::from_timestamp(1_700_000_120, 0)
        );

        let locked = parsed_obj.iter().find(|a| a.id == "ACH_LOCKED").unwrap();
        assert!(!locked.unlocked);
        assert_eq!(locked.unlocked_at, None);

        let arr_path = dir.path().join("array_achievements.json");
        let arr_payload = serde_json::json!([
            { "name": "ACH_FIRST", "achieved": 1, "unlock_time": 1_700_000_200_i64 },
            { "id": "ACH_SECOND", "unlocked": "true", "unlocktime": 1_700_000_300_i64 },
            { "name": "ACH_THIRD", "achieved": 0, "unlock_time": 0 }
        ]);
        fs::write(&arr_path, serde_json::to_vec(&arr_payload).unwrap()).unwrap();

        let parsed_arr = parse_emulator_achievements(&arr_path).unwrap();
        assert_eq!(parsed_arr.len(), 3);

        let first = parsed_arr.iter().find(|a| a.id == "ACH_FIRST").unwrap();
        assert!(first.unlocked);
        assert_eq!(
            first.unlocked_at,
            DateTime::from_timestamp(1_700_000_200, 0)
        );

        let second = parsed_arr.iter().find(|a| a.id == "ACH_SECOND").unwrap();
        assert!(second.unlocked);
        assert_eq!(
            second.unlocked_at,
            DateTime::from_timestamp(1_700_000_300, 0)
        );

        let third = parsed_arr.iter().find(|a| a.id == "ACH_THIRD").unwrap();
        assert!(!third.unlocked);
        assert_eq!(third.unlocked_at, None);

        let oversized_path = dir.path().join("oversized.json");
        fs::write(
            &oversized_path,
            vec![b' '; (MAX_EMULATOR_ACHIEVEMENT_FILE_BYTES as usize) + 1],
        )
        .unwrap();
        assert!(matches!(
            parse_emulator_achievements(&oversized_path).unwrap_err(),
            SavesError::ArchiveTooLarge {
                limit_bytes: MAX_EMULATOR_ACHIEVEMENT_FILE_BYTES
            }
        ));
    }

    #[test]
    fn parses_ini_rune_codex_and_flat_achievement_formats() {
        let dir = tempdir().unwrap();

        let ini_path = dir.path().join("achievements.ini");
        let ini_content = "\u{feff}; RUNE / CODEX style\r\n\
            [ACH_RUNE]\r\n\
            Achieved=1\r\n\
            UnlockTime=1700001000\r\n\
            \r\n\
            [ACH_TENOKE]\r\n\
            Unlocked=true\r\n\
            Time=1700002000\r\n\
            \r\n\
            [ACH_ONLINEFIX]\r\n\
            State=1\r\n\
            UnlockTime=1700003000\r\n\
            \r\n\
            [ACH_LOCKED]\r\n\
            Achieved=0\r\n\
            UnlockTime=0\r\n\
            \r\n\
            [SteamAchievements]\r\n\
            Count=3\r\n\
            ACH_FLAT_ONE=1\r\n\
            ACH_FLAT_TWO=true\r\n\
            ACH_FLAT_ZERO=0\r\n";
        fs::write(&ini_path, ini_content).unwrap();

        let parsed = parse_emulator_achievements(&ini_path).unwrap();
        assert_eq!(parsed.len(), 7);
        assert!(parsed.iter().all(|a| !a.id.eq_ignore_ascii_case("count")));

        let rune = parsed.iter().find(|a| a.id == "ACH_RUNE").unwrap();
        assert!(rune.unlocked);
        assert_eq!(
            rune.unlocked_at,
            DateTime::from_timestamp(1_700_001_000, 0)
        );

        let tenoke = parsed.iter().find(|a| a.id == "ACH_TENOKE").unwrap();
        assert!(tenoke.unlocked);
        assert_eq!(
            tenoke.unlocked_at,
            DateTime::from_timestamp(1_700_002_000, 0)
        );

        let online_fix = parsed.iter().find(|a| a.id == "ACH_ONLINEFIX").unwrap();
        assert!(online_fix.unlocked);
        assert_eq!(
            online_fix.unlocked_at,
            DateTime::from_timestamp(1_700_003_000, 0)
        );

        let locked = parsed.iter().find(|a| a.id == "ACH_LOCKED").unwrap();
        assert!(!locked.unlocked);
        assert_eq!(locked.unlocked_at, None);

        let flat_one = parsed.iter().find(|a| a.id == "ACH_FLAT_ONE").unwrap();
        assert!(flat_one.unlocked);
        assert_eq!(flat_one.unlocked_at, None);

        let flat_two = parsed.iter().find(|a| a.id == "ACH_FLAT_TWO").unwrap();
        assert!(flat_two.unlocked);

        let flat_zero = parsed.iter().find(|a| a.id == "ACH_FLAT_ZERO").unwrap();
        assert!(!flat_zero.unlocked);
    }

    #[test]
    fn hydrated_schema_and_emulator_sync_unlocks_trophies_and_auto_platinum() {
        let dir = tempdir().unwrap();
        let install_dir = dir.path().join("elden_game");
        let trophies_dir = dir.path().join("trophies");
        fs::create_dir_all(install_dir.join("steam_settings")).unwrap();
        fs::create_dir_all(install_dir.join("Profile")).unwrap();

        let schema = vec![
            TrophyDefinition {
                id: "ACH_INTRO".to_string(),
                title: "Awakened".to_string(),
                description: "Begin the journey".to_string(),
                tier: tier_from_rarity(62.4),
                hidden: false,
                icon_path: None,
                icon_url: Some("https://cdn.example/intro.jpg".to_string()),
                icon_gray_url: Some("https://cdn.example/intro_gray.jpg".to_string()),
                global_rarity_percent: Some(62.4),
            },
            TrophyDefinition {
                id: "ACH_LEGEND".to_string(),
                title: "True Legend".to_string(),
                description: "Defeat the final secret boss".to_string(),
                tier: tier_from_rarity(2.8),
                hidden: true,
                icon_path: None,
                icon_url: Some("https://cdn.example/legend.jpg".to_string()),
                icon_gray_url: Some("https://cdn.example/legend_gray.jpg".to_string()),
                global_rarity_percent: Some(2.8),
            },
            TrophyDefinition {
                id: "ACH_PLATINUM".to_string(),
                title: "Completionist".to_string(),
                description: "Earn every trophy".to_string(),
                tier: TrophyTier::Platinum,
                hidden: false,
                icon_path: None,
                icon_url: Some("https://cdn.example/plat.jpg".to_string()),
                icon_gray_url: None,
                global_rarity_percent: Some(1.1),
            },
        ];

        save_cached_trophy_definitions(&trophies_dir, "elden_ring", &schema).unwrap();
        assert!(trophies_dir.join("elden_ring.schema.json").is_file());
        assert!(matches!(
            save_cached_trophy_definitions(&trophies_dir, "../bad", &schema).unwrap_err(),
            SavesError::InvalidGameId(_)
        ));

        let loaded = load_game_trophies(&install_dir, &trophies_dir, "elden_ring").unwrap();
        assert_eq!(loaded.definitions.len(), 3);
        assert_eq!(loaded.definitions[0].tier, TrophyTier::Bronze);
        assert_eq!(loaded.definitions[1].tier, TrophyTier::Gold);
        assert_eq!(loaded.definitions[1].global_rarity_percent, Some(2.8));

        let goldberg_file = install_dir.join("steam_settings").join("achievements.json");
        fs::write(
            &goldberg_file,
            serde_json::to_vec(&serde_json::json!({
                "ACH_INTRO": { "earned": true, "earned_time": 1_710_000_000_i64 }
            }))
            .unwrap(),
        )
        .unwrap();

        let first_events =
            sync_local_emulator_trophies(&install_dir, &trophies_dir, "elden_ring", None).unwrap();
        assert_eq!(first_events.len(), 1);
        assert_eq!(first_events[0].trophy.id, "ACH_INTRO");
        assert_eq!(
            first_events[0].unlocked_at,
            DateTime::from_timestamp(1_710_000_000, 0).unwrap()
        );

        let repeat_events =
            sync_local_emulator_trophies(&install_dir, &trophies_dir, "elden_ring", None).unwrap();
        assert!(repeat_events.is_empty());

        let ini_file = install_dir.join("Profile").join("stats.ini");
        fs::write(
            &ini_file,
            "[ACH_LEGEND]\nAchieved=1\nUnlockTime=1710000500\n",
        )
        .unwrap();

        let second_events =
            sync_local_emulator_trophies(&install_dir, &trophies_dir, "elden_ring", None).unwrap();
        assert_eq!(second_events.len(), 2);
        assert_eq!(second_events[0].trophy.id, "ACH_LEGEND");
        assert_eq!(second_events[1].trophy.id, "ACH_PLATINUM");
        assert_eq!(second_events[1].trophy.tier, TrophyTier::Platinum);

        fs::remove_file(&goldberg_file).unwrap();
        fs::remove_file(&ini_file).unwrap();
        let after_removal = load_game_trophies(&install_dir, &trophies_dir, "elden_ring").unwrap();
        let summary = summarize_trophies(&after_removal);
        assert_eq!(summary.unlocked, 3);
        assert!(summary.platinum);

        let fallback_install = dir.path().join("no_schema_game");
        let fallback_store = dir.path().join("no_schema_store");
        fs::create_dir_all(&fallback_install).unwrap();
        fs::write(
            fallback_install.join("achievements.json"),
            serde_json::to_vec(&serde_json::json!({
                "ACH_DISCOVERED_ONE": { "earned": true, "earned_time": 1_720_000_000_i64 }
            }))
            .unwrap(),
        )
        .unwrap();

        let fallback_loaded =
            load_game_trophies(&fallback_install, &fallback_store, "indie_zero").unwrap();
        assert_eq!(fallback_loaded.definitions.len(), 1);
        assert_eq!(fallback_loaded.definitions[0].id, "ACH_DISCOVERED_ONE");
        assert_eq!(fallback_loaded.definitions[0].title, "Discovered One");
    }

    #[test]
    fn p2p_trophy_crdt_export_import_merge_is_monotonic() {
        let dir = tempdir().unwrap();
        let install_a = dir.path().join("peer_a_install");
        let store_a = dir.path().join("peer_a_store");
        let install_b = dir.path().join("peer_b_install");
        let store_b = dir.path().join("peer_b_store");
        fs::create_dir_all(&install_a).unwrap();
        fs::create_dir_all(&install_b).unwrap();

        let defs = vec![
            TrophyDefinition {
                id: "ach_one".to_string(),
                title: "One".to_string(),
                description: "First".to_string(),
                tier: TrophyTier::Bronze,
                hidden: false,
                icon_path: None,
                icon_url: None,
                icon_gray_url: None,
                global_rarity_percent: Some(50.0),
            },
            TrophyDefinition {
                id: "ach_two".to_string(),
                title: "Two".to_string(),
                description: "Second".to_string(),
                tier: TrophyTier::Gold,
                hidden: false,
                icon_path: None,
                icon_url: None,
                icon_gray_url: None,
                global_rarity_percent: Some(3.0),
            },
            TrophyDefinition {
                id: "ach_plat".to_string(),
                title: "Platinum".to_string(),
                description: "All done".to_string(),
                tier: TrophyTier::Platinum,
                hidden: false,
                icon_path: None,
                icon_url: None,
                icon_gray_url: None,
                global_rarity_percent: Some(1.0),
            },
        ];

        save_cached_trophy_definitions(&store_a, "hades2", &defs).unwrap();
        save_cached_trophy_definitions(&store_b, "hades2", &defs).unwrap();

        let t1 = Utc.with_ymd_and_hms(2026, 3, 1, 10, 0, 0).unwrap();
        let t2 = Utc.with_ymd_and_hms(2026, 3, 2, 12, 0, 0).unwrap();

        let mut state_a = load_game_trophies(&install_a, &store_a, "hades2").unwrap();
        unlock_trophy(&store_a, &mut state_a, "ach_one", t1).unwrap();

        let mut state_b = load_game_trophies(&install_b, &store_b, "hades2").unwrap();
        unlock_trophy(&store_b, &mut state_b, "ach_two", t2).unwrap();

        let bytes_a = export_trophy_progress_bytes(&store_a, "hades2").unwrap();
        let bytes_b = export_trophy_progress_bytes(&store_b, "hades2").unwrap();

        let new_on_a =
            import_and_merge_trophy_progress(&install_a, &store_a, "hades2", &bytes_b).unwrap();
        assert_eq!(new_on_a.len(), 2);
        assert_eq!(new_on_a[0].trophy.id, "ach_two");
        assert_eq!(new_on_a[1].trophy.id, "ach_plat");

        let repeat_on_a =
            import_and_merge_trophy_progress(&install_a, &store_a, "hades2", &bytes_b).unwrap();
        assert!(repeat_on_a.is_empty());

        let new_on_b =
            import_and_merge_trophy_progress(&install_b, &store_b, "hades2", &bytes_a).unwrap();
        assert_eq!(new_on_b.len(), 2);
        assert_eq!(new_on_b[0].trophy.id, "ach_one");
        assert_eq!(new_on_b[1].trophy.id, "ach_plat");

        let final_a = load_game_trophies(&install_a, &store_a, "hades2").unwrap();
        let final_b = load_game_trophies(&install_b, &store_b, "hades2").unwrap();
        assert!(states_equivalent(&final_a, &final_b));
        assert!(summarize_trophies(&final_a).platinum);

        let empty_peer = GameTrophyState {
            game_id: "hades2".to_string(),
            definitions: defs,
            progress: Vec::new(),
        };
        let empty_bytes = serde_json::to_vec(&empty_peer).unwrap();
        let monotonic_check =
            import_and_merge_trophy_progress(&install_a, &store_a, "hades2", &empty_bytes)
                .unwrap();
        assert!(monotonic_check.is_empty());
        let still_full = load_game_trophies(&install_a, &store_a, "hades2").unwrap();
        assert_eq!(summarize_trophies(&still_full).unlocked, 3);

        let oversized = vec![b' '; MAX_TROPHY_WIRE_BYTES + 1];
        assert!(matches!(
            import_and_merge_trophy_progress(&install_a, &store_a, "hades2", &oversized)
                .unwrap_err(),
            SavesError::ArchiveTooLarge {
                limit_bytes: 4_194_304
            }
        ));
    }

    #[test]
    fn tier_from_rarity_maps_ps5_tiers_accurately() {
        assert_eq!(tier_from_rarity(0.0), TrophyTier::Gold);
        assert_eq!(tier_from_rarity(0.4), TrophyTier::Gold);
        assert_eq!(tier_from_rarity(4.99), TrophyTier::Gold);
        assert_eq!(tier_from_rarity(5.0), TrophyTier::Silver);
        assert_eq!(tier_from_rarity(12.5), TrophyTier::Silver);
        assert_eq!(tier_from_rarity(19.99), TrophyTier::Silver);
        assert_eq!(tier_from_rarity(20.0), TrophyTier::Bronze);
        assert_eq!(tier_from_rarity(68.2), TrophyTier::Bronze);
        assert_eq!(tier_from_rarity(100.0), TrophyTier::Bronze);
        assert_eq!(tier_from_rarity(f64::NAN), TrophyTier::Bronze);
    }
}
