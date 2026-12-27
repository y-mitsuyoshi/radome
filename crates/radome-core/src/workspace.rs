//! Recursive workspace collection loader with `_folder.yaml` header, auth, and variable inheritance.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{
    CoreError, HeaderItem, RequestSpec, SCHEMA_VERSION, is_safe_persisted_secret_ref,
    normalize_posix_rel_path, read_yaml,
};

/// Filename for per-folder inheritance configuration inside `collections/`.
pub const FOLDER_META_FILENAME: &str = "_folder.yaml";

const fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

/// Auth configuration inherited from a `_folder.yaml` file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FolderAuthConfig {
    #[serde(default)]
    pub scheme: String,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
}

const FOLDER_AUTH_SECRET_KEYS: &[&str] = &[
    "token",
    "access_token",
    "refresh_token",
    "password",
    "secret",
    "client_secret",
    "api_key_value",
    "value",
    "key",
    "hawk_key",
    "aws_secret_key_ref",
    "aws_session_token",
    "gcp_signing_secret",
    "gcp_private_key_ref",
];

impl FolderAuthConfig {
    /// Returns a copy safe for persisting to `_folder.yaml`: secret-bearing parameters
    /// are dropped unless they are template/vault references (`{{ ... }}` or `$secret:*`).
    #[must_use]
    pub fn sanitized_for_persistence(&self) -> Self {
        let mut safe_params = BTreeMap::new();
        for (k, v) in &self.params {
            let lower = k.trim().to_ascii_lowercase();
            let url_like =
                lower.ends_with("_url") || lower.ends_with("_uri") || lower.ends_with("_endpoint");
            let is_secret_param = FOLDER_AUTH_SECRET_KEYS.contains(&lower.as_str())
                || lower.contains("secret")
                || (lower.contains("token") && !url_like)
                || lower.contains("password");
            if is_secret_param {
                let allow_vault_key_name = lower.ends_with("_ref");
                if is_safe_persisted_secret_ref(v, allow_vault_key_name) {
                    safe_params.insert(k.clone(), v.trim().to_owned());
                }
            } else {
                safe_params.insert(k.clone(), v.clone());
            }
        }
        Self {
            scheme: self.scheme.trim().to_ascii_lowercase(),
            params: safe_params,
        }
    }
}

/// Resolved inheritance context from `collections/` down to a specific folder.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FolderInheritance {
    /// POSIX relative path of the folder (e.g. `"collections/users"`).
    pub folder_path: String,
    /// Ordered folder display names from outermost to innermost.
    pub folder_chain: Vec<String>,
    /// Inherited headers merged outer-to-inner.
    #[serde(default)]
    pub headers: Vec<HeaderItem>,
    /// Nearest ancestor `_folder.yaml` auth configuration, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<FolderAuthConfig>,
    /// Inherited folder variables merged outer-to-inner.
    #[serde(default)]
    pub variables: BTreeMap<String, String>,
}

/// Folder metadata stored in `collections/**/_folder.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FolderSpec {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub sort_order: i64,
    #[serde(default)]
    pub headers: Vec<HeaderItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<FolderAuthConfig>,
    #[serde(default)]
    pub variables: BTreeMap<String, String>,
}

/// A loaded `.req.yaml` request with inherited folder headers, auth, and variables resolved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadedWorkspaceRequest {
    /// Deterministic POSIX-normalized path relative to workspace root.
    pub rel_path: String,
    /// POSIX relative path of the containing folder (e.g. `"collections/users"`).
    #[serde(default)]
    pub folder_path: String,
    /// Ordered folder names from outermost collection directory to innermost.
    pub folder_chain: Vec<String>,
    /// Loaded request with inherited folder headers merged into `http.headers`.
    pub request: RequestSpec,
    /// Request's own persisted headers (before merging inherited folder headers).
    #[serde(default)]
    pub own_headers: Vec<HeaderItem>,
    /// Inherited folder headers merged outer-to-inner.
    #[serde(default)]
    pub inherited_headers: Vec<HeaderItem>,
    /// Nearest ancestor `_folder.yaml` auth configuration, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_auth: Option<FolderAuthConfig>,
    /// Inherited folder variables merged outer-to-inner.
    #[serde(default)]
    pub folder_variables: BTreeMap<String, String>,
}

