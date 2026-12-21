//! Persistent encrypted workspace vault (`.radome/secrets.vault.enc`), Team/Company
//! sharing policy (`.radome/team-policy.yaml`), and zero-plaintext Team Bundle export/import.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use radome_compat::looks_like_secret_key;
use radome_core::{
    EnvironmentFile, HeaderItem, TEAM_POLICY_FILENAME, TeamPolicy, VAULT_FILENAME,
    WORKSPACE_META_DIR, WorkspaceAiPolicy, WorkspaceConfig, normalize_posix_rel_path, read_yaml,
    resolve_workspace_rel_path, write_yaml_lf,
};
use radome_crypto::{EncryptedVault, KdfParams, SecretString};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::{
    AppCoreState, MAX_REQUEST_BODY_BYTES, StoredVaultSecret, effective_ai_policy, now_rfc3339,
};

pub(crate) struct UnlockedVaultSlot {
    pub(crate) vault: EncryptedVault,
    pub(crate) path: PathBuf,
    pub(crate) kdf: KdfParams,
}

impl std::fmt::Debug for UnlockedVaultSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UnlockedVaultSlot")
            .field("path", &self.path)
            .field("kdf", &self.kdf)
            .field("entry_count", &self.vault.keys().len())
            .finish()
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultStatusDto {
    pub exists: bool,
    pub unlocked: bool,
    pub secret_count: usize,
    pub vault_path: Option<String>,
    pub kdf_summary: String,
}

const fn default_true_dto() -> bool {
    true
}

