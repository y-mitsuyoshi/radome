//! Workspace collection export and `OpenAPI` 3.1 bidirectional sync helpers.
//!
//! Self-contained, pure-Rust business logic designed for direct exposure via Tauri IPC
//! and `radome-server` HTTP handlers.

use std::fs;
use std::path::Path;

use radome_compat::{
    ExportEnvironmentEntry, ExportFormat, ExportOptions, ExportRequestEntry, export_collection,
    export_openapi_31, import_openapi3,
};
use radome_core::{
    EnvironmentFile, WORKSPACE_META_DIR, WorkspaceConfig, load_workspace_requests,
    normalize_posix_rel_path, read_yaml, resolve_workspace_rel_path, write_yaml_lf,
};
use radome_mock::{LintSeverity, MockRoute, lint_openapi, routes_from_openapi};
use serde::{Deserialize, Serialize};

/// DTO returned by [`export_workspace_collection`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportWorkspaceDto {
    pub format: String,
    pub filename: String,
    pub content: String,
    pub request_count: usize,
    pub environment_count: usize,
    pub masked_secret_count: usize,
}

/// DTO returned by [`generate_collection_from_openapi`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenApiCollectionSyncDto {
    pub requests_created: usize,
    pub written_paths: Vec<String>,
    pub warnings: Vec<String>,
}

/// Exports the workspace's collections and environments in Insomnia v4, Postman v2.1,
/// `OpenAPI` 3.1.0 YAML, or HAR 1.2 format without ever reading or emitting raw vault secrets.
pub fn export_workspace_collection(
    workspace_root: &Path,
    format: &str,
    mask_secrets: bool,
) -> Result<ExportWorkspaceDto, String> {
    let parsed_format = ExportFormat::parse(format).map_err(|err| err.to_string())?;
    let workspace_name = read_workspace_name(workspace_root);
    let requests = load_export_requests(workspace_root)?;
    let environments = load_export_environments(workspace_root)?;

    let output = export_collection(
        parsed_format,
        &workspace_name,
        "1.0.0",
        &requests,
        &environments,
        ExportOptions { mask_secrets },
    )
    .map_err(|err| err.to_string())?;

    let ws_slug = slugify_segment(&workspace_name);
    let filename = format!("{ws_slug}-{}", parsed_format.filename_suffix());

    Ok(ExportWorkspaceDto {
        format: parsed_format.as_str().to_owned(),
        filename,
        content: output.content,
        request_count: output.request_count,
        environment_count: output.environment_count,
        masked_secret_count: output.masked_secret_count,
    })
}

/// Generates `.req.yaml` files strictly inside `<workspace_root>/collections/` from an
/// `OpenAPI` 3.0/3.1 YAML or JSON specification using deterministic LF-normalized writes.
pub fn generate_collection_from_openapi(
    workspace_root: &Path,
    spec_yaml: &str,
    target_folder: Option<&str>,
) -> Result<OpenApiCollectionSyncDto, String> {
    let trimmed_spec = spec_yaml.trim();
    if trimmed_spec.is_empty() {
        return Err("OpenAPI specification cannot be empty".to_owned());
    }

    let mut warnings = Vec::new();
    if let Ok(findings) = lint_openapi(trimmed_spec) {
        for finding in findings {
            if finding.severity == LintSeverity::Warning {
                warnings.push(format!("{}: {}", finding.path, finding.message));
            }
        }
    }

    let specs = import_openapi3(trimmed_spec).map_err(|err| err.to_string())?;
    let folder_segments = normalize_target_folder_segments(target_folder)?;

    if specs.is_empty() {
        warnings.push("OpenAPI specification contained no HTTP operations to import".to_owned());
    }

    let mut written_paths = Vec::with_capacity(specs.len());
    for (idx, spec) in specs.iter().enumerate() {
        let mut rel_parts = vec!["collections".to_owned()];
        rel_parts.extend(folder_segments.iter().cloned());
        let file_slug = slugify_segment(&spec.name);
        rel_parts.push(format!("{:02}_{file_slug}.req.yaml", idx + 1));
        let rel_posix = rel_parts.join("/");

        if !rel_posix.starts_with("collections/") {
            return Err("refusing to write generated request outside `collections/`".to_owned());
        }

        let target_path = resolve_workspace_rel_path(workspace_root, &rel_posix)
            .map_err(|err| err.to_string())?;
        if target_path.exists() {
            warnings.push(format!("overwrote existing request `{rel_posix}`"));
        }
        write_yaml_lf(&target_path, spec).map_err(|err| err.to_string())?;
        written_paths.push(rel_posix);
    }

    Ok(OpenApiCollectionSyncDto {
        requests_created: written_paths.len(),
        written_paths,
        warnings,
    })
}

