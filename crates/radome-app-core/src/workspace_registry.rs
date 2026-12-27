//! Multi-workspace registry: recent workspace list, persistence, and last-active restore.
//!
//! The registry is a small JSON document stored in the user's config directory
//! (overridable with `RADOME_WORKSPACE_REGISTRY`). All persistence is best-effort so
//! workspace operations never fail because the registry file is missing or unreadable.

use std::path::{Path, PathBuf};

use radome_core::{WORKSPACE_META_DIR, WorkspaceConfig, read_yaml};
use serde::{Deserialize, Serialize};

use crate::{AppCoreState, WorkspaceConfigDto};

const REGISTRY_SCHEMA_VERSION: u32 = 1;
const MAX_REGISTRY_ENTRIES: usize = 20;
const REGISTRY_ENV_VAR: &str = "RADOME_WORKSPACE_REGISTRY";
const GLOBAL_ENV_PATH_VAR: &str = "RADOME_GLOBAL_ENV_PATH";

/// One workspace entry returned to the frontend.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceEntryDto {
    pub path: String,
    pub name: String,
    pub available: bool,
}

/// Current workspace plus the recent workspace list.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceListDto {
    pub active_path: Option<String>,
    pub current: Option<WorkspaceConfigDto>,
    pub workspaces: Vec<WorkspaceEntryDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WorkspaceRegistryEntry {
    path: String,
    name: String,
}

const fn default_registry_schema_version() -> u32 {
    REGISTRY_SCHEMA_VERSION
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WorkspaceRegistryFile {
    #[serde(default = "default_registry_schema_version")]
    schema_version: u32,
    #[serde(default)]
    active_path: Option<String>,
    #[serde(default)]
    workspaces: Vec<WorkspaceRegistryEntry>,
}

impl Default for WorkspaceRegistryFile {
    fn default() -> Self {
        Self {
            schema_version: REGISTRY_SCHEMA_VERSION,
            active_path: None,
            workspaces: Vec::new(),
        }
    }
}

/// Returns the default workspace registry file path.
///
/// `RADOME_WORKSPACE_REGISTRY` (a full file path) overrides the platform location.
pub fn default_workspace_registry_path() -> Option<PathBuf> {
    if let Some(value) = std::env::var_os(REGISTRY_ENV_VAR)
        && !value.is_empty()
    {
        return Some(PathBuf::from(value));
    }
    platform_default_workspace_registry_path()
}

/// Returns the default persistent global environment file path (`<data_dir>/global-env.yaml`).
///
/// `RADOME_GLOBAL_ENV_PATH` overrides the platform location.
pub fn default_global_env_path() -> Option<PathBuf> {
    if let Some(value) = std::env::var_os(GLOBAL_ENV_PATH_VAR)
        && !value.is_empty()
    {
        return Some(PathBuf::from(value));
    }
    let parent = platform_default_workspace_registry_path()?
        .parent()?
        .to_path_buf();
    Some(parent.join("global-env.yaml"))
}

#[cfg(target_os = "windows")]
fn platform_default_workspace_registry_path() -> Option<PathBuf> {
    let app_data = std::env::var_os("APPDATA")?;
    if app_data.is_empty() {
        return None;
    }
    Some(
        PathBuf::from(app_data)
            .join("Radome")
            .join("workspaces.json"),
    )
}

#[cfg(target_os = "macos")]
fn platform_default_workspace_registry_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    if home.is_empty() {
        return None;
    }
    Some(
        PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("Radome")
            .join("workspaces.json"),
    )
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn platform_default_workspace_registry_path() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(xdg).join("radome").join("workspaces.json"));
    }
    let home = std::env::var_os("HOME").filter(|value| !value.is_empty())?;
    Some(
        PathBuf::from(home)
            .join(".config")
            .join("radome")
            .join("workspaces.json"),
    )
}

fn trim_trailing_separators(raw: &str) -> String {
    let trimmed = raw.trim_end_matches(['/', '\\']);
    if (trimmed.is_empty() && !raw.is_empty()) || trimmed.ends_with(':') {
        raw.to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn normalize_path_components(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            Component::RootDir => out.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => match out.components().next_back() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => out.push(".."),
            },
            Component::Normal(part) => out.push(part),
        }
    }
    out
}

pub(crate) fn workspace_path_string(root: &Path) -> String {
    match std::path::absolute(root) {
        Ok(absolute) => {
            let normalized = normalize_path_components(&absolute);
            trim_trailing_separators(&normalized.to_string_lossy())
        }
        Err(_) => root.to_string_lossy().trim().to_owned(),
    }
}

fn workspace_paths_match(left: &str, right: &str) -> bool {
    let left = left.trim();
    let right = right.trim();
    if left == right {
        return true;
    }
    if left.is_empty() || right.is_empty() {
        return false;
    }
    workspace_path_string(Path::new(left)) == workspace_path_string(Path::new(right))
}

fn fallback_entry_name(path: &str) -> String {
    let trimmed = path.trim().trim_end_matches(['/', '\\']);
    if let Some(name) = Path::new(trimmed)
        .file_name()
        .and_then(|name| name.to_str())
    {
        let name = name.trim();
        if !name.is_empty() {
            return name.to_owned();
        }
    }
    if trimmed.is_empty() {
        "Workspace".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn read_workspace_name(root: &Path) -> Option<String> {
    let ws_file = root.join(WORKSPACE_META_DIR).join("workspace.yaml");
    let config = read_yaml::<WorkspaceConfig>(&ws_file).ok()?;
    let name = config.name.trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_owned())
    }
}

