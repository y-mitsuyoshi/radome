//! Team bundle export/import for Git-friendly team sharing.
//!
//! A team bundle is a single JSON document containing the Git-tracked workspace
//! configuration (`.radome/workspace.yaml`, `.radome/settings.yaml`) plus the
//! allowlisted workspace file trees (`collections/`, `environments/`, `specs/`)
//! and, optionally, the passphrase-encrypted team vault
//! (`.radome/secrets.vault.enc`) embedded separately in the `vault` field.

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use ulid::Ulid;

use crate::{CoreError, normalize_posix_rel_path};

/// Format marker stored in every team bundle.
pub const TEAM_BUNDLE_FORMAT: &str = "radome-team-bundle";
/// Current team bundle schema version.
pub const TEAM_BUNDLE_VERSION: u32 = 1;
/// Workspace-relative path of the encrypted team vault file.
pub const TEAM_VAULT_REL_PATH: &str = ".radome/secrets.vault.enc";
/// Maximum accepted bundle file size when reading (16 MiB).
pub const MAX_BUNDLE_BYTES: usize = 16 * 1024 * 1024;
/// Maximum size of a single bundled file (4 MiB).
pub const MAX_BUNDLE_FILE_BYTES: usize = 4 * 1024 * 1024;
/// Maximum number of bundled files.
pub const MAX_BUNDLE_FILES: usize = 2048;

/// Maximum serialized bundle size written to disk (15 MiB).
const MAX_BUNDLE_WRITE_BYTES: usize = 15 * 1024 * 1024;

const ALLOWED_EXACT_PATHS: [&str; 2] = [".radome/workspace.yaml", ".radome/settings.yaml"];
const ALLOWED_PREFIXES: [&str; 3] = ["collections/", "environments/", "specs/"];
const ALLOWED_EXTENSIONS: [&str; 6] = ["yaml", "yml", "json", "proto", "md", "txt"];

/// A single UTF-8 workspace file embedded in a team bundle.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TeamBundleFile {
    pub path: String,
    pub content: String,
}

/// Optional embedded encrypted team vault payload.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct TeamBundleVault {
    #[serde(default)]
    pub included: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
}

/// Portable team bundle document.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TeamBundle {
    pub format: String,
    pub version: u32,
    pub exported_at: String,
    #[serde(default)]
    pub files: Vec<TeamBundleFile>,
    #[serde(default)]
    pub vault: TeamBundleVault,
}

/// Result of importing a team bundle into a workspace directory.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct TeamBundleImportReport {
    pub files_written: usize,
    pub vault_imported: bool,
    pub vault_skipped_existing: bool,
    pub paths: Vec<String>,
}

/// Exports the allowlisted workspace files under `root` into a validated bundle.
///
/// Symlinks, hidden files/directories (`.`-prefixed), and files outside the
/// allowlist are ignored. When `include_vault` is true the encrypted vault file
/// must exist and pass `radome_crypto::validate_vault_file_json`.
pub fn build_team_bundle(root: &Path, include_vault: bool) -> Result<TeamBundle, CoreError> {
    match fs::metadata(root) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            return Err(CoreError::InvalidPath(format!(
                "workspace root is not a directory: {}",
                root.display()
            )));
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(CoreError::InvalidPath(format!(
                "workspace root does not exist: {}",
                root.display()
            )));
        }
        Err(err) => return Err(CoreError::Io(err)),
    }

    let mut files = Vec::new();
    let mut total_bytes = 0usize;
    collect_export_files(root, &mut files, &mut total_bytes)?;
    files.sort_by(|a, b| a.path.cmp(&b.path));

    let vault = if include_vault {
        let content = read_export_vault(root)?;
        TeamBundleVault {
            included: true,
            content: Some(content),
        }
    } else {
        TeamBundleVault::default()
    };

    let bundle = TeamBundle {
        format: TEAM_BUNDLE_FORMAT.to_owned(),
        version: TEAM_BUNDLE_VERSION,
        exported_at: now_rfc3339_utc(),
        files,
        vault,
    };
    validate_team_bundle(&bundle)?;
    Ok(bundle)
}

/// Validates bundle metadata, allowlisted paths, duplicates, and size/count limits.
///
/// Parses `.radome/workspace.yaml` content from a bundle without touching disk.
pub fn parse_workspace_config_yaml(content: &str) -> Result<crate::WorkspaceConfig, CoreError> {
    Ok(serde_yaml_ng::from_str(content)?)
}

/// The embedded vault payload is checked for structural consistency here; its
/// encrypted JSON shape is validated with `radome_crypto::validate_vault_file_json`
/// during export and import.
pub fn validate_team_bundle(bundle: &TeamBundle) -> Result<(), CoreError> {
    if bundle.format != TEAM_BUNDLE_FORMAT {
        return Err(CoreError::InvalidPath(format!(
            "unsupported bundle format: {}",
            bundle.format
        )));
    }
    if bundle.version != TEAM_BUNDLE_VERSION {
        return Err(CoreError::InvalidPath(format!(
            "unsupported bundle version: {}",
            bundle.version
        )));
    }
    if bundle.files.len() > MAX_BUNDLE_FILES {
        return Err(CoreError::InvalidPath(format!(
            "bundle exceeds maximum file count of {MAX_BUNDLE_FILES}"
        )));
    }

    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut seen_folded: BTreeSet<String> = BTreeSet::new();
    let mut total_bytes = 0usize;
    for file in &bundle.files {
        validate_bundle_rel_path(&file.path)?;
        if !seen.insert(file.path.as_str()) {
            return Err(CoreError::InvalidPath(format!(
                "duplicate bundle file path: {}",
                file.path
            )));
        }
        if !seen_folded.insert(file.path.to_ascii_lowercase()) {
            return Err(CoreError::InvalidPath(format!(
                "duplicate bundle file path (case-insensitive): {}",
                file.path
            )));
        }
        if file.content.len() > MAX_BUNDLE_FILE_BYTES {
            return Err(CoreError::InvalidPath(format!(
                "bundle file exceeds maximum file size of {MAX_BUNDLE_FILE_BYTES} bytes: {}",
                file.path
            )));
        }
        total_bytes = total_bytes
            .checked_add(file.content.len())
            .ok_or_else(|| CoreError::InvalidPath("bundle size overflow".to_owned()))?;
    }

    for path in &seen {
        let mut prefix = *path;
        while let Some((parent, _)) = prefix.rsplit_once('/') {
            if seen_folded.contains(&parent.to_ascii_lowercase()) {
                return Err(CoreError::InvalidPath(format!(
                    "bundle file path conflicts with another file path: {path}"
                )));
            }
            prefix = parent;
        }
    }

    if bundle.vault.included {
        let Some(content) = &bundle.vault.content else {
            return Err(CoreError::InvalidPath(
                "bundle vault is marked included but has no content".to_owned(),
            ));
        };
        if content.len() > MAX_BUNDLE_FILE_BYTES {
            return Err(CoreError::InvalidPath(format!(
                "bundle vault exceeds maximum file size of {MAX_BUNDLE_FILE_BYTES} bytes"
            )));
        }
        total_bytes = total_bytes
            .checked_add(content.len())
            .ok_or_else(|| CoreError::InvalidPath("bundle size overflow".to_owned()))?;
    } else if bundle.vault.content.is_some() {
        return Err(CoreError::InvalidPath(
            "bundle vault content present while included=false".to_owned(),
        ));
    }

    if total_bytes > MAX_BUNDLE_BYTES {
        return Err(CoreError::InvalidPath(format!(
            "bundle exceeds maximum total size of {MAX_BUNDLE_BYTES} bytes"
        )));
    }
    Ok(())
}

