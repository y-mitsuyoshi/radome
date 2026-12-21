//! 1-click Insomnia & Postman migration IPC handlers (`preview_migration`, `apply_migration`).

use std::path::Path;

use radome_compat::{ImportFormat, parse_migration_bundle};
use radome_core::{
    EnvironmentFile, normalize_posix_rel_path, read_yaml, resolve_workspace_rel_path, write_yaml_lf,
};
use serde::Serialize;

use crate::{AppCoreState, mask_secret_preview};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationSecretPreviewDto {
    pub key: String,
    pub source: String,
    pub masked_preview: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationRequestPreviewDto {
    pub name: String,
    pub method: String,
    pub url: String,
    pub folder_path: Vec<String>,
    pub has_pre_script: bool,
    pub has_post_script: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth_summary: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationEnvironmentPreviewDto {
    pub name: String,
    pub variable_count: usize,
    pub secret_ref_count: usize,
    pub variable_keys: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationPreviewDto {
    pub detected_format: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_name: Option<String>,
    pub folders: Vec<String>,
    pub requests: Vec<MigrationRequestPreviewDto>,
    pub environments: Vec<MigrationEnvironmentPreviewDto>,
    pub detected_secrets: Vec<MigrationSecretPreviewDto>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationApplyResult {
    pub detected_format: String,
    pub requests_written: usize,
    pub environments_written: usize,
    pub secrets_stored: usize,
    pub written_paths: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn parse_import_format_str(raw: &str) -> Result<ImportFormat, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => Ok(ImportFormat::Auto),
        "insomnia" | "insomnia_v4" | "insomnia-v4" => Ok(ImportFormat::InsomniaV4),
        "insomnia_v5" | "insomnia-v5" => Ok(ImportFormat::InsomniaV5),
        "postman" | "postman_v21" | "postman-v21" => Ok(ImportFormat::PostmanV21),
        "postman_environment" | "postman-environment" | "postman_env" | "postman-env" => {
            Ok(ImportFormat::PostmanEnvironment)
        }
        "bruno" => Ok(ImportFormat::Bruno),
        "openapi" | "openapi3" | "openapi_3" => Ok(ImportFormat::OpenApi3),
        "har" | "har12" | "har_12" => Ok(ImportFormat::Har12),
        "curl" => Ok(ImportFormat::Curl),
        other => Err(format!("unsupported migration format `{other}`")),
    }
}

pub fn import_format_label(fmt: ImportFormat) -> &'static str {
    match fmt {
        ImportFormat::Auto => "auto",
        ImportFormat::InsomniaV4 => "insomnia_v4",
        ImportFormat::InsomniaV5 => "insomnia_v5",
        ImportFormat::PostmanV21 => "postman_v21",
        ImportFormat::PostmanEnvironment => "postman_environment",
        ImportFormat::Bruno => "bruno",
        ImportFormat::OpenApi3 => "openapi_3",
        ImportFormat::Har12 => "har_12",
        ImportFormat::Curl => "curl",
    }
}

/// Previews a migration document without modifying disk or exposing any plaintext secrets.
pub fn preview_migration_standalone(
    format: &str,
    raw_content: &str,
) -> Result<MigrationPreviewDto, String> {
    let parsed_fmt = parse_import_format_str(format)?;
    let bundle = parse_migration_bundle(parsed_fmt, raw_content).map_err(|err| err.to_string())?;

    let requests = bundle
        .requests
        .iter()
        .map(|req| {
            let (method, url) = req.spec.http.as_ref().map_or_else(
                || ("GET".to_owned(), String::new()),
                |h| (h.method.clone(), h.url.clone()),
            );
            MigrationRequestPreviewDto {
                name: req.spec.name.clone(),
                method,
                url,
                folder_path: req.folder_path.clone(),
                has_pre_script: req.pre_script.is_some(),
                has_post_script: req.post_script.is_some(),
                auth_summary: req.auth_summary.clone(),
            }
        })
        .collect();

    let environments = bundle
        .environments
        .iter()
        .map(|env| {
            let secret_ref_count = env
                .variables
                .values()
                .filter(|v| v.starts_with("$secret:"))
                .count();
            MigrationEnvironmentPreviewDto {
                name: env.name.clone(),
                variable_count: env.variables.len(),
                secret_ref_count,
                variable_keys: env.variables.keys().cloned().collect(),
            }
        })
        .collect();

    let detected_secrets = bundle
        .detected_secrets
        .iter()
        .map(|s| MigrationSecretPreviewDto {
            key: s.key.clone(),
            source: s.source.clone(),
            masked_preview: mask_secret_preview(s.value.as_str()),
        })
        .collect();

    Ok(MigrationPreviewDto {
        detected_format: import_format_label(bundle.detected_format).to_owned(),
        source_name: bundle.source_name,
        folders: bundle.folders,
        requests,
        environments,
        detected_secrets,
        warnings: bundle.warnings,
    })
}

impl AppCoreState {
    pub fn apply_migration(
        &self,
        format: &str,
        raw_content: &str,
        store_secrets_in_vault: bool,
        target_folder: Option<&str>,
    ) -> Result<MigrationApplyResult, String> {
        let root = self.require_workspace_root()?;
        let parsed_fmt = parse_import_format_str(format)?;
        let bundle =
            parse_migration_bundle(parsed_fmt, raw_content).map_err(|err| err.to_string())?;

        let clean_target = target_folder
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| normalize_posix_rel_path(Path::new(s)).map_err(|err| err.to_string()))
            .transpose()?;

        let mut written_paths = Vec::new();
        let mut requests_written = 0usize;
        let mut environments_written = 0usize;
        let mut secrets_stored = 0usize;

        for (idx, migrated) in bundle.requests.iter().enumerate() {
            let mut rel_parts = vec!["collections".to_owned()];
            if let Some(target) = &clean_target {
                for seg in target.split('/').filter(|s| !s.is_empty()) {
                    rel_parts.push(slugify_segment(seg));
                }
            }
            for folder in &migrated.folder_path {
                rel_parts.push(slugify_segment(folder));
            }
            let file_slug = slugify_segment(&migrated.spec.name);
            rel_parts.push(format!("{:02}_{file_slug}.req.yaml", idx + 1));
            let rel_posix = rel_parts.join("/");
            let target_path =
                resolve_workspace_rel_path(&root, &rel_posix).map_err(|err| err.to_string())?;

            // Serialize RequestSpec plus optional migrated pre/post scripts cleanly to YAML.
            let mut yaml_val =
                serde_json::to_value(&migrated.spec).map_err(|err| err.to_string())?;
            if let Some(obj) = yaml_val.as_object_mut() {
                if let Some(pre) = &migrated.pre_script {
                    obj.insert(
                        "pre_script".to_owned(),
                        serde_json::Value::String(pre.clone()),
                    );
                }
                if let Some(post) = &migrated.post_script {
                    obj.insert(
                        "post_script".to_owned(),
                        serde_json::Value::String(post.clone()),
                    );
                }
            }
            write_yaml_lf(&target_path, &yaml_val).map_err(|err| err.to_string())?;
            written_paths.push(rel_posix);
            requests_written += 1;
        }

        for env in &bundle.environments {
            let env_slug = slugify_segment(&env.name);
            let rel_posix = format!("environments/{env_slug}.yaml");
            let target_path =
                resolve_workspace_rel_path(&root, &rel_posix).map_err(|err| err.to_string())?;
            let merged = if target_path.is_file() {
                let mut existing: EnvironmentFile =
                    read_yaml(&target_path).map_err(|err| err.to_string())?;
                if env.is_production {
                    existing.is_production = true;
                }
                for (k, v) in &env.variables {
                    existing.variables.insert(k.clone(), v.clone());
                }
                existing
            } else {
                env.clone()
            };
            write_yaml_lf(&target_path, &merged).map_err(|err| err.to_string())?;
            written_paths.push(rel_posix);
            environments_written += 1;
        }

        if store_secrets_in_vault {
            for sec in &bundle.detected_secrets {
                self.set_vault_secret(&sec.key, sec.value.as_str().to_owned())?;
                secrets_stored += 1;
            }
        }

        Ok(MigrationApplyResult {
            detected_format: import_format_label(bundle.detected_format).to_owned(),
            requests_written,
            environments_written,
            secrets_stored,
            written_paths,
            warnings: bundle.warnings,
        })
    }
}

pub(crate) fn slugify_segment(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_sep = false;
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else if !prev_sep && !out.is_empty() {
            out.push('_');
            prev_sep = true;
        }
        if out.len() >= 48 {
            break;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        "item".to_owned()
    } else {
        out
    }
}