/// Synthesizes an `OpenAPI` 3.1.0 YAML document from all HTTP requests in `workspace_root`
/// with strict secret masking enabled.
pub fn generate_openapi_from_workspace(
    workspace_root: &Path,
    title: Option<&str>,
    version: Option<&str>,
) -> Result<String, String> {
    let resolved_title = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| read_workspace_name(workspace_root), ToOwned::to_owned);
    let resolved_version = version
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("1.0.0");

    let requests = load_export_requests(workspace_root)?;
    export_openapi_31(
        &resolved_title,
        resolved_version,
        &requests,
        ExportOptions { mask_secrets: true },
    )
    .map_err(|err| err.to_string())
}

/// Generates local mock server routes from an `OpenAPI` 3.0/3.1 YAML or JSON specification.
pub fn generate_mock_routes_from_openapi_spec(spec_yaml: &str) -> Result<Vec<MockRoute>, String> {
    let trimmed = spec_yaml.trim();
    if trimmed.is_empty() {
        return Err("OpenAPI specification cannot be empty".to_owned());
    }
    routes_from_openapi(trimmed).map_err(|err| err.to_string())
}

fn read_workspace_name(workspace_root: &Path) -> String {
    let ws_yaml = workspace_root
        .join(WORKSPACE_META_DIR)
        .join("workspace.yaml");
    if ws_yaml.is_file()
        && let Ok(cfg) = read_yaml::<WorkspaceConfig>(&ws_yaml)
    {
        let trimmed = cfg.name.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    workspace_root
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Radome Workspace")
        .to_owned()
}

fn load_export_requests(workspace_root: &Path) -> Result<Vec<ExportRequestEntry>, String> {
    let loaded = load_workspace_requests(workspace_root).map_err(|err| err.to_string())?;
    Ok(loaded
        .into_iter()
        .map(|item| ExportRequestEntry {
            folder_path: item.folder_chain,
            spec: item.request,
        })
        .collect())
}

fn load_export_environments(workspace_root: &Path) -> Result<Vec<ExportEnvironmentEntry>, String> {
    let envs_dir = workspace_root.join("environments");
    if !envs_dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut envs = Vec::new();
    for entry in fs::read_dir(&envs_dir).map_err(|err| err.to_string())? {
        let entry = entry.map_err(|err| err.to_string())?;
        let file_type = entry.file_type().map_err(|err| err.to_string())?;
        if file_type.is_symlink() || !file_type.is_file() {
            continue;
        }
        let path = entry.path();
        if !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("yaml") || ext.eq_ignore_ascii_case("yml"))
        {
            continue;
        }
        if let Ok(env_file) = read_yaml::<EnvironmentFile>(&path) {
            envs.push(ExportEnvironmentEntry::from(env_file));
        }
    }
    envs.sort_by(|a, b| {
        let a_base = a.name.eq_ignore_ascii_case("base");
        let b_base = b.name.eq_ignore_ascii_case("base");
        b_base.cmp(&a_base).then_with(|| a.name.cmp(&b.name))
    });
    Ok(envs)
}

fn normalize_target_folder_segments(target_folder: Option<&str>) -> Result<Vec<String>, String> {
    let Some(raw) = target_folder.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(Vec::new());
    };
    let normalized = normalize_posix_rel_path(Path::new(raw)).map_err(|err| err.to_string())?;
    let stripped = normalized
        .strip_prefix("collections/")
        .or_else(|| (normalized == "collections").then_some(""))
        .unwrap_or(&normalized);

    Ok(stripped
        .split('/')
        .filter(|seg| !seg.is_empty())
        .map(slugify_segment)
        .collect())
}