/// Atomically writes a validated bundle as pretty-printed LF JSON (15 MiB cap).
pub fn write_team_bundle_file(path: &Path, bundle: &TeamBundle) -> Result<(), CoreError> {
    validate_team_bundle(bundle)?;
    if path.is_dir() {
        return Err(CoreError::InvalidPath(format!(
            "bundle output path is an existing directory: {}",
            path.display()
        )));
    }

    let mut json = serde_json::to_string_pretty(bundle)?;
    json.push('\n');
    if json.len() > MAX_BUNDLE_WRITE_BYTES {
        return Err(CoreError::InvalidPath(format!(
            "serialized bundle size {} bytes exceeds maximum write size of {MAX_BUNDLE_WRITE_BYTES} bytes",
            json.len()
        )));
    }

    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| CoreError::InvalidPath("bundle output path has no file name".to_owned()))?;
    let tmp_path = parent.join(format!(".{file_name}.tmp-{}", Ulid::new()));

    let write_result = (|| -> Result<(), std::io::Error> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(CoreError::Io(err));
    }
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(CoreError::Io(err));
    }
    Ok(())
}

/// Reads and validates a bundle JSON file (16 MiB cap, parse then validate).
pub fn read_team_bundle_file(path: &Path) -> Result<TeamBundle, CoreError> {
    let file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    let limit = u64::try_from(MAX_BUNDLE_BYTES)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    file.take(limit).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BUNDLE_BYTES {
        return Err(CoreError::InvalidPath(format!(
            "bundle file exceeds maximum size of {MAX_BUNDLE_BYTES} bytes"
        )));
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| CoreError::InvalidPath("bundle file is not valid UTF-8".to_owned()))?;
    let bundle: TeamBundle = serde_json::from_str(&text)?;
    validate_team_bundle(&bundle)?;
    Ok(bundle)
}

struct StagedFile {
    target: PathBuf,
    temp: PathBuf,
    backup: Option<Vec<u8>>,
    private: bool,
}

/// Imports a bundle into `root` as an overlay.
///
/// All paths, destination components (rejecting existing symlinks), and vault
/// payloads are validated before any write is staged, and writes are committed
/// atomically with rollback so a failure leaves the workspace unchanged.
pub fn import_team_bundle(
    root: &Path,
    bundle: &TeamBundle,
    include_vault: bool,
    overwrite_vault: bool,
) -> Result<TeamBundleImportReport, CoreError> {
    validate_team_bundle(bundle)?;
    check_root_usable(root)?;

    let mut planned_targets: Vec<PathBuf> = Vec::with_capacity(bundle.files.len());
    for file in &bundle.files {
        check_destination_chain(root, &file.path)?;
        planned_targets.push(join_rel_path(root, &file.path));
    }

    let mut vault_write_content: Option<String> = None;
    let mut vault_skipped_existing = false;
    if bundle.vault.included && include_vault {
        let content = bundle.vault.content.as_deref().ok_or_else(|| {
            CoreError::InvalidPath("bundle vault is marked included but has no content".to_owned())
        })?;
        radome_crypto::validate_vault_file_json(content).map_err(|err| {
            CoreError::InvalidPath(format!("invalid team vault in bundle: {err}"))
        })?;
        check_destination_chain(root, TEAM_VAULT_REL_PATH)?;
        let vault_target = join_rel_path(root, TEAM_VAULT_REL_PATH);
        let existing = fs::symlink_metadata(&vault_target).is_ok();
        if existing && !overwrite_vault {
            vault_skipped_existing = true;
        } else {
            vault_write_content = Some(content.to_owned());
        }
    }

    let mut created_dirs: Vec<PathBuf> = Vec::new();
    let mut staged: Vec<StagedFile> = Vec::with_capacity(bundle.files.len() + 1);
    let stage_result: Result<(), CoreError> = (|| {
        for (file, target) in bundle.files.iter().zip(planned_targets.iter()) {
            ensure_parent_dirs(root, &file.path, &mut created_dirs)?;
            let backup = read_existing_regular_file(target, "bundle destination")?;
            let temp = stage_temp_file(target, file.content.as_bytes(), false)?;
            staged.push(StagedFile {
                target: target.clone(),
                temp,
                backup,
                private: false,
            });
        }
        if let Some(vault_content) = &vault_write_content {
            ensure_parent_dirs(root, TEAM_VAULT_REL_PATH, &mut created_dirs)?;
            let vault_target = join_rel_path(root, TEAM_VAULT_REL_PATH);
            let backup = read_existing_regular_file(&vault_target, "bundle vault destination")?;
            let temp = stage_temp_file(&vault_target, vault_content.as_bytes(), true)?;
            staged.push(StagedFile {
                target: vault_target,
                temp,
                backup,
                private: true,
            });
        }
        Ok(())
    })();

    if let Err(err) = stage_result {
        cleanup_uncommitted(&staged, &created_dirs);
        return Err(err);
    }

    let mut committed: Vec<usize> = Vec::with_capacity(staged.len());
    for (idx, item) in staged.iter().enumerate() {
        match fs::rename(&item.temp, &item.target) {
            Ok(()) => committed.push(idx),
            Err(err) => {
                for &done in committed.iter().rev() {
                    restore_backup(&staged[done]);
                }
                cleanup_uncommitted(&staged, &created_dirs);
                return Err(CoreError::Io(err));
            }
        }
    }

    let files_written = bundle.files.len();
    let vault_imported = vault_write_content.is_some();
    let paths = bundle.files.iter().map(|file| file.path.clone()).collect();
    Ok(TeamBundleImportReport {
        files_written,
        vault_imported,
        vault_skipped_existing,
        paths,
    })
}