fn load_registry(registry_path: &Path) -> WorkspaceRegistryFile {
    let Ok(raw) = std::fs::read_to_string(registry_path) else {
        return WorkspaceRegistryFile::default();
    };
    let Ok(parsed) = serde_json::from_str::<WorkspaceRegistryFile>(&raw) else {
        return WorkspaceRegistryFile::default();
    };
    if parsed.schema_version != REGISTRY_SCHEMA_VERSION {
        return WorkspaceRegistryFile::default();
    }

    let active_path = parsed
        .active_path
        .map(|path| path.trim().to_owned())
        .filter(|path| !path.is_empty());

    let mut workspaces: Vec<WorkspaceRegistryEntry> = Vec::new();
    for entry in parsed.workspaces {
        let path = entry.path.trim();
        if path.is_empty() {
            continue;
        }
        if workspaces
            .iter()
            .any(|existing| workspace_paths_match(&existing.path, path))
        {
            continue;
        }
        let stored_name = entry.name.trim();
        let name = if stored_name.is_empty() {
            fallback_entry_name(path)
        } else {
            stored_name.to_owned()
        };
        workspaces.push(WorkspaceRegistryEntry {
            path: path.to_owned(),
            name,
        });
        if workspaces.len() >= MAX_REGISTRY_ENTRIES {
            break;
        }
    }

    WorkspaceRegistryFile {
        schema_version: REGISTRY_SCHEMA_VERSION,
        active_path,
        workspaces,
    }
}

fn save_registry(registry_path: &Path, registry: &WorkspaceRegistryFile) -> Result<(), String> {
    let Some(parent) = registry_path.parent() else {
        return Err("workspace registry path has no parent directory".to_owned());
    };
    if !parent.as_os_str().is_empty() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let bytes = serde_json::to_vec_pretty(registry).map_err(|err| err.to_string())?;
    let file_name = registry_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("workspaces.json");
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let tmp_path = parent.join(format!("{file_name}.tmp-{}-{nanos}", std::process::id()));
    std::fs::write(&tmp_path, bytes).map_err(|err| err.to_string())?;
    if std::fs::rename(&tmp_path, registry_path).is_err() {
        // Windows cannot rename over an existing destination; replace it explicitly.
        let _ = std::fs::remove_file(registry_path);
        if let Err(err) = std::fs::rename(&tmp_path, registry_path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err.to_string());
        }
    }
    Ok(())
}

impl AppCoreState {
    pub fn set_workspace_registry_path(&self, path: Option<PathBuf>) -> Result<(), String> {
        let mut guard = self
            .workspace_registry_path
            .write()
            .map_err(|_| "failed to acquire workspace registry lock".to_owned())?;
        *guard = path;
        Ok(())
    }

    fn configured_registry_path(&self) -> Option<PathBuf> {
        self.workspace_registry_path
            .read()
            .ok()
            .and_then(|guard| guard.clone())
    }

    pub(crate) fn record_workspace_opened(&self, root: &Path) {
        let Some(registry_path) = self.configured_registry_path() else {
            return;
        };
        let entry_path = workspace_path_string(root);
        if entry_path.is_empty() {
            return;
        }

        let mut registry = load_registry(&registry_path);
        let existing_name = registry
            .workspaces
            .iter()
            .find(|entry| workspace_paths_match(&entry.path, &entry_path))
            .map(|entry| entry.name.clone());
        let name = read_workspace_name(root)
            .or(existing_name)
            .unwrap_or_else(|| fallback_entry_name(&entry_path));

        registry
            .workspaces
            .retain(|entry| !workspace_paths_match(&entry.path, &entry_path));
        registry.workspaces.insert(
            0,
            WorkspaceRegistryEntry {
                path: entry_path.clone(),
                name,
            },
        );
        registry.workspaces.truncate(MAX_REGISTRY_ENTRIES);
        registry.active_path = Some(entry_path);
        registry.schema_version = REGISTRY_SCHEMA_VERSION;
        let _ = save_registry(&registry_path, &registry);
    }