/// Resolves `_folder.yaml` inheritance for a request path (`.req.yaml`) or folder path
/// inside `<workspace_root>/collections/`.
pub fn resolve_folder_inheritance(
    workspace_root: &Path,
    target_rel_path: &str,
) -> Result<FolderInheritance, CoreError> {
    let trimmed = target_rel_path.trim();
    let normalized = if trimmed.is_empty() {
        "collections".to_owned()
    } else {
        let norm = normalize_posix_rel_path(Path::new(trimmed))?;
        if norm == "collections" || norm.starts_with("collections/") {
            norm
        } else {
            format!("collections/{norm}")
        }
    };

    let folder_rel = if normalized.ends_with(".req.yaml") {
        match normalized.rsplit_once('/') {
            Some((parent, _)) => parent.to_owned(),
            None => "collections".to_owned(),
        }
    } else {
        normalized
    };

    let collections_root = workspace_root.join("collections");
    if !collections_root.is_dir() {
        return Ok(FolderInheritance {
            folder_path: folder_rel,
            ..FolderInheritance::default()
        });
    }

    let mut state = InheritedFolderState::default();
    let mut cur_dir = collections_root;
    apply_folder_meta_at(&cur_dir, true, &mut state);

    if let Some(sub_rel) = folder_rel.strip_prefix("collections/") {
        for segment in sub_rel.split('/').filter(|s| !s.is_empty()) {
            cur_dir = cur_dir.join(segment);
            if !cur_dir.is_dir() {
                break;
            }
            apply_folder_meta_at(&cur_dir, false, &mut state);
        }
    }

    Ok(FolderInheritance {
        folder_path: folder_rel,
        folder_chain: state.folder_chain,
        headers: state.headers,
        auth: state.auth,
        variables: state.variables,
    })
}

fn apply_folder_meta_at(dir: &Path, is_collections_root: bool, state: &mut InheritedFolderState) {
    let folder_yaml = dir.join(FOLDER_META_FILENAME);
    let folder_spec = if folder_yaml.is_file() {
        read_yaml::<FolderSpec>(&folder_yaml).ok()
    } else {
        None
    };

    if let Some(spec) = &folder_spec {
        if !spec.name.trim().is_empty() {
            state.folder_chain.push(spec.name.clone());
        } else if !is_collections_root
            && let Some(dir_name) = dir.file_name().and_then(|n| n.to_str())
        {
            state.folder_chain.push(dir_name.to_owned());
        }
        state.headers = merge_headers(&state.headers, &spec.headers);
        if let Some(auth) = &spec.auth
            && !auth.scheme.trim().is_empty()
            && !auth.scheme.eq_ignore_ascii_case("inherit")
        {
            if auth.scheme.eq_ignore_ascii_case("none") {
                state.auth = None;
            } else {
                state.auth = Some(auth.clone());
            }
        }
        for (k, v) in &spec.variables {
            state.variables.insert(k.clone(), v.clone());
        }
    } else if !is_collections_root && let Some(dir_name) = dir.file_name().and_then(|n| n.to_str())
    {
        state.folder_chain.push(dir_name.to_owned());
    }
}

#[derive(Clone, Default)]
struct InheritedFolderState {
    folder_chain: Vec<String>,
    headers: Vec<HeaderItem>,
    auth: Option<FolderAuthConfig>,
    variables: BTreeMap<String, String>,
}