fn now_rfc3339_utc() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_owned())
}

fn join_rel_path(root: &Path, rel: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    for part in rel.split('/') {
        path.push(part);
    }
    path
}

fn split_rel_path(rel: &str) -> Result<(Vec<&str>, &str), CoreError> {
    let mut parts: Vec<&str> = rel.split('/').collect();
    let file_name = parts
        .pop()
        .ok_or_else(|| CoreError::InvalidPath("bundle file path must not be empty".to_owned()))?;
    if file_name.is_empty()
        || parts
            .iter()
            .any(|part| part.is_empty() || *part == "." || *part == "..")
    {
        return Err(CoreError::InvalidPath(format!(
            "bundle file path is not a canonical relative POSIX path: {rel}"
        )));
    }
    Ok((parts, file_name))
}

fn is_allowed_extension(path: &str) -> bool {
    let file_name = path.rsplit('/').next().unwrap_or(path);
    let Some((stem, ext)) = file_name.rsplit_once('.') else {
        return false;
    };
    if stem.is_empty() {
        return false;
    }
    ALLOWED_EXTENSIONS
        .iter()
        .any(|allowed| ext.eq_ignore_ascii_case(allowed))
}

fn is_allowed_bundle_path(path: &str) -> bool {
    if path == TEAM_VAULT_REL_PATH {
        return false;
    }
    let allowed_location = ALLOWED_EXACT_PATHS.contains(&path)
        || ALLOWED_PREFIXES
            .iter()
            .any(|prefix| path.starts_with(prefix));
    allowed_location && is_allowed_extension(path)
}

fn validate_bundle_rel_path(raw: &str) -> Result<(), CoreError> {
    if raw.is_empty() {
        return Err(CoreError::InvalidPath(
            "bundle file path must not be empty".to_owned(),
        ));
    }
    if raw.chars().any(char::is_control) {
        return Err(CoreError::InvalidPath(format!(
            "bundle file path contains control characters: {raw:?}"
        )));
    }
    if raw.contains('\\') {
        return Err(CoreError::PathTraversal(raw.to_owned()));
    }
    if raw.contains(':') {
        return Err(CoreError::InvalidPath(format!(
            "bundle file path contains ':' : {raw}"
        )));
    }
    for segment in raw.split('/') {
        let stem = segment
            .split('.')
            .next()
            .unwrap_or(segment)
            .trim()
            .to_ascii_uppercase();
        let reserved = matches!(
            stem.as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        );
        if reserved {
            return Err(CoreError::InvalidPath(format!(
                "bundle file path uses a reserved device name: {raw}"
            )));
        }
    }
    let normalized = normalize_posix_rel_path(Path::new(raw))?;
    if normalized != raw {
        return Err(CoreError::InvalidPath(format!(
            "bundle file path is not a canonical relative POSIX path: {raw}"
        )));
    }
    if raw == TEAM_VAULT_REL_PATH {
        return Err(CoreError::InvalidPath(
            "vault file must not be embedded in bundle files".to_owned(),
        ));
    }
    if !is_allowed_bundle_path(raw) {
        return Err(CoreError::InvalidPath(format!(
            "bundle file path is not allowed: {raw}"
        )));
    }
    Ok(())
}

fn read_bounded_utf8(path: &Path, rel: &str) -> Result<String, CoreError> {
    let meta = fs::symlink_metadata(path)?;
    if meta.len() > u64::try_from(MAX_BUNDLE_FILE_BYTES).unwrap_or(u64::MAX) {
        return Err(CoreError::InvalidPath(format!(
            "bundle file exceeds maximum file size of {MAX_BUNDLE_FILE_BYTES} bytes: {rel}"
        )));
    }
    let bytes = fs::read(path)?;
    if bytes.len() > MAX_BUNDLE_FILE_BYTES {
        return Err(CoreError::InvalidPath(format!(
            "bundle file exceeds maximum file size of {MAX_BUNDLE_FILE_BYTES} bytes: {rel}"
        )));
    }
    String::from_utf8(bytes)
        .map_err(|_| CoreError::InvalidPath(format!("bundle file is not valid UTF-8: {rel}")))
}

fn push_export_file(
    rel: &str,
    content: String,
    files: &mut Vec<TeamBundleFile>,
    total_bytes: &mut usize,
) -> Result<(), CoreError> {
    if files.len() >= MAX_BUNDLE_FILES {
        return Err(CoreError::InvalidPath(format!(
            "bundle exceeds maximum file count of {MAX_BUNDLE_FILES}"
        )));
    }
    let new_total = total_bytes
        .checked_add(content.len())
        .ok_or_else(|| CoreError::InvalidPath("bundle size overflow".to_owned()))?;
    if new_total > MAX_BUNDLE_BYTES {
        return Err(CoreError::InvalidPath(format!(
            "bundle exceeds maximum total size of {MAX_BUNDLE_BYTES} bytes"
        )));
    }
    *total_bytes = new_total;
    files.push(TeamBundleFile {
        path: rel.to_owned(),
        content,
    });
    Ok(())
}