    pub fn list_workspaces(&self) -> Result<WorkspaceListDto, String> {
        let current_root = {
            let guard = self
                .workspace_root
                .read()
                .map_err(|_| "failed to acquire workspace lock".to_owned())?;
            guard.clone()
        };

        let mut active_path = None;
        let mut current = None;
        let mut current_name = None;
        if let Some(root) = &current_root {
            let root_path = workspace_path_string(root);
            active_path = Some(root_path.clone());
            let ws_file = root.join(WORKSPACE_META_DIR).join("workspace.yaml");
            if let Ok(config) = read_yaml::<WorkspaceConfig>(&ws_file) {
                current_name = Some(config.name.clone());
                current = Some(WorkspaceConfigDto {
                    schema_version: config.schema_version,
                    id: config.id,
                    name: config.name,
                    ai_policy: config.ai_policy,
                    description: config.description,
                    path: Some(root_path),
                });
            }
        }

        let mut workspaces = Vec::new();
        let mut active_registry_name: Option<String> = None;
        if let Some(registry_path) = self.configured_registry_path() {
            let registry = load_registry(&registry_path);
            for entry in registry.workspaces {
                let ws_file = Path::new(&entry.path)
                    .join(WORKSPACE_META_DIR)
                    .join("workspace.yaml");
                let parsed = if ws_file.is_file() {
                    read_yaml::<WorkspaceConfig>(&ws_file).ok()
                } else {
                    None
                };
                let available = parsed.is_some();
                let name = if available {
                    read_workspace_name(Path::new(&entry.path)).unwrap_or(entry.name)
                } else {
                    entry.name
                };
                if let Some(active) = active_path.as_deref()
                    && workspace_paths_match(&entry.path, active)
                {
                    active_registry_name = Some(name.clone());
                }
                workspaces.push(WorkspaceEntryDto {
                    path: entry.path,
                    name,
                    available,
                });
            }
        }

        if let Some(root_path) = active_path.clone() {
            let readable = current.is_some();
            let name = current_name
                .clone()
                .or(active_registry_name)
                .unwrap_or_else(|| fallback_entry_name(&root_path));
            workspaces.retain(|entry| !workspace_paths_match(&entry.path, &root_path));
            workspaces.insert(
                0,
                WorkspaceEntryDto {
                    path: root_path,
                    name,
                    available: readable,
                },
            );
            workspaces.truncate(MAX_REGISTRY_ENTRIES);
        }

        Ok(WorkspaceListDto {
            active_path,
            current,
            workspaces,
        })
    }

    pub fn remove_workspace_entry(&self, path: &str) -> Result<WorkspaceListDto, String> {
        let target = path.trim();
        let current_root = {
            let guard = self
                .workspace_root
                .read()
                .map_err(|_| "failed to acquire workspace lock".to_owned())?;
            guard.clone()
        };
        if let Some(root) = &current_root {
            let current_path = workspace_path_string(root);
            if workspace_paths_match(target, &current_path) {
                return Err("cannot remove the active workspace from the list".to_owned());
            }
        }

        if let Some(registry_path) = self.configured_registry_path() {
            let mut registry = load_registry(&registry_path);
            registry
                .workspaces
                .retain(|entry| !workspace_paths_match(&entry.path, target));
            if registry
                .active_path
                .as_deref()
                .is_some_and(|active| workspace_paths_match(active, target))
            {
                registry.active_path = None;
            }
            registry.schema_version = REGISTRY_SCHEMA_VERSION;
            save_registry(&registry_path, &registry)?;
        }

        self.list_workspaces()
    }