/// Recursively loads all `*.req.yaml` files under `<workspace_root>/collections/`,
/// applying `_folder.yaml` header, auth, and variable inheritance in deterministic order.
pub fn load_workspace_requests(
    workspace_root: &Path,
) -> Result<Vec<LoadedWorkspaceRequest>, CoreError> {
    let collections_root = workspace_root.join("collections");
    if !collections_root.exists() {
        return Ok(Vec::new());
    }
    if !collections_root.is_dir() {
        return Err(CoreError::InvalidPath(
            "collections path is not a directory".to_owned(),
        ));
    }

    let mut out = Vec::new();
    let initial = InheritedFolderState::default();
    walk_collection_dir(workspace_root, &collections_root, &initial, true, &mut out)?;
    Ok(out)
}

fn walk_collection_dir(
    workspace_root: &Path,
    dir: &Path,
    parent_state: &InheritedFolderState,
    is_collections_root: bool,
    out: &mut Vec<LoadedWorkspaceRequest>,
) -> Result<(), CoreError> {
    let mut state = parent_state.clone();
    apply_folder_meta_at(dir, is_collections_root, &mut state);

    let folder_rel = dir
        .strip_prefix(workspace_root)
        .ok()
        .and_then(|r| normalize_posix_rel_path(r).ok())
        .unwrap_or_else(|| "collections".to_owned());

    let mut req_files: Vec<(i64, String, LoadedWorkspaceRequest)> = Vec::new();
    let mut subdirs: Vec<(i64, String, PathBuf)> = Vec::new();

    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };

        if file_type.is_dir() {
            let sub_meta = path.join(FOLDER_META_FILENAME);
            let sub_sort = if sub_meta.is_file() {
                read_yaml::<FolderSpec>(&sub_meta).map_or(0, |m| m.sort_order)
            } else {
                0
            };
            subdirs.push((sub_sort, name.to_owned(), path));
        } else if file_type.is_file() && name.ends_with(".req.yaml") {
            let rel = path
                .strip_prefix(workspace_root)
                .map_err(|_| CoreError::InvalidPath(path.to_string_lossy().into_owned()))?;
            let rel_path = normalize_posix_rel_path(rel)?;
            let Ok(mut request) = read_yaml::<RequestSpec>(&path) else {
                continue;
            };
            let own_headers = request
                .http
                .as_ref()
                .map(|h| h.headers.clone())
                .unwrap_or_default();
            if let Some(http) = request.http.as_mut() {
                http.headers = merge_headers(&state.headers, &http.headers);
            }
            let sort_order = request.sort_order;
            req_files.push((
                sort_order,
                rel_path.clone(),
                LoadedWorkspaceRequest {
                    rel_path,
                    folder_path: folder_rel.clone(),
                    folder_chain: state.folder_chain.clone(),
                    request,
                    own_headers,
                    inherited_headers: state.headers.clone(),
                    effective_auth: state.auth.clone(),
                    folder_variables: state.variables.clone(),
                },
            ));
        }
    }

    req_files.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    for (_, _, loaded) in req_files {
        out.push(loaded);
    }

    subdirs.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    for (_, _, subdir) in subdirs {
        walk_collection_dir(workspace_root, &subdir, &state, false, out)?;
    }

    Ok(())
}