fn slugify_segment(raw: &str) -> String {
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use radome_core::{HeaderItem, RequestSpec, init_workspace_dir};

    use super::*;

    struct TempWorkspace {
        root: PathBuf,
    }

    impl TempWorkspace {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("radome-export-ops-test-{}", ulid::Ulid::new()));
            fs::create_dir_all(&root).unwrap();
            init_workspace_dir(&root, name).unwrap();
            Self { root }
        }
    }

    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn workspace_export_and_openapi_round_trip_work_end_to_end() {
        let ws = TempWorkspace::new("Payments API");

        let mut env = EnvironmentFile::new("base");
        env.variables = BTreeMap::from([
            ("BASE_URL".to_owned(), "https://pay.example.com".to_owned()),
            ("API_SECRET".to_owned(), "super-secret-env-val".to_owned()),
        ]);
        write_yaml_lf(&ws.root.join("environments").join("base.yaml"), &env).unwrap();

        let mut req = RequestSpec::new_http(
            "Create Charge",
            "POST",
            "https://pay.example.com/v1/charges?api_key=raw-charge-secret",
        );
        if let Some(http) = req.http.as_mut() {
            http.headers.push(HeaderItem {
                name: "Authorization".to_owned(),
                value: "Bearer live-secret-token".to_owned(),
                enabled: true,
            });
            http.body = Some(r#"{"amount":1200,"currency":"USD"}"#.to_owned());
        }
        write_yaml_lf(
            &ws.root
                .join("collections")
                .join("charges")
                .join("01_create_charge.req.yaml"),
            &req,
        )
        .unwrap();

        // Export Insomnia v4 and verify secret masking.
        let insomnia = export_workspace_collection(&ws.root, "insomnia_v4", true).unwrap();
        assert_eq!(insomnia.format, "insomnia_v4");
        assert_eq!(insomnia.filename, "payments_api-insomnia-v4.json");
        assert_eq!(insomnia.request_count, 1);
        assert_eq!(insomnia.environment_count, 1);
        assert_eq!(insomnia.masked_secret_count, 3);
        assert!(!insomnia.content.contains("live-secret-token"));
        assert!(!insomnia.content.contains("raw-charge-secret"));
        assert!(!insomnia.content.contains("super-secret-env-val"));

        // Generate OpenAPI 3.1 from workspace.
        let spec_yaml = generate_openapi_from_workspace(&ws.root, None, Some("2.0.0")).unwrap();
        assert!(spec_yaml.contains("Payments API"));
        assert!(spec_yaml.contains("/v1/charges"));
        assert!(!spec_yaml.contains("live-secret-token"));

        // Generate mock routes from OpenAPI spec.
        let mock_routes = generate_mock_routes_from_openapi_spec(&spec_yaml).unwrap();
        assert_eq!(mock_routes.len(), 1);
        assert_eq!(mock_routes[0].method, "POST");
        assert_eq!(mock_routes[0].path, "/v1/charges");

        // Generate collection files back from OpenAPI spec into a target folder.
        let sync =
            generate_collection_from_openapi(&ws.root, &spec_yaml, Some("openapi-synced/v2"))
                .unwrap();
        assert_eq!(sync.requests_created, 1);
        assert_eq!(sync.written_paths.len(), 1);
        assert!(sync.written_paths[0].starts_with("collections/openapi_synced/v2/"));
        assert!(sync.written_paths[0].ends_with(".req.yaml"));

        let written_file = ws.root.join(&sync.written_paths[0]);
        let content = fs::read_to_string(&written_file).unwrap();
        assert!(!content.contains('\r'));
    }

    #[test]
    fn generate_collection_rejects_path_traversal_target_folder() {
        let ws = TempWorkspace::new("Traversal Guard");
        let spec = r#"
openapi: "3.1.0"
info:
  title: Guard API
  version: "1.0.0"
paths:
  /ping:
    get:
      summary: Ping
      responses:
        "200":
          description: ok
"#;
        let err = generate_collection_from_openapi(&ws.root, spec, Some("../escape")).unwrap_err();
        assert_ne!(err, "");
    }
}