    pub fn restore_last_workspace(&self) -> Result<Option<WorkspaceConfigDto>, String> {
        let Some(registry_path) = self.configured_registry_path() else {
            return Ok(None);
        };
        let mut registry = load_registry(&registry_path);
        let Some(active_path) = registry.active_path.clone() else {
            return Ok(None);
        };
        let ws_file = Path::new(&active_path)
            .join(WORKSPACE_META_DIR)
            .join("workspace.yaml");
        if ws_file.is_file()
            && let Ok(config) = self.open_workspace(active_path)
        {
            return Ok(Some(config));
        }
        registry.active_path = None;
        let _ = save_registry(&registry_path, &registry);
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use radome_protocols::HttpEngine;
    use ulid::Ulid;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(label: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("radome-ws-registry-{label}-{}", Ulid::new()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn registry_state(base: &Path) -> (AppCoreState, PathBuf) {
        let spill = base.join("spill");
        std::fs::create_dir_all(&spill).unwrap();
        let state = AppCoreState::new(HttpEngine::new(spill).unwrap());
        let registry_path = base.join("config").join("workspaces.json");
        state
            .set_workspace_registry_path(Some(registry_path.clone()))
            .unwrap();
        (state, registry_path)
    }

    fn fresh_state(base: &Path, spill_name: &str, registry_path: &Path) -> AppCoreState {
        let spill = base.join(spill_name);
        std::fs::create_dir_all(&spill).unwrap();
        let state = AppCoreState::new(HttpEngine::new(spill).unwrap());
        state
            .set_workspace_registry_path(Some(registry_path.to_path_buf()))
            .unwrap();
        state
    }

    fn read_registry_json(registry_path: &Path) -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(registry_path).unwrap()).unwrap()
    }

    fn entry_names(list: &WorkspaceListDto) -> Vec<&str> {
        list.workspaces
            .iter()
            .map(|entry| entry.name.as_str())
            .collect()
    }

    #[test]
    fn disabled_registry_lists_empty_state_and_initializes_without_persisting() {
        let base = TestDir::new("disabled");
        let spill = base.path().join("spill");
        std::fs::create_dir_all(&spill).unwrap();
        let state = AppCoreState::new(HttpEngine::new(spill).unwrap());

        let empty = state.list_workspaces().unwrap();
        assert!(empty.active_path.is_none());
        assert!(empty.current.is_none());
        assert!(empty.workspaces.is_empty());
        let json = serde_json::to_value(&empty).unwrap();
        assert!(json.get("activePath").is_some());
        assert!(json["activePath"].is_null());
        assert!(json["current"].is_null());
        assert!(json["workspaces"].as_array().is_some_and(Vec::is_empty));
        assert!(state.restore_last_workspace().unwrap().is_none());

        let ws = base.path().join("alpha");
        state
            .init_workspace(ws.to_string_lossy().into_owned(), "Alpha")
            .unwrap();
        let expected = workspace_path_string(&ws);
        let list = state.list_workspaces().unwrap();
        assert_eq!(list.active_path.as_deref(), Some(expected.as_str()));
        let current = list.current.as_ref().unwrap();
        assert_eq!(current.name, "Alpha");
        assert_eq!(current.path.as_deref(), Some(expected.as_str()));
        assert_eq!(list.workspaces.len(), 1);
        assert_eq!(list.workspaces[0].path, expected);
        assert_eq!(list.workspaces[0].name, "Alpha");
        assert!(list.workspaces[0].available);
        assert!(!base.path().join("config").exists());
    }

    #[test]
    fn init_workspace_records_registry_and_lists_current() {
        let base = TestDir::new("init");
        let (state, registry_path) = registry_state(base.path());
        let ws = base.path().join("alpha");
        let expected = workspace_path_string(&ws);

        let raw = state
            .init_workspace(ws.to_string_lossy().into_owned(), "Alpha")
            .unwrap();
        assert!(raw.contains("\"name\":\"Alpha\""));

        let stored = read_registry_json(&registry_path);
        assert_eq!(stored["schema_version"].as_u64(), Some(1));
        assert_eq!(stored["active_path"].as_str(), Some(expected.as_str()));
        assert_eq!(
            stored["workspaces"][0]["path"].as_str(),
            Some(expected.as_str())
        );
        assert_eq!(stored["workspaces"][0]["name"].as_str(), Some("Alpha"));

        let list = state.list_workspaces().unwrap();
        assert_eq!(list.active_path.as_deref(), Some(expected.as_str()));
        let current = list.current.as_ref().unwrap();
        assert_eq!(current.name, "Alpha");
        assert_eq!(current.path.as_deref(), Some(expected.as_str()));
        assert_eq!(list.workspaces.len(), 1);
        assert_eq!(list.workspaces[0].path, expected);
        assert_eq!(list.workspaces[0].name, "Alpha");
        assert!(list.workspaces[0].available);

        let json = serde_json::to_value(&list).unwrap();
        assert_eq!(json["activePath"].as_str(), Some(expected.as_str()));
        assert!(json["workspaces"][0].get("available").is_some());
    }

    #[test]
    fn opening_second_workspace_orders_by_recency_and_switching_back() {
        let base = TestDir::new("recency");
        let (state, registry_path) = registry_state(base.path());
        let alpha = base.path().join("alpha");
        let beta = base.path().join("beta");
        let alpha_str = alpha.to_string_lossy().into_owned();
        let beta_str = beta.to_string_lossy().into_owned();
        let alpha_abs = workspace_path_string(&alpha);
        let beta_abs = workspace_path_string(&beta);

        state.init_workspace(alpha_str.clone(), "Alpha").unwrap();
        state.init_workspace(beta_str.clone(), "Beta").unwrap();

        let list = state.list_workspaces().unwrap();
        assert_eq!(list.active_path.as_deref(), Some(beta_abs.as_str()));
        assert_eq!(entry_names(&list), vec!["Beta", "Alpha"]);
        assert_eq!(list.workspaces[0].path, beta_abs);
        assert_eq!(list.workspaces[1].path, alpha_abs);
        assert_eq!(list.current.as_ref().unwrap().name, "Beta");
        let stored = read_registry_json(&registry_path);
        assert_eq!(stored["active_path"].as_str(), Some(beta_abs.as_str()));
        assert_eq!(
            stored["workspaces"][0]["path"].as_str(),
            Some(beta_abs.as_str())
        );

        let reopened = state.open_workspace(alpha_str.clone()).unwrap();
        assert_eq!(reopened.name, "Alpha");
        assert_eq!(reopened.path.as_deref(), Some(alpha_str.as_str()));
        let list = state.list_workspaces().unwrap();
        assert_eq!(list.active_path.as_deref(), Some(alpha_abs.as_str()));
        assert_eq!(entry_names(&list), vec!["Alpha", "Beta"]);
        assert_eq!(list.workspaces[0].path, alpha_abs);
        assert_eq!(list.current.as_ref().unwrap().name, "Alpha");
        let stored = read_registry_json(&registry_path);
        assert_eq!(stored["active_path"].as_str(), Some(alpha_abs.as_str()));
        assert_eq!(
            stored["workspaces"][0]["path"].as_str(),
            Some(alpha_abs.as_str())
        );
    }

    #[test]
    fn registry_load_tolerates_bad_active_empty_duplicates_and_caps() {
        let base = TestDir::new("tolerant");
        let (state, registry_path) = registry_state(base.path());
        std::fs::create_dir_all(registry_path.parent().unwrap()).unwrap();
        let missing = |name: &str| base.path().join(name).to_string_lossy().into_owned();
        let first = missing("missing-1");
        let first_duplicate = format!("{first}{}", std::path::MAIN_SEPARATOR);
        let mut entries = vec![
            serde_json::json!({ "path": "   ", "name": "Empty" }),
            serde_json::json!({ "path": first.clone(), "name": "First" }),
            serde_json::json!({ "path": first_duplicate, "name": "Duplicate" }),
        ];
        for index in 2..25 {
            entries.push(serde_json::json!({
                "path": missing(&format!("missing-{index}")),
                "name": format!("WS {index}"),
            }));
        }
        let registry = serde_json::json!({
            "schema_version": 1,
            "active_path": "   ",
            "workspaces": entries,
        });
        std::fs::write(&registry_path, serde_json::to_vec(&registry).unwrap()).unwrap();

        let list = state.list_workspaces().unwrap();
        assert!(list.active_path.is_none());
        assert!(list.current.is_none());
        assert_eq!(list.workspaces.len(), MAX_REGISTRY_ENTRIES);
        assert_eq!(list.workspaces[0].path, first);
        assert_eq!(list.workspaces[0].name, "First");
        assert!(!list.workspaces[0].available);
        assert!(
            list.workspaces
                .iter()
                .all(|entry| !entry.path.trim().is_empty())
        );
        let first_count = list
            .workspaces
            .iter()
            .filter(|entry| workspace_paths_match(&entry.path, &first))
            .count();
        assert_eq!(first_count, 1);
    }

    #[test]
    fn corrupt_registry_is_tolerated_and_replaced_on_record() {
        let base = TestDir::new("corrupt");
        let (state, registry_path) = registry_state(base.path());
        std::fs::create_dir_all(registry_path.parent().unwrap()).unwrap();
        std::fs::write(&registry_path, b"{not valid json").unwrap();

        let list = state.list_workspaces().unwrap();
        assert!(list.current.is_none());
        assert!(list.active_path.is_none());
        assert!(list.workspaces.is_empty());

        let ws = base.path().join("alpha");
        state
            .init_workspace(ws.to_string_lossy().into_owned(), "Alpha")
            .unwrap();
        let stored = read_registry_json(&registry_path);
        assert_eq!(stored["schema_version"].as_u64(), Some(1));
        assert_eq!(stored["workspaces"][0]["name"].as_str(), Some("Alpha"));

        // Corrupting the registry while a workspace is open still yields the current workspace.
        std::fs::write(&registry_path, b"[]").unwrap();
        let list = state.list_workspaces().unwrap();
        assert_eq!(list.workspaces.len(), 1);
        assert_eq!(list.workspaces[0].name, "Alpha");
        assert!(list.workspaces[0].available);
        assert_eq!(
            list.active_path.as_deref(),
            Some(workspace_path_string(&ws).as_str())
        );
    }

    #[test]
    fn missing_workspace_directory_marks_entry_unavailable_and_refreshes_names() {
        let base = TestDir::new("missing");
        let (state, _registry_path) = registry_state(base.path());
        let alpha = base.path().join("alpha");
        let beta = base.path().join("beta");
        let alpha_abs = workspace_path_string(&alpha);
        let beta_abs = workspace_path_string(&beta);
        state
            .init_workspace(alpha.to_string_lossy().into_owned(), "Alpha")
            .unwrap();
        state
            .init_workspace(beta.to_string_lossy().into_owned(), "Beta")
            .unwrap();
        std::fs::remove_dir_all(&alpha).unwrap();

        let ws_yaml = beta.join(WORKSPACE_META_DIR).join("workspace.yaml");
        let renamed = std::fs::read_to_string(&ws_yaml)
            .unwrap()
            .replace("name: Beta", "name: Beta Renamed");
        std::fs::write(&ws_yaml, renamed).unwrap();

        let list = state.list_workspaces().unwrap();
        assert_eq!(list.active_path.as_deref(), Some(beta_abs.as_str()));
        assert_eq!(list.current.as_ref().unwrap().name, "Beta Renamed");
        let beta_entry = list
            .workspaces
            .iter()
            .find(|entry| workspace_paths_match(&entry.path, &beta_abs))
            .unwrap();
        assert!(beta_entry.available);
        assert_eq!(beta_entry.name, "Beta Renamed");
        let alpha_entry = list
            .workspaces
            .iter()
            .find(|entry| workspace_paths_match(&entry.path, &alpha_abs))
            .unwrap();
        assert!(!alpha_entry.available);
        assert_eq!(alpha_entry.name, "Alpha");
    }

    #[test]
    fn list_workspaces_tolerates_corrupt_active_workspace_and_remove_succeeds() {
        let base = TestDir::new("corrupt-active");
        let (state, registry_path) = registry_state(base.path());
        let alpha = base.path().join("alpha");
        let beta = base.path().join("beta");
        let alpha_abs = workspace_path_string(&alpha);
        let beta_abs = workspace_path_string(&beta);
        let alpha_str = alpha.to_string_lossy().into_owned();
        let beta_str = beta.to_string_lossy().into_owned();
        state.init_workspace(alpha_str.clone(), "Alpha").unwrap();
        state.init_workspace(beta_str, "Beta").unwrap();
        state.open_workspace(alpha_str).unwrap();

        let ws_yaml = alpha.join(WORKSPACE_META_DIR).join("workspace.yaml");
        std::fs::write(&ws_yaml, "name: [broken").unwrap();

        let list = state.list_workspaces().unwrap();
        assert_eq!(list.active_path.as_deref(), Some(alpha_abs.as_str()));
        assert!(list.current.is_none());
        assert_eq!(list.workspaces.len(), 2);
        assert_eq!(list.workspaces[0].path, alpha_abs);
        assert_eq!(list.workspaces[0].name, "Alpha");
        assert!(!list.workspaces[0].available);
        assert_eq!(list.workspaces[1].path, beta_abs);
        assert_eq!(list.workspaces[1].name, "Beta");
        assert!(list.workspaces[1].available);

        let list2 = state.remove_workspace_entry(&beta_abs).unwrap();
        assert_eq!(list2.workspaces.len(), 1);
        assert_eq!(list2.workspaces[0].path, alpha_abs);
        let stored = read_registry_json(&registry_path);
        let entries = stored["workspaces"].as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["path"].as_str(), Some(alpha_abs.as_str()));
    }