/// Merges parent headers with child headers; child entries override parent entries
/// matching case-insensitively by header name while preserving deterministic ordering.
fn merge_headers(parent: &[HeaderItem], child: &[HeaderItem]) -> Vec<HeaderItem> {
    let mut merged: Vec<HeaderItem> = parent.to_vec();
    for item in child {
        if let Some(existing) = merged
            .iter_mut()
            .find(|h| h.name.eq_ignore_ascii_case(&item.name))
        {
            *existing = item.clone();
        } else {
            merged.push(item.clone());
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{init_workspace_dir, write_yaml_lf};

    fn build_nested_fixture(root: &Path) {
        init_workspace_dir(root, "Collection Test").unwrap();
        let collections = root.join("collections");
        let root_folder = FolderSpec {
            schema_version: SCHEMA_VERSION,
            name: "Root".to_owned(),
            sort_order: 0,
            headers: vec![
                HeaderItem {
                    name: "X-Workspace".to_owned(),
                    value: "radome".to_owned(),
                    enabled: true,
                },
                HeaderItem {
                    name: "X-Trace".to_owned(),
                    value: "root".to_owned(),
                    enabled: true,
                },
            ],
            auth: Some(FolderAuthConfig {
                scheme: "bearer".to_owned(),
                params: BTreeMap::from([("token".to_owned(), "{{ secret.ROOT_TOK }}".to_owned())]),
            }),
            variables: BTreeMap::from([
                ("VERSION".to_owned(), "v1".to_owned()),
                ("SCOPE".to_owned(), "root".to_owned()),
            ]),
        };
        write_yaml_lf(&collections.join(FOLDER_META_FILENAME), &root_folder).unwrap();

        let nested_dir = collections.join("users").join("admin");
        let users_folder = FolderSpec {
            schema_version: SCHEMA_VERSION,
            name: "Users".to_owned(),
            sort_order: 1,
            headers: vec![HeaderItem {
                name: "x-trace".to_owned(),
                value: "users-override".to_owned(),
                enabled: true,
            }],
            auth: None,
            variables: BTreeMap::from([("SCOPE".to_owned(), "users".to_owned())]),
        };
        write_yaml_lf(
            &collections.join("users").join(FOLDER_META_FILENAME),
            &users_folder,
        )
        .unwrap();

        let admin_folder = FolderSpec {
            schema_version: SCHEMA_VERSION,
            name: "Admin".to_owned(),
            sort_order: 2,
            headers: vec![HeaderItem {
                name: "X-Admin".to_owned(),
                value: "true".to_owned(),
                enabled: true,
            }],
            auth: Some(FolderAuthConfig {
                scheme: "api_key".to_owned(),
                params: BTreeMap::from([("header".to_owned(), "X-Admin-Key".to_owned())]),
            }),
            variables: BTreeMap::new(),
        };
        write_yaml_lf(&nested_dir.join(FOLDER_META_FILENAME), &admin_folder).unwrap();

        let mut req_b = RequestSpec::new_http("List Users", "GET", "https://api.test/users");
        req_b.sort_order = 2;
        write_yaml_lf(&collections.join("users").join("02_list.req.yaml"), &req_b).unwrap();

        let mut req_a = RequestSpec::new_http("Create User", "POST", "https://api.test/users");
        req_a.sort_order = 1;
        if let Some(http) = req_a.http.as_mut() {
            http.headers.push(HeaderItem {
                name: "X-Workspace".to_owned(),
                value: "request-specific".to_owned(),
                enabled: true,
            });
        }
        write_yaml_lf(
            &collections.join("users").join("01_create.req.yaml"),
            &req_a,
        )
        .unwrap();

        let req_admin = RequestSpec::new_http("Audit Log", "GET", "https://api.test/admin/audit");
        write_yaml_lf(&nested_dir.join("audit.req.yaml"), &req_admin).unwrap();
    }

    #[test]
    fn loads_nested_collections_with_folder_inheritance_and_deterministic_order() {
        let dir = tempfile::tempdir().unwrap();
        build_nested_fixture(dir.path());

        let loaded = load_workspace_requests(dir.path()).unwrap();
        assert_eq!(loaded.len(), 3);

        // Deterministic sort: users/01_create (sort_order 1), users/02_list (sort_order 2), users/admin/audit
        assert_eq!(loaded[0].rel_path, "collections/users/01_create.req.yaml");
        assert_eq!(loaded[0].folder_chain, vec!["Root", "Users"]);
        assert_eq!(
            loaded[0].effective_auth.as_ref().map(|a| a.scheme.as_str()),
            Some("bearer")
        );
        assert_eq!(
            loaded[0]
                .folder_variables
                .get("VERSION")
                .map(String::as_str),
            Some("v1")
        );
        assert_eq!(
            loaded[0].folder_variables.get("SCOPE").map(String::as_str),
            Some("users")
        );
        let headers0 = &loaded[0].request.http.as_ref().unwrap().headers;
        assert_eq!(headers0.len(), 2);
        assert_eq!(headers0[0].name, "X-Workspace");
        assert_eq!(headers0[0].value, "request-specific");
        assert_eq!(headers0[1].name, "x-trace");
        assert_eq!(headers0[1].value, "users-override");

        assert_eq!(loaded[1].rel_path, "collections/users/02_list.req.yaml");
        let headers1 = &loaded[1].request.http.as_ref().unwrap().headers;
        assert_eq!(headers1[0].value, "radome");
        assert_eq!(headers1[1].value, "users-override");

        assert_eq!(loaded[2].rel_path, "collections/users/admin/audit.req.yaml");
        assert_eq!(loaded[2].folder_chain, vec!["Root", "Users", "Admin"]);
        assert_eq!(
            loaded[2].effective_auth.as_ref().map(|a| a.scheme.as_str()),
            Some("api_key")
        );
        let headers2 = &loaded[2].request.http.as_ref().unwrap().headers;
        assert_eq!(headers2.len(), 3);
        assert_eq!(headers2[2].name, "X-Admin");
    }

    #[test]
    fn missing_collections_dir_returns_empty_vec() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = load_workspace_requests(dir.path()).unwrap();
        assert_eq!(loaded, Vec::<LoadedWorkspaceRequest>::new());
    }

    #[test]
    fn folder_auth_sanitization_keeps_token_urls_but_drops_raw_secrets() {
        let config = FolderAuthConfig {
            scheme: " OAuth2 ".to_owned(),
            params: BTreeMap::from([
                (
                    "token_url".to_owned(),
                    "https://auth.example/token".to_owned(),
                ),
                (
                    "oauth_token_url".to_owned(),
                    "https://auth.example/token2".to_owned(),
                ),
                ("token".to_owned(), "raw-secret-value".to_owned()),
                ("access_token".to_owned(), "{{ secret.ACCESS }}".to_owned()),
                ("client_secret".to_owned(), "raw-client".to_owned()),
            ]),
        };
        let sanitized = config.sanitized_for_persistence();
        assert_eq!(sanitized.scheme, "oauth2");
        assert_eq!(
            sanitized.params.get("token_url").map(String::as_str),
            Some("https://auth.example/token")
        );
        assert_eq!(
            sanitized.params.get("oauth_token_url").map(String::as_str),
            Some("https://auth.example/token2")
        );
        assert_eq!(
            sanitized.params.get("access_token").map(String::as_str),
            Some("{{ secret.ACCESS }}")
        );
        assert!(!sanitized.params.contains_key("token"));
        assert!(!sanitized.params.contains_key("client_secret"));
    }

    #[test]
    fn corrupted_folder_or_request_yaml_does_not_abort_loading_valid_requests() {
        let dir = tempfile::tempdir().unwrap();
        init_workspace_dir(dir.path(), "Resilient Tree").unwrap();
        let good_dir = dir.path().join("collections").join("good");
        fs::create_dir_all(&good_dir).unwrap();
        fs::write(good_dir.join(FOLDER_META_FILENAME), ":::not valid yaml[[[").unwrap();
        fs::write(good_dir.join("broken.req.yaml"), ":::bad: [yaml").unwrap();
        let ok_req = RequestSpec::new_http("Healthy", "GET", "https://api.test/ok");
        write_yaml_lf(&good_dir.join("healthy.req.yaml"), &ok_req).unwrap();

        let loaded = load_workspace_requests(dir.path()).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].request.name, "Healthy");
    }
}
