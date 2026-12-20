//! Recursive workspace collection loader with `_folder.yaml` header, auth, and variable inheritance.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{
    CoreError, HeaderItem, RequestSpec, SCHEMA_VERSION, normalize_posix_rel_path, read_yaml,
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
    /// Ordered folder names from outermost collection directory to innermost.
    pub folder_chain: Vec<String>,
    /// Loaded request with inherited folder headers merged into `http.headers`.
    pub request: RequestSpec,
    /// Nearest ancestor `_folder.yaml` auth configuration, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_auth: Option<FolderAuthConfig>,
    /// Inherited folder variables merged outer-to-inner.
    #[serde(default)]
    pub folder_variables: BTreeMap<String, String>,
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
    let folder_yaml = dir.join(FOLDER_META_FILENAME);
    let folder_spec = if folder_yaml.is_file() {
        Some(read_yaml::<FolderSpec>(&folder_yaml)?)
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
        if let Some(auth) = &spec.auth {
            state.auth = Some(auth.clone());
        }
        for (k, v) in &spec.variables {
            state.variables.insert(k.clone(), v.clone());
        }
    } else if !is_collections_root && let Some(dir_name) = dir.file_name().and_then(|n| n.to_str())
    {
        state.folder_chain.push(dir_name.to_owned());
    }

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
                read_yaml::<FolderSpec>(&sub_meta)?.sort_order
            } else {
                0
            };
            subdirs.push((sub_sort, name.to_owned(), path));
        } else if file_type.is_file() && name.ends_with(".req.yaml") {
            let rel = path
                .strip_prefix(workspace_root)
                .map_err(|_| CoreError::InvalidPath(path.to_string_lossy().into_owned()))?;
            let rel_path = normalize_posix_rel_path(rel)?;
            let mut request: RequestSpec = read_yaml(&path)?;
            if let Some(http) = request.http.as_mut() {
                http.headers = merge_headers(&state.headers, &http.headers);
            }
            let sort_order = request.sort_order;
            req_files.push((
                sort_order,
                rel_path.clone(),
                LoadedWorkspaceRequest {
                    rel_path,
                    folder_chain: state.folder_chain.clone(),
                    request,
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
}
