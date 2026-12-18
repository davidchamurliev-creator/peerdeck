use crate::saves::{SavesError, atomic_write_file, parent_dir_for_sibling, validate_game_id};
use chrono::{DateTime, Utc};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

const MAX_TRIGGER_FILE_BYTES: u64 = 16 * 1024 * 1024;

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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrophyDefinition {
    pub id: String,
    pub title: String,
    pub description: String,
    pub tier: TrophyTier,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub icon_path: Option<String>,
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrophyUnlockedEvent {
    pub game_id: String,
    pub trophy: TrophyDefinition,
    pub unlocked_at: DateTime<Utc>,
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

fn read_definitions_file(path: &Path) -> Result<Vec<TrophyDefinition>, SavesError> {
    let raw = fs::read(path)?;
    let parsed: DefinitionsFileFormat = serde_json::from_slice(&raw)?;
    Ok(match parsed {
        DefinitionsFileFormat::List(list) => list,
        DefinitionsFileFormat::WrappedTrophies { trophies } => trophies,
        DefinitionsFileFormat::WrappedAchievements { achievements } => achievements,
        DefinitionsFileFormat::WrappedDefinitions { definitions } => definitions,
    })
}

fn read_game_definitions(game_install_dir: &Path) -> Result<Option<Vec<TrophyDefinition>>, SavesError> {
    for candidate in ["peerdeck-trophies.json", "achievements.json"] {
        let path = game_install_dir.join(candidate);
        if path.is_file() {
            return Ok(Some(read_definitions_file(&path)?));
        }
    }
    Ok(None)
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

    let store_path = trophy_store_dir.join(format!("{game_id}.json"));
    let (stored_defs, stored_progress) = if store_path.is_file() {
        let raw = fs::read(&store_path)?;
        match serde_json::from_slice::<PersistedTrophyFile>(&raw)? {
            PersistedTrophyFile::FullState(st) => (st.definitions, st.progress),
            PersistedTrophyFile::ProgressList(prog) => (Vec::new(), prog),
        }
    } else {
        (Vec::new(), Vec::new())
    };

    let raw_definitions = install_defs.unwrap_or(stored_defs);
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

fn merge_definition_pair(a: &TrophyDefinition, b: &TrophyDefinition) -> TrophyDefinition {
    let pick_b = (
        b.icon_path.is_some(),
        b.description.len(),
        b.title.len(),
        &b.title,
        &b.description,
        &b.icon_path,
        b.hidden,
    ) > (
        a.icon_path.is_some(),
        a.description.len(),
        a.title.len(),
        &a.title,
        &a.description,
        &a.icon_path,
        a.hidden,
    );
    if pick_b { b.clone() } else { a.clone() }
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
            },
            TrophyDefinition {
                id: "boss_slayer".to_string(),
                title: "Boss Slayer".to_string(),
                description: "Defeat the first boss".to_string(),
                tier: TrophyTier::Silver,
                hidden: false,
                icon_path: None,
            },
            TrophyDefinition {
                id: "speedrun".to_string(),
                title: "Lightning".to_string(),
                description: "Finish under 1 hour".to_string(),
                tier: TrophyTier::Gold,
                hidden: true,
                icon_path: None,
            },
            TrophyDefinition {
                id: "master".to_string(),
                title: "True Master".to_string(),
                description: "Unlock all trophies".to_string(),
                tier: TrophyTier::Platinum,
                hidden: false,
                icon_path: None,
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
}