    #[test]
    fn list_workspaces_tolerates_missing_active_directory() {
        let base = TestDir::new("missing-active");
        let (state, _registry_path) = registry_state(base.path());
        let alpha = base.path().join("alpha");
        let beta = base.path().join("beta");
        let alpha_abs = workspace_path_string(&alpha);
        let beta_abs = workspace_path_string(&beta);
        state
            .init_workspace(alpha.to_string_lossy().into_owned(), "Alpha")
            .unwrap();
        state
            .init_workspace(beta.to_string_lossy().into_owned(), "Beta")
            .unwrap();
        state
            .open_workspace(alpha.to_string_lossy().into_owned())
            .unwrap();
        std::fs::remove_dir_all(&alpha).unwrap();

        let list = state.list_workspaces().unwrap();
        assert_eq!(list.active_path.as_deref(), Some(alpha_abs.as_str()));
        assert!(list.current.is_none());
        assert_eq!(list.workspaces.len(), 2);
        assert_eq!(list.workspaces[0].path, alpha_abs);
        assert_eq!(list.workspaces[0].name, "Alpha");
        assert!(!list.workspaces[0].available);
        assert_eq!(list.workspaces[1].path, beta_abs);
        assert_eq!(list.workspaces[1].name, "Beta");
        assert!(list.workspaces[1].available);
    }