fn collect_export_files(
    root: &Path,
    files: &mut Vec<TeamBundleFile>,
    total_bytes: &mut usize,
) -> Result<(), CoreError> {
    let meta_dir = root.join(".radome");
    let meta_dir_is_real_dir = fs::symlink_metadata(&meta_dir).is_ok_and(|meta| meta.is_dir());
    if meta_dir_is_real_dir {
        for rel in ALLOWED_EXACT_PATHS {
            let path = join_rel_path(root, rel);
            match fs::symlink_metadata(&path) {
                Ok(meta) => {
                    // `symlink_metadata` reports symlinks as neither files nor dirs, so they are skipped.
                    if !meta.is_file() {
                        continue;
                    }
                    let content = read_bounded_utf8(&path, rel)?;
                    push_export_file(rel, content, files, total_bytes)?;
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(CoreError::Io(err)),
            }
        }
    }

    for prefix in ["collections", "environments", "specs"] {
        let dir = root.join(prefix);
        match fs::symlink_metadata(&dir) {
            Ok(meta) => {
                if !meta.is_dir() {
                    continue;
                }
                collect_dir_recursive(root, &dir, files, total_bytes)?;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(CoreError::Io(err)),
        }
    }
    Ok(())
}

fn collect_dir_recursive(
    root: &Path,
    dir: &Path,
    files: &mut Vec<TeamBundleFile>,
    total_bytes: &mut usize,
) -> Result<(), CoreError> {
    let mut entries: Vec<(String, PathBuf, fs::FileType)> = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            return Err(CoreError::InvalidPath(
                "workspace contains a non-UTF-8 path".to_owned(),
            ));
        };
        entries.push((name.to_owned(), entry.path(), file_type));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    for (name, path, file_type) in entries {
        if name.starts_with('.') || file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            collect_dir_recursive(root, &path, files, total_bytes)?;
        } else if file_type.is_file() {
            let rel_path = path
                .strip_prefix(root)
                .map_err(|_| CoreError::InvalidPath(path.to_string_lossy().into_owned()))?;
            let rel_str = rel_path.to_str().ok_or_else(|| {
                CoreError::InvalidPath("workspace contains a non-UTF-8 path".to_owned())
            })?;
            let normalized = normalize_posix_rel_path(Path::new(rel_str))?;
            if !is_allowed_bundle_path(&normalized) {
                continue;
            }
            let content = read_bounded_utf8(&path, &normalized)?;
            push_export_file(&normalized, content, files, total_bytes)?;
        }
    }
    Ok(())
}

fn read_export_vault(root: &Path) -> Result<String, CoreError> {
    let meta_dir = root.join(".radome");
    if !fs::symlink_metadata(&meta_dir).is_ok_and(|meta| meta.is_dir()) {
        return Err(CoreError::InvalidPath(format!(
            "workspace vault file is missing: {TEAM_VAULT_REL_PATH}"
        )));
    }
    let vault_path = join_rel_path(root, TEAM_VAULT_REL_PATH);
    let meta = match fs::symlink_metadata(&vault_path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(CoreError::InvalidPath(format!(
                "workspace vault file is missing: {TEAM_VAULT_REL_PATH}"
            )));
        }
        Err(err) => return Err(CoreError::Io(err)),
    };
    if !meta.is_file() {
        return Err(CoreError::InvalidPath(format!(
            "workspace vault path is not a regular file: {TEAM_VAULT_REL_PATH}"
        )));
    }
    let content = read_bounded_utf8(&vault_path, TEAM_VAULT_REL_PATH)?;
    radome_crypto::validate_vault_file_json(&content)
        .map_err(|err| CoreError::InvalidPath(format!("invalid team vault file: {err}")))?;
    Ok(content)
}

fn root_is_existing_dir(root: &Path) -> Result<bool, CoreError> {
    match fs::symlink_metadata(root) {
        Ok(meta) => {
            let is_dir = if meta.file_type().is_symlink() {
                fs::metadata(root).is_ok_and(|target| target.is_dir())
            } else {
                meta.is_dir()
            };
            if is_dir {
                Ok(true)
            } else {
                Err(CoreError::InvalidPath(format!(
                    "workspace root is not a directory: {}",
                    root.display()
                )))
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(CoreError::Io(err)),
    }
}

fn check_root_usable(root: &Path) -> Result<(), CoreError> {
    let _ = root_is_existing_dir(root)?;
    Ok(())
}

fn check_destination_chain(root: &Path, rel: &str) -> Result<(), CoreError> {
    let (parent_parts, file_name) = split_rel_path(rel)?;
    let _ = root_is_existing_dir(root)?;

    let mut current = root.to_path_buf();
    let mut parents_exist = true;
    for part in parent_parts {
        current.push(part);
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(CoreError::InvalidPath(format!(
                        "destination path contains a symlink: {}",
                        current.display()
                    )));
                }
                if !meta.is_dir() {
                    return Err(CoreError::InvalidPath(format!(
                        "destination path component is not a directory: {}",
                        current.display()
                    )));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                parents_exist = false;
                break;
            }
            Err(err) => return Err(CoreError::Io(err)),
        }
    }

    if parents_exist {
        let target = current.join(file_name);
        match fs::symlink_metadata(&target) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(CoreError::InvalidPath(format!(
                        "destination path is a symlink: {}",
                        target.display()
                    )));
                }
                if meta.is_dir() {
                    return Err(CoreError::InvalidPath(format!(
                        "destination path is an existing directory: {}",
                        target.display()
                    )));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(CoreError::Io(err)),
        }
    }
    Ok(())
}

fn ensure_parent_dirs(
    root: &Path,
    rel: &str,
    created_dirs: &mut Vec<PathBuf>,
) -> Result<(), CoreError> {
    let (parent_parts, _file_name) = split_rel_path(rel)?;
    if !root_is_existing_dir(root)? {
        fs::create_dir_all(root)?;
        created_dirs.push(root.to_path_buf());
    }

    let mut current = root.to_path_buf();
    for part in parent_parts {
        current.push(part);
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(CoreError::InvalidPath(format!(
                        "destination path contains a symlink: {}",
                        current.display()
                    )));
                }
                if !meta.is_dir() {
                    return Err(CoreError::InvalidPath(format!(
                        "destination path component is not a directory: {}",
                        current.display()
                    )));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&current)?;
                created_dirs.push(current.clone());
            }
            Err(err) => return Err(CoreError::Io(err)),
        }
    }
    Ok(())
}

fn read_existing_regular_file(target: &Path, label: &str) -> Result<Option<Vec<u8>>, CoreError> {
    match fs::symlink_metadata(target) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(CoreError::InvalidPath(format!(
                    "{label} is not a regular file: {}",
                    target.display()
                )));
            }
            Ok(Some(fs::read(target)?))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(CoreError::Io(err)),
    }
}

fn stage_temp_file(target: &Path, bytes: &[u8], private: bool) -> Result<PathBuf, CoreError> {
    let parent = target.parent().ok_or_else(|| {
        CoreError::InvalidPath("bundle destination has no parent directory".to_owned())
    })?;
    let file_name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| CoreError::InvalidPath("bundle destination has no file name".to_owned()))?;
    let tmp_path = parent.join(format!(".{file_name}.tmp-{}", Ulid::new()));

    let write_result = (|| -> Result<(), std::io::Error> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        if private {
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt as _;
                options.mode(0o600);
            }
        }
        let mut file = options.open(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(CoreError::Io(err));
    }
    Ok(tmp_path)
}