fn default_prod_env_names_dto() -> Vec<String> {
    vec!["production".to_owned(), "prod".to_owned()]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamPolicyDto {
    #[serde(default)]
    pub team_name: String,
    #[serde(default)]
    pub organization: String,
    #[serde(default)]
    pub ai_policy: WorkspaceAiPolicy,
    #[serde(default = "default_true_dto")]
    pub require_prod_confirmation: bool,
    #[serde(default = "default_prod_env_names_dto")]
    pub production_env_names: Vec<String>,
    #[serde(default)]
    pub default_headers: Vec<(String, String)>,
    #[serde(default)]
    pub shared_notes: String,
}

impl From<TeamPolicy> for TeamPolicyDto {
    fn from(p: TeamPolicy) -> Self {
        Self {
            team_name: p.team_name,
            organization: p.organization,
            ai_policy: p.ai_policy,
            require_prod_confirmation: p.require_prod_confirmation,
            production_env_names: p.production_env_names,
            default_headers: p
                .default_headers
                .into_iter()
                .filter(|h| h.enabled)
                .map(|h| (h.name, h.value))
                .collect(),
            shared_notes: p.shared_notes,
        }
    }
}

impl From<TeamPolicyDto> for TeamPolicy {
    fn from(dto: TeamPolicyDto) -> Self {
        Self {
            schema_version: radome_core::SCHEMA_VERSION,
            team_name: dto.team_name,
            organization: dto.organization,
            ai_policy: dto.ai_policy,
            require_prod_confirmation: dto.require_prod_confirmation,
            production_env_names: if dto.production_env_names.is_empty() {
                default_prod_env_names_dto()
            } else {
                dto.production_env_names
            },
            default_headers: dto
                .default_headers
                .into_iter()
                .map(|(name, value)| HeaderItem {
                    name,
                    value,
                    enabled: true,
                })
                .collect(),
            shared_notes: dto.shared_notes,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamBundleExportDto {
    pub bundle_version: u32,
    pub exported_at: String,
    pub workspace_name: String,
    pub includes_encrypted_vault: bool,
    pub request_count: usize,
    pub environment_count: usize,
    pub spec_count: usize,
    pub redacted_secret_count: usize,
    pub bundle_json: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamBundleImportResult {
    pub workspace_name: String,
    pub requests_imported: usize,
    pub environments_imported: usize,
    pub specs_imported: usize,
    pub team_policy_imported: bool,
    pub encrypted_vault_imported: bool,
    pub skipped_existing: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TeamBundlePayload {
    bundle_version: u32,
    exported_at: String,
    workspace_name: String,
    ai_policy: WorkspaceAiPolicy,
    #[serde(default)]
    team_policy: Option<TeamPolicy>,
    #[serde(default)]
    environments: BTreeMap<String, EnvironmentFile>,
    #[serde(default)]
    collections: BTreeMap<String, String>,
    #[serde(default)]
    specs: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    encrypted_vault_json: Option<String>,
}

fn format_kdf_summary(kdf: KdfParams) -> String {
    format!(
        "Argon2id ({} MiB, {} iter, p={}) + XChaCha20-Poly1305",
        kdf.memory_kib / 1024,
        kdf.iterations,
        kdf.parallelism
    )
}

fn default_kdf_params() -> KdfParams {
    #[cfg(test)]
    {
        KdfParams {
            memory_kib: 1_024,
            iterations: 1,
            parallelism: 1,
        }
    }
    #[cfg(not(test))]
    {
        KdfParams::PRODUCTION
    }
}

const MAX_TEAM_VAULT_MEMORY_KIB: u32 = 65_536;
const MAX_TEAM_VAULT_ITERATIONS: u32 = 3;
const MAX_TEAM_VAULT_PARALLELISM: u32 = 4;

fn team_kdf_within_limits(kdf: KdfParams) -> bool {
    kdf.memory_kib <= MAX_TEAM_VAULT_MEMORY_KIB
        && kdf.iterations <= MAX_TEAM_VAULT_ITERATIONS
        && kdf.parallelism <= MAX_TEAM_VAULT_PARALLELISM
}

impl AppCoreState {
    pub(crate) fn require_workspace_root(&self) -> Result<PathBuf, String> {
        let guard = self
            .workspace_root
            .read()
            .map_err(|_| "failed to acquire workspace lock".to_owned())?;
        guard
            .clone()
            .ok_or_else(|| "no Radome workspace is currently open".to_owned())
    }

    fn ensure_radome_dir_usable(root: &Path) -> Result<(), String> {
        let meta_dir = root.join(WORKSPACE_META_DIR);
        match fs::symlink_metadata(&meta_dir) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(".radome directory must not be a symlink".to_owned());
                }
                if !meta.is_dir() {
                    return Err(".radome path must be a directory".to_owned());
                }
                Ok(())
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err.to_string()),
        }
    }

    fn vault_file_path(&self) -> Result<Option<PathBuf>, String> {
        let guard = self
            .workspace_root
            .read()
            .map_err(|_| "failed to acquire workspace lock".to_owned())?;
        Ok(guard
            .as_ref()
            .map(|root| root.join(WORKSPACE_META_DIR).join(VAULT_FILENAME)))
    }

    pub fn vault_status(&self) -> Result<VaultStatusDto, String> {
        let vault_path = self.vault_file_path()?;
        let exists = vault_path.as_ref().is_some_and(|p| p.is_file());
        let (unlocked, kdf) = {
            let guard = self
                .unlocked_vault
                .read()
                .map_err(|_| "failed to acquire unlocked vault lock".to_owned())?;
            match guard.as_ref() {
                Some(slot) => (true, slot.kdf),
                None => (false, KdfParams::PRODUCTION),
            }
        };
        let secret_count = {
            let guard = self
                .vault_secrets
                .read()
                .map_err(|_| "failed to acquire vault read lock".to_owned())?;
            guard.len()
        };
        Ok(VaultStatusDto {
            exists,
            unlocked,
            secret_count,
            vault_path: vault_path.map(|p| p.to_string_lossy().into_owned()),
            kdf_summary: format_kdf_summary(kdf),
        })
    }

    pub fn vault_unlock_or_init(&self, passphrase: String) -> Result<VaultStatusDto, String> {
        let pass: SecretString = Zeroizing::new(passphrase);
        if pass.trim().is_empty() {
            return Err("vault passphrase must not be empty".to_owned());
        }
        let root = self.require_workspace_root()?;
        Self::ensure_radome_dir_usable(&root)?;
        let path = root.join(WORKSPACE_META_DIR).join(VAULT_FILENAME);
        let kdf = default_kdf_params();

        let existing_meta = match fs::symlink_metadata(&path) {
            Ok(meta) => Some(meta),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => return Err(err.to_string()),
        };
        let vault = if let Some(meta) = existing_meta {
            if meta.file_type().is_symlink() {
                return Err("team vault file must not be a symlink".to_owned());
            }
            if !meta.is_file() {
                return Err("team vault file must be a regular file".to_owned());
            }
            if meta.len() > radome_crypto::MAX_VAULT_FILE_BYTES {
                return Err("team vault file is too large".to_owned());
            }
            let raw = fs::read_to_string(&path).map_err(|err| err.to_string())?;
            let file_kdf = radome_crypto::vault_kdf_params_from_json(&raw)
                .map_err(|err| format!("invalid passphrase or corrupted vault: {err}"))?;
            if !team_kdf_within_limits(file_kdf) {
                return Err("team vault KDF parameters exceed supported limits".to_owned());
            }
            let opened = EncryptedVault::from_json(&raw, &pass).map_err(|err| err.to_string())?;
            // Hydrate in-memory zeroized secret store from decrypted vault entries.
            let now = now_rfc3339();
            let mut hydrated: BTreeMap<String, StoredVaultSecret> = BTreeMap::new();
            for key in opened.keys() {
                if let Some(secret) = opened.get(&key).map_err(|err| err.to_string())? {
                    hydrated.insert(
                        key,
                        StoredVaultSecret {
                            value: secret,
                            updated_at: now.clone(),
                        },
                    );
                }
            }
            let mut secrets_guard = self
                .vault_secrets
                .write()
                .map_err(|_| "failed to acquire vault write lock".to_owned())?;
            for (k, v) in hydrated {
                secrets_guard.insert(k, v);
            }
            opened
        } else {
            let mut created = EncryptedVault::create(&pass, kdf).map_err(|err| err.to_string())?;
            // Persist any currently loaded in-memory secrets into the newly initialized vault.
            let snapshot = self.known_secrets()?;
            for (key, value) in snapshot {
                created.set(&key, &value).map_err(|err| err.to_string())?;
            }
            created.save(&path).map_err(|err| err.to_string())?;
            created
        };

        {
            let mut slot_guard = self
                .unlocked_vault
                .write()
                .map_err(|_| "failed to acquire unlocked vault write lock".to_owned())?;
            *slot_guard = Some(UnlockedVaultSlot { vault, path, kdf });
        }

        self.vault_status()
    }

    pub fn vault_lock(&self) -> Result<VaultStatusDto, String> {
        {
            let mut slot_guard = self
                .unlocked_vault
                .write()
                .map_err(|_| "failed to acquire unlocked vault write lock".to_owned())?;
            *slot_guard = None;
        }
        {
            let mut secrets_guard = self
                .vault_secrets
                .write()
                .map_err(|_| "failed to acquire vault write lock".to_owned())?;
            secrets_guard.clear();
        }
        self.vault_status()
    }

    pub fn vault_rotate_passphrase(
        &self,
        current_passphrase: String,
        new_passphrase: String,
    ) -> Result<VaultStatusDto, String> {
        let current: SecretString = Zeroizing::new(current_passphrase);
        let next: SecretString = Zeroizing::new(new_passphrase);
        if current.trim().is_empty() || next.trim().is_empty() {
            return Err("both currentPassphrase and newPassphrase must be non-empty".to_owned());
        }
        let root = self.require_workspace_root()?;
        Self::ensure_radome_dir_usable(&root)?;
        let path = root.join(WORKSPACE_META_DIR).join(VAULT_FILENAME);
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Err(
                    "encrypted vault file does not exist yet; initialize it first".to_owned(),
                );
            }
            Err(err) => return Err(err.to_string()),
        };
        if meta.file_type().is_symlink() {
            return Err("team vault file must not be a symlink".to_owned());
        }
        if !meta.is_file() {
            return Err("encrypted vault file does not exist yet; initialize it first".to_owned());
        }
        if meta.len() > radome_crypto::MAX_VAULT_FILE_BYTES {
            return Err("team vault file is too large".to_owned());
        }
        let raw = fs::read_to_string(&path).map_err(|err| err.to_string())?;
        let current_kdf = radome_crypto::vault_kdf_params_from_json(&raw)
            .map_err(|err| format!("invalid passphrase or corrupted vault: {err}"))?;
        if !team_kdf_within_limits(current_kdf) {
            return Err("team vault KDF parameters exceed supported limits".to_owned());
        }
        let old_vault = EncryptedVault::from_json(&raw, &current).map_err(|err| err.to_string())?;
        let kdf = default_kdf_params();
        let mut rotated = EncryptedVault::create(&next, kdf).map_err(|err| err.to_string())?;
        let mut refreshed: BTreeMap<String, StoredVaultSecret> = BTreeMap::new();
        let now = now_rfc3339();
        for key in old_vault.keys() {
            if let Some(secret) = old_vault.get(&key).map_err(|err| err.to_string())? {
                rotated.set(&key, &secret).map_err(|err| err.to_string())?;
                refreshed.insert(
                    key,
                    StoredVaultSecret {
                        value: secret,
                        updated_at: now.clone(),
                    },
                );
            }
        }
        rotated.save(&path).map_err(|err| err.to_string())?;

        {
            let mut secrets_guard = self
                .vault_secrets
                .write()
                .map_err(|_| "failed to acquire vault write lock".to_owned())?;
            *secrets_guard = refreshed;
        }
        {
            let mut slot_guard = self
                .unlocked_vault
                .write()
                .map_err(|_| "failed to acquire unlocked vault write lock".to_owned())?;
            *slot_guard = Some(UnlockedVaultSlot {
                vault: rotated,
                path,
                kdf,
            });
        }
        self.vault_status()
    }

    pub(crate) fn persist_secret_to_unlocked_vault(
        &self,
        key: &str,
        value: &SecretString,
    ) -> Result<(), String> {
        let mut slot_guard = self
            .unlocked_vault
            .write()
            .map_err(|_| "failed to acquire unlocked vault write lock".to_owned())?;
        if let Some(slot) = slot_guard.as_mut() {
            let mut updated = slot.vault.clone();
            updated.set(key, value).map_err(|err| err.to_string())?;
            updated.save(&slot.path).map_err(|err| err.to_string())?;
            slot.vault = updated;
        }
        Ok(())
    }

    pub(crate) fn delete_secret_from_unlocked_vault(&self, key: &str) -> Result<(), String> {
        let mut slot_guard = self
            .unlocked_vault
            .write()
            .map_err(|_| "failed to acquire unlocked vault write lock".to_owned())?;
        if let Some(slot) = slot_guard.as_mut() {
            let mut updated = slot.vault.clone();
            let removed = updated.remove(key);
            if removed {
                updated.save(&slot.path).map_err(|err| err.to_string())?;
                slot.vault = updated;
            }
        }
        Ok(())
    }

    pub fn get_team_policy(&self) -> Result<TeamPolicyDto, String> {
        let stored_ai = self.stored_ai_policy()?;
        let root_opt = {
            let guard = self
                .workspace_root
                .read()
                .map_err(|_| "failed to acquire workspace lock".to_owned())?;
            guard.clone()
        };
        let Some(root) = root_opt else {
            let mut dto = TeamPolicyDto::from(TeamPolicy::default());
            dto.ai_policy = stored_ai;
            return Ok(dto);
        };
        let policy_path = root.join(WORKSPACE_META_DIR).join(TEAM_POLICY_FILENAME);
        if policy_path.is_file() {
            let policy: TeamPolicy = read_yaml(&policy_path).map_err(|err| err.to_string())?;
            let mut dto = TeamPolicyDto::from(policy);
            dto.ai_policy = effective_ai_policy(stored_ai, dto.ai_policy);
            Ok(dto)
        } else {
            let mut dto = TeamPolicyDto::from(TeamPolicy::default());
            dto.ai_policy = stored_ai;
            Ok(dto)
        }
    }

    pub fn save_team_policy(&self, policy: TeamPolicyDto) -> Result<TeamPolicyDto, String> {
        let root = self.require_workspace_root()?;
        let stored_ai = self.stored_ai_policy()?;
        let mut core_policy = TeamPolicy::from(policy);
        // Never allow loosening workspace AI policy floor.
        core_policy.ai_policy = effective_ai_policy(stored_ai, core_policy.ai_policy);

        let policy_path = root.join(WORKSPACE_META_DIR).join(TEAM_POLICY_FILENAME);
        write_yaml_lf(&policy_path, &core_policy).map_err(|err| err.to_string())?;

        // Tighten in-memory AI policy if team policy is stricter.
        let mut ai_guard = self
            .workspace_ai_policy
            .write()
            .map_err(|_| "failed to acquire workspace AI policy lock".to_owned())?;
        *ai_guard = effective_ai_policy(*ai_guard, core_policy.ai_policy);

        Ok(TeamPolicyDto::from(core_policy))
    }

    #[allow(clippy::too_many_lines)]
    pub fn export_team_bundle(
        &self,
        include_encrypted_vault: bool,
    ) -> Result<TeamBundleExportDto, String> {
        let root = self.require_workspace_root()?;
        let ws_file = root.join(WORKSPACE_META_DIR).join("workspace.yaml");
        let ws_cfg: WorkspaceConfig = if ws_file.is_file() {
            read_yaml(&ws_file).map_err(|err| err.to_string())?
        } else {
            WorkspaceConfig::new("Radome Workspace")
        };

        let policy_path = root.join(WORKSPACE_META_DIR).join(TEAM_POLICY_FILENAME);
        let team_policy: Option<TeamPolicy> = if policy_path.is_file() {
            Some(read_yaml(&policy_path).map_err(|err| err.to_string())?)
        } else {
            None
        };

        let known_secrets = self.known_secrets()?;
        let mut redacted_secret_count = 0usize;

        // Collect & scrub environments (strictly replacing any accidental plaintext secret values).
        let mut environments: BTreeMap<String, EnvironmentFile> = BTreeMap::new();
        let envs_dir = root.join("environments");
        if envs_dir.is_dir() {
            for entry in fs::read_dir(&envs_dir).map_err(|err| err.to_string())? {
                let entry = entry.map_err(|err| err.to_string())?;
                let path = entry.path();
                if entry.file_type().is_ok_and(|ft| ft.is_file())
                    && path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                        e.eq_ignore_ascii_case("yaml") || e.eq_ignore_ascii_case("yml")
                    })
                {
                    let mut env_file: EnvironmentFile =
                        read_yaml(&path).map_err(|err| err.to_string())?;
                    for (k, v) in &mut env_file.variables {
                        for (sec_name, sec_val) in &known_secrets {
                            let s = sec_val.as_str();
                            if s.len() >= 4 && v.contains(s) {
                                *v = v.replace(s, &format!("{{{{ secret.{sec_name} }}}}"));
                                redacted_secret_count += 1;
                            }
                        }
                        let already_safe = v.trim().is_empty()
                            || v.trim().starts_with("$secret:")
                            || (v.contains("{{") && v.contains("}}"));
                        if !already_safe && looks_like_secret_key(k) {
                            *v = format!("$secret:{}", k.to_ascii_uppercase());
                            redacted_secret_count += 1;
                        }
                    }
                    let rel_name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("env.yaml")
                        .to_owned();
                    environments.insert(rel_name, env_file);
                }
            }
        }

        let mut collections = BTreeMap::new();
        let collections_dir = root.join("collections");
        if collections_dir.is_dir() {
            collect_text_files_scrubbed(
                &collections_dir,
                &collections_dir,
                &known_secrets,
                &mut collections,
                &mut redacted_secret_count,
            )?;
        }

        let mut specs = BTreeMap::new();
        let specs_dir = root.join("specs");
        if specs_dir.is_dir() {
            collect_text_files_scrubbed(
                &specs_dir,
                &specs_dir,
                &known_secrets,
                &mut specs,
                &mut redacted_secret_count,
            )?;
        }

        let encrypted_vault_json = if include_encrypted_vault {
            let vault_path = root.join(WORKSPACE_META_DIR).join(VAULT_FILENAME);
            if vault_path.is_file() {
                let raw = fs::read_to_string(&vault_path).map_err(|err| err.to_string())?;
                // Verify it parses as JSON envelope before exporting ciphertext.
                let parsed: serde_json::Value = serde_json::from_str(&raw)
                    .map_err(|err| format!("corrupt vault file: {err}"))?;
                if parsed.get("wrapped_dek_b64").is_none() {
                    return Err("refusing to export invalid encrypted vault envelope".to_owned());
                }
                Some(raw)
            } else {
                None
            }
        } else {
            None
        };

        let exported_at = now_rfc3339();
        let request_count = collections
            .keys()
            .filter(|k| k.ends_with(".req.yaml"))
            .count();
        let environment_count = environments.len();
        let spec_count = specs.len();
        let has_vault_blob = encrypted_vault_json.is_some();

        let payload = TeamBundlePayload {
            bundle_version: 1,
            exported_at: exported_at.clone(),
            workspace_name: ws_cfg.name.clone(),
            ai_policy: effective_ai_policy(ws_cfg.ai_policy, self.stored_ai_policy()?),
            team_policy,
            environments,
            collections,
            specs,
            encrypted_vault_json,
        };
        let bundle_json = serde_json::to_string_pretty(&payload).map_err(|err| err.to_string())?;

        Ok(TeamBundleExportDto {
            bundle_version: 1,
            exported_at,
            workspace_name: ws_cfg.name,
            includes_encrypted_vault: has_vault_blob,
            request_count,
            environment_count,
            spec_count,
            redacted_secret_count,
            bundle_json,
        })
    }

    #[allow(clippy::too_many_lines)]
    pub fn import_team_bundle(
        &self,
        bundle_json: &str,
        overwrite_existing: bool,
    ) -> Result<TeamBundleImportResult, String> {
        if bundle_json.len() > MAX_REQUEST_BODY_BYTES {
            return Err(format!(
                "team bundle JSON exceeds maximum allowed size ({} > {MAX_REQUEST_BODY_BYTES} bytes)",
                bundle_json.len()
            ));
        }
        let root = self.require_workspace_root()?;
        Self::ensure_radome_dir_usable(&root)?;
        let stored_ai = self.stored_ai_policy()?;
        let payload: TeamBundlePayload = serde_json::from_str(bundle_json)
            .map_err(|err| format!("invalid team bundle JSON: {err}"))?;
        if payload.bundle_version != 1 {
            return Err(format!(
                "unsupported team bundle version {}",
                payload.bundle_version
            ));
        }

        let mut requests_imported = 0usize;
        let mut environments_imported = 0usize;
        let mut specs_imported = 0usize;
        let mut skipped_existing = 0usize;
        let mut warnings = Vec::new();
        let mut team_policy_imported = false;
        let mut encrypted_vault_imported = false;

        if let Some(mut policy) = payload.team_policy {
            // Never allow an imported bundle to loosen the workspace's enforced AI policy floor.
            policy.ai_policy = effective_ai_policy(stored_ai, policy.ai_policy);
            let policy_path = root.join(WORKSPACE_META_DIR).join(TEAM_POLICY_FILENAME);
            if overwrite_existing || !policy_path.exists() {
                write_yaml_lf(&policy_path, &policy).map_err(|err| err.to_string())?;
                if let Ok(mut ai_guard) = self.workspace_ai_policy.write() {
                    *ai_guard = effective_ai_policy(*ai_guard, policy.ai_policy);
                }
                team_policy_imported = true;
            } else {
                skipped_existing += 1;
            }
        }

        for (file_name, env_file) in payload.environments {
            let safe_rel = normalize_posix_rel_path(Path::new(&file_name))
                .map_err(|err| format!("unsafe environment path `{file_name}`: {err}"))?;
            if safe_rel.contains('/') {
                return Err(format!(
                    "environment entry `{file_name}` must be a top-level filename"
                ));
            }
            let has_yaml_ext = Path::new(&safe_rel)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("yaml") || e.eq_ignore_ascii_case("yml"));
            if !has_yaml_ext {
                return Err(format!(
                    "environment entry `{file_name}` must end with `.yaml` or `.yml`"
                ));
            }
            let target = resolve_workspace_rel_path(&root, &format!("environments/{safe_rel}"))
                .map_err(|err| err.to_string())?;
            if overwrite_existing || !target.exists() {
                write_yaml_lf(&target, &env_file).map_err(|err| err.to_string())?;
                environments_imported += 1;
            } else {
                skipped_existing += 1;
            }
        }

        for (rel_path, content) in payload.collections {
            let safe_rel = normalize_posix_rel_path(Path::new(&rel_path))
                .map_err(|err| format!("unsafe collection path `{rel_path}`: {err}"))?;
            let target = resolve_workspace_rel_path(&root, &format!("collections/{safe_rel}"))
                .map_err(|err| err.to_string())?;
            if overwrite_existing || !target.exists() {
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent).map_err(|err| err.to_string())?;
                }
                let normalized = content.replace("\r\n", "\n").replace('\r', "\n");
                fs::write(&target, normalized).map_err(|err| err.to_string())?;
                if safe_rel.ends_with(".req.yaml") {
                    requests_imported += 1;
                }
            } else {
                skipped_existing += 1;
            }
        }

        for (rel_path, content) in payload.specs {
            let safe_rel = normalize_posix_rel_path(Path::new(&rel_path))
                .map_err(|err| format!("unsafe spec path `{rel_path}`: {err}"))?;
            let target = resolve_workspace_rel_path(&root, &format!("specs/{safe_rel}"))
                .map_err(|err| err.to_string())?;
            if overwrite_existing || !target.exists() {
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent).map_err(|err| err.to_string())?;
                }
                let normalized = content.replace("\r\n", "\n").replace('\r', "\n");
                fs::write(&target, normalized).map_err(|err| err.to_string())?;
                specs_imported += 1;
            } else {
                skipped_existing += 1;
            }
        }

        if let Some(vault_json) = payload.encrypted_vault_json {
            let parsed: serde_json::Value = serde_json::from_str(&vault_json)
                .map_err(|err| format!("invalid encrypted vault payload in bundle: {err}"))?;
            if parsed.get("wrapped_dek_b64").is_none() {
                return Err("bundle encryptedVaultJson is missing wrapped_dek_b64".to_owned());
            }
            let vault_path = root.join(WORKSPACE_META_DIR).join(VAULT_FILENAME);
            if overwrite_existing || !vault_path.exists() {
                if let Some(parent) = vault_path.parent() {
                    fs::create_dir_all(parent).map_err(|err| err.to_string())?;
                }
                fs::write(&vault_path, vault_json).map_err(|err| err.to_string())?;
                encrypted_vault_imported = true;
                // Lock any prior in-memory vault so the user unlocks the newly imported vault.
                let _ = self.vault_lock();
                warnings.push(
                    "Encrypted vault imported at .radome/secrets.vault.enc — unlock with the team passphrase.".to_owned(),
                );
            } else {
                skipped_existing += 1;
                warnings.push(
                    "Skipped encrypted vault import because .radome/secrets.vault.enc already exists.".to_owned(),
                );
            }
        }

        Ok(TeamBundleImportResult {
            workspace_name: payload.workspace_name,
            requests_imported,
            environments_imported,
            specs_imported,
            team_policy_imported,
            encrypted_vault_imported,
            skipped_existing,
            warnings,
        })
    }
}

fn collect_text_files_scrubbed(
    base_dir: &Path,
    current_dir: &Path,
    known_secrets: &[(String, SecretString)],
    out: &mut BTreeMap<String, String>,
    redacted_count: &mut usize,
) -> Result<(), String> {
    for entry in fs::read_dir(current_dir).map_err(|err| err.to_string())? {
        let entry = entry.map_err(|err| err.to_string())?;
        let file_type = entry.file_type().map_err(|err| err.to_string())?;
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            collect_text_files_scrubbed(base_dir, &path, known_secrets, out, redacted_count)?;
        } else if file_type.is_file() {
            let rel = path.strip_prefix(base_dir).map_err(|err| err.to_string())?;
            let rel_posix = normalize_posix_rel_path(rel).map_err(|err| err.to_string())?;
            if let Ok(mut text) = fs::read_to_string(&path) {
                for (name, secret) in known_secrets {
                    let s = secret.as_str();
                    if s.len() >= 4 && text.contains(s) {
                        text = text.replace(s, &format!("{{{{ secret.{name} }}}}"));
                        *redacted_count += 1;
                    }
                }
                out.insert(rel_posix, text);
            }
        }
    }
    Ok(())
}