    #[test]
    fn removing_entries_updates_registry_and_rejects_active() {
        let base = TestDir::new("remove");
        let (state, registry_path) = registry_state(base.path());
        let alpha = base.path().join("alpha");
        let beta = base.path().join("beta");
        state
            .init_workspace(alpha.to_string_lossy().into_owned(), "Alpha")
            .unwrap();
        state
            .init_workspace(beta.to_string_lossy().into_owned(), "Beta")
            .unwrap();
        let alpha_abs = workspace_path_string(&alpha);
        let beta_abs = workspace_path_string(&beta);
        let beta_with_separator = format!("{beta_abs}{}", std::path::MAIN_SEPARATOR);

        let err = state.remove_workspace_entry(&beta_abs).unwrap_err();
        assert_eq!(err, "cannot remove the active workspace from the list");
        let err = state
            .remove_workspace_entry(&beta_with_separator)
            .unwrap_err();
        assert_eq!(err, "cannot remove the active workspace from the list");

        let alpha_with_separator = format!("{alpha_abs}{}", std::path::MAIN_SEPARATOR);
        let list = state.remove_workspace_entry(&alpha_with_separator).unwrap();
        assert_eq!(list.active_path.as_deref(), Some(beta_abs.as_str()));
        assert_eq!(entry_names(&list), vec!["Beta"]);
        let stored = read_registry_json(&registry_path);
        assert_eq!(stored["workspaces"].as_array().unwrap().len(), 1);
        assert_eq!(stored["workspaces"][0]["name"].as_str(), Some("Beta"));

        // Removing an absent entry is idempotent and persists.
        let list = state.remove_workspace_entry(&alpha_abs).unwrap();
        assert_eq!(entry_names(&list), vec!["Beta"]);
        let stored = read_registry_json(&registry_path);
        assert_eq!(stored["workspaces"].as_array().unwrap().len(), 1);
        assert_eq!(stored["active_path"].as_str(), Some(beta_abs.as_str()));
    }

    #[test]
    fn removing_stale_active_path_clears_registry_active_path() {
        let base = TestDir::new("stale-active");
        let (core, registry_path) = registry_state(base.path());
        std::fs::create_dir_all(registry_path.parent().unwrap()).unwrap();
        let stale = base.path().join("stale").to_string_lossy().into_owned();
        let registry = serde_json::json!({
            "schema_version": 1,
            "active_path": stale.clone(),
            "workspaces": [{ "path": stale.clone(), "name": "Stale" }],
        });
        std::fs::write(&registry_path, serde_json::to_vec(&registry).unwrap()).unwrap();

        let list = core.remove_workspace_entry(&stale).unwrap();
        assert!(list.workspaces.is_empty());
        assert!(list.active_path.is_none());
        let stored = read_registry_json(&registry_path);
        assert!(stored["active_path"].is_null());
        assert!(stored["workspaces"].as_array().is_some_and(Vec::is_empty));
    }