fn restore_backup(item: &StagedFile) {
    if let Some(bytes) = &item.backup {
        let Some(parent) = item.target.parent() else {
            return;
        };
        let Some(file_name) = item.target.file_name().and_then(|name| name.to_str()) else {
            return;
        };
        let restore_tmp = parent.join(format!(".{file_name}.restore-{}", Ulid::new()));
        if item.private {
            let write_result = (|| -> Result<(), std::io::Error> {
                let mut options = OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt as _;
                    options.mode(0o600);
                }
                let mut file = options.open(&restore_tmp)?;
                file.write_all(bytes)?;
                file.sync_all()?;
                Ok(())
            })();
            match write_result {
                Ok(()) => {
                    if fs::rename(&restore_tmp, &item.target).is_err() {
                        let _ = fs::remove_file(&restore_tmp);
                    }
                }
                Err(_) => {
                    let _ = fs::remove_file(&restore_tmp);
                }
            }
            return;
        }
        match fs::write(&restore_tmp, bytes) {
            Ok(()) => {
                if fs::rename(&restore_tmp, &item.target).is_err() {
                    let _ = fs::remove_file(&restore_tmp);
                }
            }
            Err(_) => {
                let _ = fs::remove_file(&restore_tmp);
            }
        }
    } else {
        let _ = fs::remove_file(&item.target);
    }
}