    #[test]
    fn restore_last_workspace_reopens_persisted_active() {
        let base = TestDir::new("restore");
        let (state, registry_path) = registry_state(base.path());
        assert!(state.restore_last_workspace().unwrap().is_none());

        let alpha = base.path().join("alpha");
        let beta = base.path().join("beta");
        let beta_abs = workspace_path_string(&beta);
        state
            .init_workspace(alpha.to_string_lossy().into_owned(), "Alpha")
            .unwrap();
        state
            .init_workspace(beta.to_string_lossy().into_owned(), "Beta")
            .unwrap();

        let restarted = fresh_state(base.path(), "spill-restart", &registry_path);
        let restored = restarted.restore_last_workspace().unwrap().unwrap();
        assert_eq!(restored.name, "Beta");
        assert_eq!(restored.path.as_deref(), Some(beta_abs.as_str()));
        assert!(restarted.has_workspace());
        let list = restarted.list_workspaces().unwrap();
        assert_eq!(list.active_path.as_deref(), Some(beta_abs.as_str()));
        assert_eq!(list.current.as_ref().unwrap().name, "Beta");
        assert_eq!(entry_names(&list), vec!["Beta", "Alpha"]);

        // When the persisted active workspace disappears, restore clears active_path.
        std::fs::remove_dir_all(&beta).unwrap();
        let restarted_again = fresh_state(base.path(), "spill-missing", &registry_path);
        assert!(restarted_again.restore_last_workspace().unwrap().is_none());
        assert!(!restarted_again.has_workspace());
        let stored = read_registry_json(&registry_path);
        assert!(stored["active_path"].is_null());
        let entries = stored["workspaces"].as_array().unwrap();
        assert_eq!(entries.len(), 2);
        assert!(
            entries
                .iter()
                .any(|entry| entry["name"].as_str() == Some("Alpha"))
        );
    }

    #[test]
    fn restore_last_workspace_clears_invalid_active_yaml() {
        let base = TestDir::new("restore-invalid");
        let (_state, registry_path) = registry_state(base.path());
        let broken = base.path().join("broken");
        let meta = broken.join(WORKSPACE_META_DIR);
        std::fs::create_dir_all(&meta).unwrap();
        std::fs::write(meta.join("workspace.yaml"), "name: [not valid yaml").unwrap();
        let broken_abs = workspace_path_string(&broken);
        std::fs::create_dir_all(registry_path.parent().unwrap()).unwrap();
        let registry = serde_json::json!({
            "schema_version": 1,
            "active_path": broken_abs,
            "workspaces": [{ "path": broken_abs, "name": "Broken" }],
        });
        std::fs::write(&registry_path, serde_json::to_vec(&registry).unwrap()).unwrap();

        let restarted = fresh_state(base.path(), "spill-broken", &registry_path);
        assert!(restarted.restore_last_workspace().unwrap().is_none());
        assert!(!restarted.has_workspace());
        let stored = read_registry_json(&registry_path);
        assert!(stored["active_path"].is_null());
        assert_eq!(stored["workspaces"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn init_workspace_rejects_existing_workspace_without_modifying_it() {
        let base = TestDir::new("existing");
        let (state, registry_path) = registry_state(base.path());
        let ws = base.path().join("alpha");
        let ws_str = ws.to_string_lossy().into_owned();
        let expected = workspace_path_string(&ws);
        let ws_yaml = ws.join(WORKSPACE_META_DIR).join("workspace.yaml");

        state.init_workspace(ws_str.clone(), "Alpha").unwrap();
        let original_yaml = std::fs::read_to_string(&ws_yaml).unwrap();

        let err = state.init_workspace(ws_str, "Other Name").unwrap_err();
        assert!(err.contains("already exists"), "unexpected error: {err}");
        assert!(
            err.contains(&expected),
            "error should identify the existing workspace path: {err}"
        );

        assert_eq!(std::fs::read_to_string(&ws_yaml).unwrap(), original_yaml);
        assert!(state.has_workspace());
        let list = state.list_workspaces().unwrap();
        assert_eq!(list.active_path.as_deref(), Some(expected.as_str()));
        assert_eq!(list.current.as_ref().unwrap().name, "Alpha");
        assert_eq!(entry_names(&list), vec!["Alpha"]);
        let stored = read_registry_json(&registry_path);
        assert_eq!(stored["active_path"].as_str(), Some(expected.as_str()));
        let entries = stored["workspaces"].as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["name"].as_str(), Some("Alpha"));
        assert_eq!(entries[0]["path"].as_str(), Some(expected.as_str()));
    }

    #[test]
    fn init_workspace_blank_name_defaults_to_radome_workspace() {
        let base = TestDir::new("blank-name");
        let (state, registry_path) = registry_state(base.path());
        let ws = base.path().join("alpha");
        let expected = workspace_path_string(&ws);

        let raw = state
            .init_workspace(ws.to_string_lossy().into_owned(), "   ")
            .unwrap();
        let dto: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(dto["name"].as_str(), Some("Radome Workspace"));
        assert_eq!(dto["path"].as_str(), Some(expected.as_str()));

        let stored = read_registry_json(&registry_path);
        assert_eq!(
            stored["workspaces"][0]["name"].as_str(),
            Some("Radome Workspace")
        );
        let list = state.list_workspaces().unwrap();
        assert_eq!(list.current.as_ref().unwrap().name, "Radome Workspace");
        assert_eq!(entry_names(&list), vec!["Radome Workspace"]);
    }

    #[test]
    fn init_workspace_rejects_whitespace_only_path() {
        let base = TestDir::new("blank-path");
        let (state, registry_path) = registry_state(base.path());

        let err = state
            .init_workspace("   \t\n ".to_owned(), "Alpha")
            .unwrap_err();
        assert!(
            err.contains("workspace path cannot be empty"),
            "unexpected error: {err}"
        );
        assert!(!state.has_workspace());
        assert!(!registry_path.exists());

        let err = state.open_workspace("   ".to_owned()).unwrap_err();
        assert!(
            err.contains("workspace path cannot be empty"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn workspace_dto_paths_are_absolute_and_normalized() {
        let base = TestDir::new("dto-path");
        let (state, _registry_path) = registry_state(base.path());
        let ws = base.path().join("alpha");
        let expected = workspace_path_string(&ws);
        let with_trailing_separator =
            format!("{}{}", ws.to_string_lossy(), std::path::MAIN_SEPARATOR);

        let raw = state
            .init_workspace(with_trailing_separator.clone(), "Alpha")
            .unwrap();
        let dto: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(dto["path"].as_str(), Some(expected.as_str()));
        assert!(Path::new(dto["path"].as_str().unwrap()).is_absolute());

        let reopened = state.open_workspace(with_trailing_separator).unwrap();
        assert_eq!(reopened.path.as_deref(), Some(expected.as_str()));
        assert!(Path::new(reopened.path.as_deref().unwrap()).is_absolute());

        let list = state.list_workspaces().unwrap();
        assert_eq!(list.active_path.as_deref(), Some(expected.as_str()));
        assert_eq!(list.workspaces[0].path, expected);
    }

    #[test]
    fn workspace_paths_match_normalizes_dot_and_parent_components() {
        let base = TestDir::new("normalize-dot-parent");
        let direct = workspace_path_string(&base.path().join("alpha"));
        let parent = workspace_path_string(&base.path().join("sub").join("..").join("alpha"));
        let dot = workspace_path_string(&base.path().join(".").join("alpha"));
        assert_eq!(direct, parent);
        assert_eq!(direct, dot);
        assert!(workspace_paths_match(&direct, &parent));
        assert!(workspace_paths_match(&direct, &dot));
    }

    #[test]
    fn init_workspace_with_parent_component_rejects_existing_after_normalization() {
        let base = TestDir::new("parent-existing");
        let (state, _registry_path) = registry_state(base.path());
        let ws = base.path().join("alpha");
        let expected = workspace_path_string(&ws);

        let raw = state
            .init_workspace(ws.to_string_lossy().into_owned(), "Alpha")
            .unwrap();
        let dto: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(dto["path"].as_str(), Some(expected.as_str()));

        let ws_yaml = ws.join(WORKSPACE_META_DIR).join("workspace.yaml");
        let original_yaml = std::fs::read_to_string(&ws_yaml).unwrap();

        let tricky = base
            .path()
            .join("sub")
            .join("..")
            .join("alpha")
            .to_string_lossy()
            .into_owned();
        let err = state.init_workspace(tricky, "Other").unwrap_err();
        assert!(err.contains("already exists"), "unexpected error: {err}");
        assert_eq!(std::fs::read_to_string(&ws_yaml).unwrap(), original_yaml);
        assert!(state.has_workspace());
    }

    #[test]
    fn list_workspaces_marks_corrupt_inactive_workspace_unavailable() {
        let base = TestDir::new("corrupt-inactive");
        let (state, _registry_path) = registry_state(base.path());
        let alpha = base.path().join("alpha");
        let beta = base.path().join("beta");
        let alpha_abs = workspace_path_string(&alpha);
        let beta_abs = workspace_path_string(&beta);
        state
            .init_workspace(alpha.to_string_lossy().into_owned(), "Alpha")
            .unwrap();
        state
            .init_workspace(beta.to_string_lossy().into_owned(), "Beta")
            .unwrap();
        state
            .open_workspace(alpha.to_string_lossy().into_owned())
            .unwrap();

        let beta_yaml = beta.join(WORKSPACE_META_DIR).join("workspace.yaml");
        std::fs::write(&beta_yaml, "name: [broken").unwrap();

        let list = state.list_workspaces().unwrap();
        assert_eq!(list.active_path.as_deref(), Some(alpha_abs.as_str()));
        assert!(list.current.is_some());
        let beta_entry = list
            .workspaces
            .iter()
            .find(|entry| workspace_paths_match(&entry.path, &beta_abs))
            .unwrap();
        assert!(!beta_entry.available);
        assert_eq!(beta_entry.name, "Beta");
    }

    #[test]
    fn trim_trailing_separators_preserves_roots_and_strips_regular_paths() {
        assert_eq!(trim_trailing_separators("/"), "/");
        assert_eq!(trim_trailing_separators("C:\\"), "C:\\");
        assert_eq!(trim_trailing_separators("C:/"), "C:/");
        assert_eq!(trim_trailing_separators("C:\\workspace\\"), "C:\\workspace");
        assert_eq!(trim_trailing_separators("/tmp/ws///"), "/tmp/ws");
    }
}