fn cleanup_uncommitted(staged: &[StagedFile], created_dirs: &[PathBuf]) {
    for item in staged {
        let _ = fs::remove_file(&item.temp);
    }
    for dir in created_dirs.iter().rev() {
        let _ = fs::remove_dir(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use radome_crypto::base64_encode;

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    fn sample_vault_json() -> String {
        format!(
            concat!(
                "{{\n",
                "  \"version\": 1,\n",
                "  \"kdf\": {{ \"memory_kib\": 1024, \"iterations\": 1, \"parallelism\": 1 }},\n",
                "  \"salt_b64\": \"{}\",\n",
                "  \"wrapped_dek_nonce_b64\": \"{}\",\n",
                "  \"wrapped_dek_b64\": \"{}\",\n",
                "  \"entries\": {{}}\n",
                "}}\n"
            ),
            base64_encode(&[7u8; 16]),
            base64_encode(&[9u8; 24]),
            base64_encode(&[3u8; 48]),
        )
    }

    fn make_bundle(files: Vec<(&str, &str)>) -> TeamBundle {
        TeamBundle {
            format: TEAM_BUNDLE_FORMAT.to_owned(),
            version: TEAM_BUNDLE_VERSION,
            exported_at: "2026-12-21T00:00:00Z".to_owned(),
            files: files
                .into_iter()
                .map(|(path, content)| TeamBundleFile {
                    path: path.to_owned(),
                    content: content.to_owned(),
                })
                .collect(),
            vault: TeamBundleVault::default(),
        }
    }

    fn build_sample_workspace(root: &Path) {
        write(
            &root.join(".radome/workspace.yaml"),
            "schema_version: 1\nid: ws_test\nname: Team\n",
        );
        write(
            &root.join(".radome/settings.yaml"),
            "schema_version: 1\nactive_env: dev\n",
        );
        write(&root.join(".radome/other.yaml"), "ignored: true\n");
        write(
            &root.join("environments/base.yaml"),
            "schema_version: 1\nname: base\nvariables:\n  BASE_URL: http://localhost:4010\n",
        );
        write(
            &root.join("environments/dev.yaml"),
            "schema_version: 1\nname: dev\nvariables: {}\n",
        );
        write(
            &root.join("collections/_folder.yaml"),
            "schema_version: 1\nname: Root\n",
        );
        write(
            &root.join("collections/users/01_login.req.yaml"),
            "schema_version: 1\nid: req_01\nname: Login\nprotocol: http\n",
        );
        write(&root.join("collections/notes.md"), "# Notes\n");
        write(&root.join("specs/api.proto"), "syntax = \"proto3\";\n");
        write(&root.join("specs/openapi.json"), "{}\n");

        // Ignored: disallowed extension, hidden files/dirs, and non-allowlisted dirs.
        write(&root.join("collections/image.png"), "not-a-bundle-file");
        write(&root.join("collections/.hidden.yaml"), "hidden: true\n");
        write(&root.join("collections/.tmp-partial.yaml"), "temp: true\n");
        write(
            &root.join("collections/.cache/secret.yaml"),
            "hidden-dir: true\n",
        );
        write(&root.join("other/ignored.yaml"), "ignored: true\n");
    }

    #[test]
    fn export_import_roundtrip_preserves_allowed_files_and_ignores_others() {
        let src = tempfile::tempdir().unwrap();
        build_sample_workspace(src.path());

        let bundle = build_team_bundle(src.path(), false).unwrap();
        assert_eq!(bundle.format, TEAM_BUNDLE_FORMAT);
        assert_eq!(bundle.version, TEAM_BUNDLE_VERSION);
        assert!(bundle.exported_at.contains('T'));
        assert!(bundle.exported_at.ends_with('Z'));
        assert_eq!(bundle.vault, TeamBundleVault::default());

        let paths: Vec<&str> = bundle.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                ".radome/settings.yaml",
                ".radome/workspace.yaml",
                "collections/_folder.yaml",
                "collections/notes.md",
                "collections/users/01_login.req.yaml",
                "environments/base.yaml",
                "environments/dev.yaml",
                "specs/api.proto",
                "specs/openapi.json",
            ]
        );
        for forbidden in [
            "image.png",
            ".hidden.yaml",
            ".tmp-partial",
            ".cache",
            "other.yaml",
        ] {
            assert!(
                bundle.files.iter().all(|f| !f.path.contains(forbidden)),
                "unexpected file `{forbidden}` exported"
            );
        }
        validate_team_bundle(&bundle).unwrap();

        let bundle_path = src.path().join("out/team.bundle.json");
        write_team_bundle_file(&bundle_path, &bundle).unwrap();
        let raw = fs::read_to_string(&bundle_path).unwrap();
        assert!(raw.ends_with('\n'));
        assert!(!raw.contains('\r'));
        let leftovers: Vec<String> = fs::read_dir(bundle_path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".tmp-"))
            .collect();
        assert_eq!(leftovers, Vec::<String>::new());

        let loaded = read_team_bundle_file(&bundle_path).unwrap();
        assert_eq!(loaded, bundle);

        let dst = tempfile::tempdir().unwrap();
        let report = import_team_bundle(dst.path(), &loaded, false, false).unwrap();
        assert_eq!(report.files_written, bundle.files.len());
        assert_eq!(
            report.paths,
            paths.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>()
        );
        assert!(!report.vault_imported);
        assert!(!report.vault_skipped_existing);
        for file in &bundle.files {
            let target = join_rel_path(dst.path(), &file.path);
            assert_eq!(fs::read_to_string(&target).unwrap(), file.content);
        }
        assert!(!dst.path().join("collections/image.png").exists());
        assert!(!dst.path().join(".radome/other.yaml").exists());
        assert!(!dst.path().join("other/ignored.yaml").exists());
        assert!(
            fs::read_dir(dst.path().join("collections"))
                .unwrap()
                .all(|entry| !entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .contains(".tmp-"))
        );
    }

    #[test]
    fn build_rejects_missing_root_and_non_directory_root() {
        let dir = tempfile::tempdir().unwrap();
        assert!(build_team_bundle(&dir.path().join("missing"), false).is_err());
        let file = dir.path().join("file.txt");
        fs::write(&file, "x").unwrap();
        assert!(build_team_bundle(&file, false).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn export_ignores_symlink_files_and_directories() {
        use std::os::unix::fs::symlink;

        let outside = tempfile::tempdir().unwrap();
        write(&outside.path().join("outside.yaml"), "secret: outside\n");

        let src = tempfile::tempdir().unwrap();
        write(
            &src.path().join(".radome/workspace.yaml"),
            "schema_version: 1\n",
        );
        write(&src.path().join("collections/ok.yaml"), "ok: true\n");
        write(&src.path().join("collections/ok.md"), "ok\n");
        symlink(
            outside.path().join("outside.yaml"),
            src.path().join("collections/link.yaml"),
        )
        .unwrap();
        symlink(outside.path(), src.path().join("collections/linked_dir")).unwrap();
        symlink(outside.path(), src.path().join("environments")).unwrap();
        symlink(
            outside.path().join("outside.yaml"),
            src.path().join(".radome/settings.yaml"),
        )
        .unwrap();

        let bundle = build_team_bundle(src.path(), false).unwrap();
        let paths: Vec<&str> = bundle.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                ".radome/workspace.yaml",
                "collections/ok.md",
                "collections/ok.yaml"
            ]
        );

        // A symlinked `.radome` directory must never leak files from outside the workspace.
        let outside_meta = tempfile::tempdir().unwrap();
        write(
            &outside_meta.path().join(".radome/workspace.yaml"),
            "leak: true\n",
        );
        let src2 = tempfile::tempdir().unwrap();
        symlink(outside_meta.path(), src2.path().join(".radome")).unwrap();
        let bundle2 = build_team_bundle(src2.path(), false).unwrap();
        assert_eq!(bundle2.files, Vec::<TeamBundleFile>::new());
    }

    #[cfg(unix)]
    #[test]
    fn export_rejects_non_utf8_paths() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt as _;

        let src = tempfile::tempdir().unwrap();
        fs::create_dir_all(src.path().join("collections")).unwrap();
        let name = OsString::from_vec(b"bad-\xff.yaml".to_vec());
        fs::write(src.path().join("collections").join(name), "x").unwrap();
        let err = build_team_bundle(src.path(), false).unwrap_err();
        assert!(
            matches!(err, CoreError::InvalidPath(_)),
            "unexpected error: {err:?}"
        );
    }

    #[test]
    fn vault_include_exclude_overwrite_and_skip_existing() {
        let src = tempfile::tempdir().unwrap();
        build_sample_workspace(src.path());
        let vault_json = sample_vault_json();
        write(&src.path().join(".radome/secrets.vault.enc"), &vault_json);

        // include_vault=false ignores the vault file entirely.
        let without = build_team_bundle(src.path(), false).unwrap();
        assert_eq!(without.vault, TeamBundleVault::default());
        assert!(without.files.iter().all(|f| f.path != TEAM_VAULT_REL_PATH));

        // include_vault=true embeds validated vault JSON separately from files.
        let with = build_team_bundle(src.path(), true).unwrap();
        assert!(with.vault.included);
        assert_eq!(with.vault.content.as_deref(), Some(vault_json.as_str()));
        assert!(with.files.iter().all(|f| f.path != TEAM_VAULT_REL_PATH));
        validate_team_bundle(&with).unwrap();

        // Export with include_vault=true requires a valid vault file.
        let missing = tempfile::tempdir().unwrap();
        build_sample_workspace(missing.path());
        assert!(build_team_bundle(missing.path(), true).is_err());
        write(
            &missing.path().join(".radome/secrets.vault.enc"),
            "{\"version\":1}",
        );
        assert!(build_team_bundle(missing.path(), true).is_err());

        // Import without an existing vault writes it with private permissions.
        let dst = tempfile::tempdir().unwrap();
        let report = import_team_bundle(dst.path(), &with, true, false).unwrap();
        assert!(report.vault_imported);
        assert!(!report.vault_skipped_existing);
        let imported_vault = dst.path().join(".radome/secrets.vault.enc");
        assert_eq!(fs::read_to_string(&imported_vault).unwrap(), vault_json);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(&imported_vault).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Existing vault is skipped when overwrite_vault=false.
        let new_vault = sample_vault_json().replace("\"entries\": {}", "\"entries\": { }");
        assert_ne!(new_vault, vault_json);
        let mut with_new = with.clone();
        with_new.vault.content = Some(new_vault.clone());
        validate_team_bundle(&with_new).unwrap();
        let report2 = import_team_bundle(dst.path(), &with_new, true, false).unwrap();
        assert!(!report2.vault_imported);
        assert!(report2.vault_skipped_existing);
        assert_eq!(fs::read_to_string(&imported_vault).unwrap(), vault_json);

        // overwrite_vault=true replaces the existing vault.
        let report3 = import_team_bundle(dst.path(), &with_new, true, true).unwrap();
        assert!(report3.vault_imported);
        assert!(!report3.vault_skipped_existing);
        assert_eq!(fs::read_to_string(&imported_vault).unwrap(), new_vault);

        // include_vault=false leaves the existing vault untouched.
        let report4 = import_team_bundle(dst.path(), &with_new, false, true).unwrap();
        assert!(!report4.vault_imported);
        assert!(!report4.vault_skipped_existing);
        assert_eq!(fs::read_to_string(&imported_vault).unwrap(), new_vault);

        // Invalid vault JSON is rejected when include_vault=true without writing any files.
        let dst_bad = tempfile::tempdir().unwrap();
        let mut bad_vault = with.clone();
        bad_vault.vault.content = Some("not-json".to_owned());
        assert!(validate_team_bundle(&bad_vault).is_ok());
        assert!(import_team_bundle(dst_bad.path(), &bad_vault, true, false).is_err());
        assert!(!dst_bad.path().join(".radome/workspace.yaml").exists());
        assert!(!dst_bad.path().join(".radome/secrets.vault.enc").exists());
        // With include_vault=false the opaque vault field is ignored.
        let report_ignored = import_team_bundle(dst_bad.path(), &bad_vault, false, false).unwrap();
        assert!(!report_ignored.vault_imported);
        assert!(!report_ignored.vault_skipped_existing);
        assert!(dst_bad.path().join(".radome/workspace.yaml").exists());
    }

    #[test]
    fn validate_rejects_traversal_disallowed_extensions_duplicates_and_limits() {
        let bad_paths = [
            "../escape.yaml",
            "/abs/path.yaml",
            "C:\\Windows\\evil.yaml",
            "collections/../../escape.yaml",
            "collections\\evil.yaml",
            "..\\escape.yaml",
            "collections/notes.exe",
            "collections/noextension",
            "collections/.yaml",
            "collections//notes.yaml",
            "./collections/notes.yaml",
            "collections/notes.yaml/",
            "collections/no\u{0000}pe.yaml",
            "collections/line\nbreak.yaml",
            ".radome/secrets.vault.enc",
            ".radome/other.yaml",
            "other/notes.yaml",
            "specs/../collections/notes.yaml",
            "",
        ];
        for bad in bad_paths {
            let bundle = make_bundle(vec![(bad, "content")]);
            assert!(
                validate_team_bundle(&bundle).is_err(),
                "bundle path should be rejected: {bad:?}"
            );
        }

        // Importing a traversal bundle fails before writing anything.
        let root = tempfile::tempdir().unwrap();
        let traversal = make_bundle(vec![("collections/../escape.yaml", "x")]);
        assert!(import_team_bundle(root.path(), &traversal, false, false).is_err());
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);

        // Duplicate paths and path/directory conflicts.
        let dup = make_bundle(vec![
            ("collections/a.yaml", "1"),
            ("collections/a.yaml", "2"),
        ]);
        assert!(validate_team_bundle(&dup).is_err());
        let conflict = make_bundle(vec![
            ("collections/a.yaml", "1"),
            ("collections/a.yaml/b.yaml", "2"),
        ]);
        assert!(validate_team_bundle(&conflict).is_err());

        // Format / version / vault consistency.
        let mut bad_format = make_bundle(vec![]);
        bad_format.format = "other".to_owned();
        assert!(validate_team_bundle(&bad_format).is_err());
        let mut bad_version = make_bundle(vec![]);
        bad_version.version = 2;
        assert!(validate_team_bundle(&bad_version).is_err());
        let mut missing_vault_content = make_bundle(vec![]);
        missing_vault_content.vault = TeamBundleVault {
            included: true,
            content: None,
        };
        assert!(validate_team_bundle(&missing_vault_content).is_err());

        // File count cap.
        let too_many: Vec<(String, &str)> = (0..=MAX_BUNDLE_FILES)
            .map(|i| (format!("collections/f{i}.yaml"), "x"))
            .collect();
        let too_many_refs: Vec<(&str, &str)> = too_many
            .iter()
            .map(|(path, content)| (path.as_str(), *content))
            .collect();
        assert!(validate_team_bundle(&make_bundle(too_many_refs)).is_err());

        // Per-file size cap.
        let oversized = "a".repeat(MAX_BUNDLE_FILE_BYTES + 1);
        let bundle = make_bundle(vec![("collections/big.yaml", oversized.as_str())]);
        assert!(validate_team_bundle(&bundle).is_err());

        // Total content cap (each file valid, sum exceeds 16 MiB).
        let chunk = "a".repeat(MAX_BUNDLE_FILE_BYTES);
        let bundle = make_bundle(vec![
            ("collections/f1.yaml", chunk.as_str()),
            ("collections/f2.yaml", chunk.as_str()),
            ("collections/f3.yaml", chunk.as_str()),
            ("collections/f4.yaml", chunk.as_str()),
            ("collections/f5.yaml", chunk.as_str()),
        ]);
        assert!(validate_team_bundle(&bundle).is_err());
    }

    #[test]
    fn import_is_all_or_nothing_overlays_and_rejects_bad_destinations() {
        // Overlay: unrelated existing files are preserved, existing allowed files are overwritten.
        let root = tempfile::tempdir().unwrap();
        write(
            &root.path().join("collections/keep.req.yaml"),
            "keep: true\n",
        );
        write(&root.path().join("collections/notes.md"), "old notes\n");
        let bundle = make_bundle(vec![
            ("collections/notes.md", "new notes\n"),
            ("environments/base.yaml", "schema_version: 1\nname: base\n"),
        ]);
        let report = import_team_bundle(root.path(), &bundle, false, false).unwrap();
        assert_eq!(report.files_written, 2);
        assert_eq!(
            fs::read_to_string(root.path().join("collections/keep.req.yaml")).unwrap(),
            "keep: true\n"
        );
        assert_eq!(
            fs::read_to_string(root.path().join("collections/notes.md")).unwrap(),
            "new notes\n"
        );
        assert_eq!(
            fs::read_to_string(root.path().join("environments/base.yaml")).unwrap(),
            "schema_version: 1\nname: base\n"
        );

        // All-or-nothing: if one destination is an existing directory, nothing is written.
        let root2 = tempfile::tempdir().unwrap();
        fs::create_dir_all(root2.path().join("collections/blocked.yaml")).unwrap();
        let bundle2 = make_bundle(vec![
            ("collections/a_new.yaml", "a\n"),
            ("collections/blocked.yaml", "b\n"),
        ]);
        assert!(import_team_bundle(root2.path(), &bundle2, false, false).is_err());
        assert!(!root2.path().join("collections/a_new.yaml").exists());
        assert!(root2.path().join("collections/blocked.yaml").is_dir());

        // Importing into a not-yet-created root directory creates it.
        let base = tempfile::tempdir().unwrap();
        let fresh_root = base.path().join("fresh-workspace");
        let report = import_team_bundle(&fresh_root, &bundle, false, false).unwrap();
        assert_eq!(report.files_written, 2);
        assert_eq!(
            fs::read_to_string(fresh_root.join("collections/notes.md")).unwrap(),
            "new notes\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn import_rejects_symlink_destinations() {
        use std::os::unix::fs::symlink;

        let outside = tempfile::tempdir().unwrap();

        // Symlinked parent directory.
        let root = tempfile::tempdir().unwrap();
        symlink(outside.path(), root.path().join("collections")).unwrap();
        let bundle = make_bundle(vec![("collections/a.yaml", "a\n")]);
        assert!(import_team_bundle(root.path(), &bundle, false, false).is_err());
        assert!(!outside.path().join("a.yaml").exists());

        // Existing symlink at the final target path (dangling).
        let root2 = tempfile::tempdir().unwrap();
        fs::create_dir_all(root2.path().join("collections")).unwrap();
        symlink(
            outside.path().join("existing.yaml"),
            root2.path().join("collections/a.yaml"),
        )
        .unwrap();
        assert!(import_team_bundle(root2.path(), &bundle, false, false).is_err());
        assert!(!outside.path().join("existing.yaml").exists());

        // `.radome` as a symlink rejects workspace/vault writes as well.
        let root3 = tempfile::tempdir().unwrap();
        symlink(outside.path(), root3.path().join(".radome")).unwrap();
        let bundle3 = make_bundle(vec![(".radome/workspace.yaml", "schema_version: 1\n")]);
        assert!(import_team_bundle(root3.path(), &bundle3, false, false).is_err());
        assert!(!outside.path().join("workspace.yaml").exists());
    }

    #[test]
    fn write_and_read_enforce_size_limits_and_reject_bad_files() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = make_bundle(vec![("collections/a.yaml", "a: 1\n")]);
        let path = dir.path().join("nested/out.json");
        write_team_bundle_file(&path, &bundle).unwrap();
        assert_eq!(read_team_bundle_file(&path).unwrap(), bundle);

        // Writing over an existing directory is rejected.
        let dir_target = dir.path().join("target-dir");
        fs::create_dir_all(&dir_target).unwrap();
        assert!(write_team_bundle_file(&dir_target, &bundle).is_err());

        // Reading missing / malformed / invalid / oversized bundles fails.
        assert!(read_team_bundle_file(&dir.path().join("missing.json")).is_err());

        let malformed = dir.path().join("malformed.json");
        fs::write(&malformed, "{not json").unwrap();
        assert!(read_team_bundle_file(&malformed).is_err());

        let invalid_bundle = dir.path().join("invalid.json");
        let mut bad = bundle.clone();
        bad.files[0].path = "../escape.yaml".to_owned();
        fs::write(&invalid_bundle, serde_json::to_string(&bad).unwrap()).unwrap();
        assert!(read_team_bundle_file(&invalid_bundle).is_err());

        let oversized = dir.path().join("oversized.json");
        fs::write(&oversized, " ".repeat(MAX_BUNDLE_BYTES + 1)).unwrap();
        assert!(read_team_bundle_file(&oversized).is_err());

        // Write cap is 15 MiB even when content fits within the 16 MiB validation cap.
        let chunk = "a".repeat(MAX_BUNDLE_FILE_BYTES);
        let large = make_bundle(vec![
            ("collections/f1.yaml", chunk.as_str()),
            ("collections/f2.yaml", chunk.as_str()),
            ("collections/f3.yaml", chunk.as_str()),
            ("collections/f4.yaml", chunk.as_str()),
        ]);
        validate_team_bundle(&large).unwrap();
        let large_path = dir.path().join("large.json");
        assert!(write_team_bundle_file(&large_path, &large).is_err());
        assert!(!large_path.exists());
        let leftovers: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".tmp-"))
            .collect();
        assert_eq!(leftovers, Vec::<String>::new());
    }

    #[test]
    fn validate_rejects_case_insensitive_duplicates_and_path_conflicts() {
        let dup = make_bundle(vec![
            ("collections/A.yaml", "1"),
            ("collections/a.yaml", "2"),
        ]);
        let err = validate_team_bundle(&dup).unwrap_err();
        assert!(matches!(err, CoreError::InvalidPath(msg) if msg.contains("case-insensitive")));

        let prefix_conflict = make_bundle(vec![
            ("collections/A.yaml", "1"),
            ("collections/a.yaml/b.yaml", "2"),
        ]);
        assert!(validate_team_bundle(&prefix_conflict).is_err());
    }

    #[test]
    fn validate_rejects_colon_and_reserved_device_paths() {
        for bad in [
            "collections/a:b.yaml",
            "collections/CON.yaml",
            "collections/con.txt",
            "collections/nul.yaml",
            "collections/LPT1.yaml",
        ] {
            let bundle = make_bundle(vec![(bad, "x")]);
            assert!(
                validate_team_bundle(&bundle).is_err(),
                "bundle path should be rejected: {bad:?}"
            );
        }
    }

    #[test]
    fn validate_rejects_vault_content_when_not_included() {
        let mut bundle = make_bundle(vec![]);
        bundle.vault = TeamBundleVault {
            included: false,
            content: Some(sample_vault_json()),
        };
        let err = validate_team_bundle(&bundle).unwrap_err();
        assert!(matches!(
            err,
            CoreError::InvalidPath(msg) if msg.contains("included=false")
        ));
    }

    #[cfg(unix)]
    #[test]
    fn restore_backup_writes_private_files_with_owner_only_permissions() {
        use std::os::unix::fs::PermissionsExt as _;

        let root = tempfile::tempdir().unwrap();
        let target = root.path().join(".radome/secrets.vault.enc");
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, b"new").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();

        let item = StagedFile {
            target: target.clone(),
            temp: root.path().join(".radome/.secrets.vault.enc.tmp-unused"),
            backup: Some(b"old".to_vec()),
            private: true,
        };
        restore_backup(&item);
        assert_eq!(fs::read(&target).unwrap(), b"old");
        let mode = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        fs::create_dir_all(root.path().join("collections")).unwrap();
        let non_private = StagedFile {
            target: root.path().join("collections/a.yaml"),
            temp: root.path().join("collections/.a.yaml.tmp-unused"),
            backup: Some(b"old".to_vec()),
            private: false,
        };
        restore_backup(&non_private);
        assert_eq!(
            fs::read(root.path().join("collections/a.yaml")).unwrap(),
            b"old"
        );
    }
}
