//! Collection and workspace exporters for Insomnia v4 JSON, Postman Collection v2.1 JSON,
//! `OpenAPI` 3.1.0 YAML, and HAR 1.2 JSON with strict secret masking.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use radome_core::{EnvironmentFile, HeaderItem, ProtocolKind, RequestSpec};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{
    CompatError, is_sensitive_header, is_sensitive_query_param, looks_like_secret_key,
    percent_decode_query_key,
};

const MAX_SCHEMA_INFER_DEPTH: usize = 16;

/// Supported external collection/workspace export formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    InsomniaV4,
    PostmanV21,
    OpenApi31,
    Har12,
}

impl ExportFormat {
    /// Parses a user-provided format identifier into an [`ExportFormat`].
    pub fn parse(raw: &str) -> Result<Self, CompatError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "insomnia" | "insomnia_v4" | "insomnia-v4" | "insomniav4" => Ok(Self::InsomniaV4),
            "postman" | "postman_v21" | "postman-v21" | "postmanv21" | "postman_v2.1" => {
                Ok(Self::PostmanV21)
            }
            "openapi" | "openapi3" | "openapi_3" | "openapi31" | "openapi_31" | "openapi-31"
            | "openapi_3.1" | "openapi-3.1" => Ok(Self::OpenApi31),
            "har" | "har12" | "har_12" | "har-12" | "har_1.2" => Ok(Self::Har12),
            other => Err(CompatError::UnsupportedFormat(format!(
                "unsupported export format `{other}` (supported: insomnia_v4, postman_v21, openapi_31, har_12)"
            ))),
        }
    }

    /// Canonical `snake_case` format label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InsomniaV4 => "insomnia_v4",
            Self::PostmanV21 => "postman_v21",
            Self::OpenApi31 => "openapi_31",
            Self::Har12 => "har_12",
        }
    }

    /// Recommended file suffix for exported files of this format.
    pub const fn filename_suffix(self) -> &'static str {
        match self {
            Self::InsomniaV4 => "insomnia-v4.json",
            Self::PostmanV21 => "postman-v21.json",
            Self::OpenApi31 => "openapi-3.1.yaml",
            Self::Har12 => "har-1.2.har",
        }
    }
}

/// A workspace request entry paired with its ordered folder hierarchy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportRequestEntry {
    /// Ordered folder names from outermost collection directory to innermost.
    #[serde(default)]
    pub folder_path: Vec<String>,
    /// Underlying Radome request specification.
    pub spec: RequestSpec,
}

/// A workspace environment entry exported alongside collections.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportEnvironmentEntry {
    pub name: String,
    #[serde(default)]
    pub is_production: bool,
    #[serde(default)]
    pub variables: BTreeMap<String, String>,
}

impl From<EnvironmentFile> for ExportEnvironmentEntry {
    fn from(value: EnvironmentFile) -> Self {
        Self {
            name: value.name,
            is_production: value.is_production,
            variables: value.variables,
        }
    }
}

impl From<&EnvironmentFile> for ExportEnvironmentEntry {
    fn from(value: &EnvironmentFile) -> Self {
        Self {
            name: value.name.clone(),
            is_production: value.is_production,
            variables: value.variables.clone(),
        }
    }
}

/// Options controlling collection/workspace export behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportOptions {
    /// When `true` (default), sensitive headers, query parameters, URL credentials,
    /// environment variables, and JSON secret fields are strictly masked.
    pub mask_secrets: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self { mask_secrets: true }
    }
}

/// Exported artifact payload paired with request, environment, and secret-masking counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportOutput {
    pub format: ExportFormat,
    pub content: String,
    pub request_count: usize,
    pub environment_count: usize,
    pub masked_secret_count: usize,
}

/// Unified exporter dispatching across all [`ExportFormat`] variants and returning telemetry counts.
pub fn export_collection(
    format: ExportFormat,
    workspace_name: &str,
    version: &str,
    requests: &[ExportRequestEntry],
    environments: &[ExportEnvironmentEntry],
    opts: ExportOptions,
) -> Result<ExportOutput, CompatError> {
    match format {
        ExportFormat::InsomniaV4 => {
            export_insomnia_v4_output(workspace_name, requests, environments, opts)
        }
        ExportFormat::PostmanV21 => {
            export_postman_v21_output(workspace_name, requests, environments, opts)
        }
        ExportFormat::OpenApi31 => {
            export_openapi_31_output(workspace_name, version, requests, opts)
        }
        ExportFormat::Har12 => export_har_12_output(requests, opts),
    }
}

/// Exports requests and environments as an Insomnia v4 `_type: "export"` JSON document.
pub fn export_insomnia_v4(
    workspace_name: &str,
    requests: &[ExportRequestEntry],
    environments: &[ExportEnvironmentEntry],
    opts: ExportOptions,
) -> Result<String, CompatError> {
    export_insomnia_v4_output(workspace_name, requests, environments, opts).map(|out| out.content)
}

/// Exports requests and environments as a Postman Collection v2.1 JSON document.
pub fn export_postman_v21(
    workspace_name: &str,
    requests: &[ExportRequestEntry],
    environments: &[ExportEnvironmentEntry],
    opts: ExportOptions,
) -> Result<String, CompatError> {
    export_postman_v21_output(workspace_name, requests, environments, opts).map(|out| out.content)
}

/// Synthesizes an `OpenAPI` 3.1.0 YAML document from workspace HTTP requests.
pub fn export_openapi_31(
    title: &str,
    version: &str,
    requests: &[ExportRequestEntry],
    opts: ExportOptions,
) -> Result<String, CompatError> {
    export_openapi_31_output(title, version, requests, opts).map(|out| out.content)
}

/// Exports HTTP requests as a HAR 1.2 JSON document (`log.version = "1.2"`).
pub fn export_har_12(
    requests: &[ExportRequestEntry],
    opts: ExportOptions,
) -> Result<String, CompatError> {
    export_har_12_output(requests, opts).map(|out| out.content)
}

// ---------------------------------------------------------------------------
// Insomnia v4 Exporter
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_lines)]
fn export_insomnia_v4_output(
    workspace_name: &str,
    requests: &[ExportRequestEntry],
    environments: &[ExportEnvironmentEntry],
    opts: ExportOptions,
) -> Result<ExportOutput, CompatError> {
    let ws_name = fallback_str(workspace_name, "Radome Workspace");
    let workspace_id = "wrk_radome_1";
    let base_env_id = "env_radome_base";

    let mut masked_secrets = 0usize;
    let mut resources: Vec<Value> = Vec::new();

    resources.push(json!({
        "_id": workspace_id,
        "parentId": Value::Null,
        "_type": "workspace",
        "name": ws_name,
        "description": "Exported from Radome",
        "scope": "collection"
    }));

    // Base environment + sub-environments.
    let base_env = environments
        .iter()
        .find(|env| env.name.eq_ignore_ascii_case("base"));
    let mut base_data = Map::new();
    if let Some(env) = base_env {
        for (k, v) in &env.variables {
            let safe_val = sanitize_env_value(k, v, opts.mask_secrets, &mut masked_secrets);
            base_data.insert(k.clone(), Value::String(safe_val));
        }
    }
    resources.push(json!({
        "_id": base_env_id,
        "parentId": workspace_id,
        "_type": "environment",
        "name": base_env.map_or("Base Environment", |e| e.name.as_str()),
        "data": Value::Object(base_data),
        "isPrivate": false
    }));

    let mut sub_env_idx = 0usize;
    for env in environments {
        if env.name.eq_ignore_ascii_case("base") {
            continue;
        }
        sub_env_idx += 1;
        let mut data = Map::new();
        for (k, v) in &env.variables {
            let safe_val = sanitize_env_value(k, v, opts.mask_secrets, &mut masked_secrets);
            data.insert(k.clone(), Value::String(safe_val));
        }
        resources.push(json!({
            "_id": format!("env_radome_{sub_env_idx}"),
            "parentId": base_env_id,
            "_type": "environment",
            "name": env.name,
            "data": Value::Object(data),
            "isPrivate": env.is_production
        }));
    }

    // Create deduplicated nested `request_group` folders in encounter order.
    let mut folder_ids: BTreeMap<Vec<String>, String> = BTreeMap::new();
    let mut next_folder_num = 0usize;

    for entry in requests {
        if !is_exportable_http(&entry.spec) {
            continue;
        }
        let segments = clean_folder_segments(&entry.folder_path);
        let mut prefix = Vec::with_capacity(segments.len());
        let mut parent_id = workspace_id.to_owned();
        for seg in segments {
            prefix.push(seg.clone());
            if let Some(existing_id) = folder_ids.get(&prefix) {
                parent_id.clone_from(existing_id);
            } else {
                next_folder_num += 1;
                let fld_id = format!("fld_radome_{next_folder_num}");
                let sort_key = i64::try_from(next_folder_num).unwrap_or(i64::MAX);
                resources.push(json!({
                    "_id": fld_id,
                    "parentId": parent_id,
                    "_type": "request_group",
                    "name": seg,
                    "description": "",
                    "environment": {},
                    "metaSortKey": sort_key
                }));
                folder_ids.insert(prefix.clone(), fld_id.clone());
                parent_id = fld_id;
            }
        }
    }

    // Export HTTP requests.
    let mut used_ids: BTreeSet<String> = BTreeSet::new();
    let mut request_count = 0usize;

    for entry in requests {
        let Some(http) = http_spec_if_exportable(&entry.spec) else {
            continue;
        };
        request_count += 1;
        let segments = clean_folder_segments(&entry.folder_path);
        let parent_id = if segments.is_empty() {
            workspace_id.to_owned()
        } else {
            folder_ids
                .get(&segments)
                .cloned()
                .unwrap_or_else(|| workspace_id.to_owned())
        };

        let req_id = unique_resource_id(&entry.spec.id, "req_radome", request_count, &mut used_ids);
        let parsed_url = sanitize_and_split_url(&http.url, opts.mask_secrets, &mut masked_secrets);

        let insomnia_url = match &parsed_url.fragment {
            Some(frag) => format!("{}#{frag}", parsed_url.base_without_query),
            None => parsed_url.base_without_query.clone(),
        };

        let parameters: Vec<Value> = parsed_url
            .query_params
            .iter()
            .map(|(k, v)| {
                json!({
                    "name": k,
                    "value": v,
                    "disabled": false
                })
            })
            .collect();

        let headers: Vec<Value> = http
            .headers
            .iter()
            .map(|h| {
                let safe_val = sanitize_header_value(h, opts.mask_secrets, &mut masked_secrets);
                json!({
                    "name": h.name,
                    "value": safe_val,
                    "disabled": !h.enabled
                })
            })
            .collect();

        let body_val = match &http.body {
            Some(raw_body) => {
                let safe_body = sanitize_body(raw_body, opts.mask_secrets, &mut masked_secrets);
                let mime = detect_body_mime(&http.headers, &safe_body);
                json!({
                    "mimeType": mime,
                    "text": safe_body
                })
            }
            None => json!({}),
        };

        let sort_key = if entry.spec.sort_order != 0 {
            entry.spec.sort_order
        } else {
            i64::try_from(request_count).unwrap_or(i64::MAX)
        };

        resources.push(json!({
            "_id": req_id,
            "parentId": parent_id,
            "_type": "request",
            "name": fallback_str(&entry.spec.name, "Untitled Request"),
            "method": http.method.to_ascii_uppercase(),
            "url": insomnia_url,
            "headers": headers,
            "parameters": parameters,
            "body": body_val,
            "authentication": {},
            "metaSortKey": sort_key
        }));
    }

    let doc = json!({
        "_type": "export",
        "__export_format": 4,
        "__export_source": "radome.desktop",
        "resources": resources
    });
    let content = serialize_json_pretty_lf(&doc)?;

    Ok(ExportOutput {
        format: ExportFormat::InsomniaV4,
        content,
        request_count,
        environment_count: environments.len(),
        masked_secret_count: masked_secrets,
    })
}

// ---------------------------------------------------------------------------
// Postman Collection v2.1 Exporter
// ---------------------------------------------------------------------------

#[derive(Default)]
struct PostmanFolderNode {
    subfolders: BTreeMap<String, Self>,
    requests: Vec<Value>,
}

impl PostmanFolderNode {
    fn insert_request(&mut self, folder_path: &[String], item: Value) {
        if let Some((first, rest)) = folder_path.split_first() {
            self.subfolders
                .entry(first.clone())
                .or_default()
                .insert_request(rest, item);
        } else {
            self.requests.push(item);
        }
    }

    fn into_items(self) -> Vec<Value> {
        let mut items = self.requests;
        for (name, child) in self.subfolders {
            items.push(json!({
                "name": name,
                "item": child.into_items()
            }));
        }
        items
    }
}

#[allow(clippy::too_many_lines)]
fn export_postman_v21_output(
    workspace_name: &str,
    requests: &[ExportRequestEntry],
    environments: &[ExportEnvironmentEntry],
    opts: ExportOptions,
) -> Result<ExportOutput, CompatError> {
    let ws_name = fallback_str(workspace_name, "Radome Workspace");
    let mut masked_secrets = 0usize;
    let mut root_tree = PostmanFolderNode::default();
    let mut request_count = 0usize;

    for entry in requests {
        let Some(http) = http_spec_if_exportable(&entry.spec) else {
            continue;
        };
        request_count += 1;

        let parsed_url = sanitize_and_split_url(&http.url, opts.mask_secrets, &mut masked_secrets);
        let url_obj = build_postman_url_object(&parsed_url);

        let headers: Vec<Value> = http
            .headers
            .iter()
            .map(|h| {
                let safe_val = sanitize_header_value(h, opts.mask_secrets, &mut masked_secrets);
                json!({
                    "key": h.name,
                    "value": safe_val,
                    "type": "text",
                    "disabled": !h.enabled
                })
            })
            .collect();

        let mut req_obj = Map::new();
        req_obj.insert(
            "method".to_owned(),
            Value::String(http.method.to_ascii_uppercase()),
        );
        req_obj.insert("header".to_owned(), Value::Array(headers));
        req_obj.insert("url".to_owned(), url_obj);

        if let Some(raw_body) = &http.body {
            let safe_body = sanitize_body(raw_body, opts.mask_secrets, &mut masked_secrets);
            let language = detect_postman_raw_language(&http.headers, &safe_body);
            req_obj.insert(
                "body".to_owned(),
                json!({
                    "mode": "raw",
                    "raw": safe_body,
                    "options": {
                        "raw": {
                            "language": language
                        }
                    }
                }),
            );
        }

        let item = json!({
            "name": fallback_str(&entry.spec.name, "Untitled Request"),
            "request": Value::Object(req_obj),
            "response": []
        });

        let segments = clean_folder_segments(&entry.folder_path);
        root_tree.insert_request(&segments, item);
    }

    // Collect merged collection variables (preferring `base` values for duplicate keys so
    // non-production defaults stay deterministic).
    let mut merged_vars: BTreeMap<String, String> = BTreeMap::new();
    for env in environments {
        if !env.name.eq_ignore_ascii_case("base") {
            for (k, v) in &env.variables {
                merged_vars.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
    }
    for env in environments {
        if env.name.eq_ignore_ascii_case("base") {
            for (k, v) in &env.variables {
                merged_vars.insert(k.clone(), v.clone());
            }
        }
    }

    let variables: Vec<Value> = merged_vars
        .iter()
        .map(|(k, v)| {
            let is_secret = looks_like_secret_key(k)
                || v.trim().starts_with("$secret:")
                || looks_like_raw_secret_value(v);
            let safe_val = sanitize_env_value(k, v, opts.mask_secrets, &mut masked_secrets);
            json!({
                "key": k,
                "value": safe_val,
                "type": if is_secret { "secret" } else { "string" }
            })
        })
        .collect();

    let doc = json!({
        "info": {
            "_postman_id": "radome-collection-v21",
            "name": ws_name,
            "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"
        },
        "item": root_tree.into_items(),
        "variable": variables
    });
    let content = serialize_json_pretty_lf(&doc)?;

    Ok(ExportOutput {
        format: ExportFormat::PostmanV21,
        content,
        request_count,
        environment_count: environments.len(),
        masked_secret_count: masked_secrets,
    })
}

fn build_postman_url_object(parsed: &SanitizedUrl) -> Value {
    let mut obj = Map::new();
    obj.insert("raw".to_owned(), Value::String(parsed.full_url.clone()));

    if let Some((scheme, rest)) = parsed.base_without_query.split_once("://") {
        obj.insert("protocol".to_owned(), Value::String(scheme.to_owned()));
        let (authority, path_str) = match rest.split_once('/') {
            Some((auth, path)) => (auth, path),
            None => (rest, ""),
        };
        let host_part = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        let (host_only, port_opt) = match host_part.rsplit_once(':') {
            Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => (h, Some(p)),
            _ => (host_part, None),
        };
        if !host_only.is_empty() {
            let host_segs: Vec<Value> = host_only
                .split('.')
                .map(|s| Value::String(s.to_owned()))
                .collect();
            obj.insert("host".to_owned(), Value::Array(host_segs));
        }
        if let Some(port) = port_opt {
            obj.insert("port".to_owned(), Value::String(port.to_owned()));
        }
        if !path_str.is_empty() {
            let path_segs: Vec<Value> = path_str
                .split('/')
                .filter(|s| !s.is_empty())
                .map(|s| Value::String(s.to_owned()))
                .collect();
            obj.insert("path".to_owned(), Value::Array(path_segs));
        }
    }

    if !parsed.query_params.is_empty() {
        let query_arr: Vec<Value> = parsed
            .query_params
            .iter()
            .map(|(k, v)| {
                json!({
                    "key": k,
                    "value": v,
                    "disabled": false
                })
            })
            .collect();
        obj.insert("query".to_owned(), Value::Array(query_arr));
    }

    Value::Object(obj)
}

// ---------------------------------------------------------------------------
// OpenAPI 3.1.0 YAML Exporter
// ---------------------------------------------------------------------------

struct OpenApiOpAccumulator {
    summary: String,
    tags: BTreeSet<String>,
    path_params: BTreeSet<String>,
    query_params: BTreeMap<String, OpenApiQueryParam>,
    request_body: Option<(String, Value)>,
}

struct OpenApiQueryParam {
    schema_type: &'static str,
    is_sensitive: bool,
}

#[allow(clippy::too_many_lines)]
fn export_openapi_31_output(
    title: &str,
    version: &str,
    requests: &[ExportRequestEntry],
    opts: ExportOptions,
) -> Result<ExportOutput, CompatError> {
    let resolved_title = fallback_str(title, "Radome API");
    let resolved_version = fallback_str(version, "1.0.0");

    let mut masked_secrets = 0usize;
    let mut request_count = 0usize;
    let mut concrete_servers: Vec<String> = Vec::new();
    let mut fallback_servers: Vec<String> = Vec::new();
    let mut paths_map: BTreeMap<String, BTreeMap<String, OpenApiOpAccumulator>> = BTreeMap::new();

    for entry in requests {
        let Some(http) = http_spec_if_exportable(&entry.spec) else {
            continue;
        };
        let method_lower = http.method.trim().to_ascii_lowercase();
        if !is_openapi_http_method(&method_lower) {
            continue;
        }
        request_count += 1;

        let (origin_opt, raw_path, query_pairs) =
            extract_openapi_url_parts(&http.url, opts.mask_secrets, &mut masked_secrets);

        if let Some(origin) = origin_opt {
            if origin.starts_with("http://") || origin.starts_with("https://") {
                if !concrete_servers.contains(&origin) {
                    concrete_servers.push(origin);
                }
            } else if !fallback_servers.contains(&origin) {
                fallback_servers.push(origin);
            }
        }

        let (normalized_path, path_params) = normalize_openapi_path(&raw_path);

        // Count masked headers if secret masking is enabled (OpenAPI never emits raw header secrets).
        if opts.mask_secrets {
            for hdr in &http.headers {
                let _ = sanitize_header_value(hdr, true, &mut masked_secrets);
            }
        }

        let op_entry = paths_map
            .entry(normalized_path.clone())
            .or_default()
            .entry(method_lower.clone())
            .or_insert_with(|| OpenApiOpAccumulator {
                summary: fallback_str(
                    &entry.spec.name,
                    &format!("{} {normalized_path}", http.method.to_ascii_uppercase()),
                )
                .to_owned(),
                tags: BTreeSet::new(),
                path_params: BTreeSet::new(),
                query_params: BTreeMap::new(),
                request_body: None,
            });

        for p in path_params {
            op_entry.path_params.insert(p);
        }

        let folder_segs = clean_folder_segments(&entry.folder_path);
        if !folder_segs.is_empty() {
            op_entry.tags.insert(folder_segs.join(" / "));
        }
        for tag in &entry.spec.tags {
            let trimmed = tag.trim();
            if !trimmed.is_empty() {
                op_entry.tags.insert(trimmed.to_owned());
            }
        }

        for (raw_k, raw_v) in query_pairs {
            let decoded_k = percent_decode_query_key(&raw_k);
            if decoded_k.is_empty() {
                continue;
            }
            let sensitive = is_sensitive_query_param(&raw_k) || looks_like_secret_key(&decoded_k);
            if sensitive && opts.mask_secrets && !is_safe_secret_placeholder(&raw_v) {
                masked_secrets += 1;
            }
            let inferred_type = if sensitive {
                "string"
            } else {
                infer_scalar_query_type(&raw_v)
            };
            op_entry
                .query_params
                .entry(decoded_k)
                .and_modify(|existing| {
                    if existing.schema_type != inferred_type {
                        existing.schema_type = "string";
                    }
                    existing.is_sensitive |= sensitive;
                })
                .or_insert(OpenApiQueryParam {
                    schema_type: inferred_type,
                    is_sensitive: sensitive,
                });
        }

        if let Some(raw_body) = http
            .body
            .as_deref()
            .map(str::trim)
            .filter(|b| !b.is_empty())
        {
            let media_type = detect_openapi_media_type(&http.headers, raw_body);
            let schema = if let Ok(json_val) = serde_json::from_str::<Value>(raw_body) {
                if opts.mask_secrets {
                    masked_secrets += count_sensitive_json_fields(&json_val, 0);
                }
                infer_json_schema(&json_val, 0)
            } else {
                json!({ "type": "string" })
            };
            op_entry.request_body = Some((media_type, schema));
        }
    }

    let servers_list: Vec<Value> = if !concrete_servers.is_empty() {
        concrete_servers
            .into_iter()
            .map(|url| json!({ "url": url }))
            .collect()
    } else if !fallback_servers.is_empty() {
        fallback_servers
            .into_iter()
            .map(|url| json!({ "url": url }))
            .collect()
    } else {
        vec![json!({ "url": "https://api.example.com" })]
    };

    let mut used_op_ids: BTreeSet<String> = BTreeSet::new();
    let mut paths_obj = Map::new();

    for (path, methods) in paths_map {
        let mut path_item = Map::new();
        for (method, acc) in methods {
            let op_id = make_unique_operation_id(&method, &path, &mut used_op_ids);
            let mut op = Map::new();
            op.insert("operationId".to_owned(), Value::String(op_id));
            op.insert("summary".to_owned(), Value::String(acc.summary));

            if !acc.tags.is_empty() {
                op.insert(
                    "tags".to_owned(),
                    Value::Array(acc.tags.into_iter().map(Value::String).collect()),
                );
            }

            let mut params = Vec::new();
            for p_name in acc.path_params {
                params.push(json!({
                    "name": p_name,
                    "in": "path",
                    "required": true,
                    "schema": { "type": "string" }
                }));
            }
            for (q_name, q_meta) in acc.query_params {
                let mut param_obj = Map::new();
                param_obj.insert("name".to_owned(), Value::String(q_name));
                param_obj.insert("in".to_owned(), Value::String("query".to_owned()));
                param_obj.insert("required".to_owned(), Value::Bool(false));
                if q_meta.is_sensitive {
                    param_obj.insert(
                        "description".to_owned(),
                        Value::String("Sensitive query parameter (redacted on export)".to_owned()),
                    );
                }
                param_obj.insert("schema".to_owned(), json!({ "type": q_meta.schema_type }));
                params.push(Value::Object(param_obj));
            }
            if !params.is_empty() {
                op.insert("parameters".to_owned(), Value::Array(params));
            }

            if let Some((media_type, schema)) = acc.request_body {
                let mut content = Map::new();
                content.insert(media_type, json!({ "schema": schema }));
                op.insert(
                    "requestBody".to_owned(),
                    json!({
                        "required": true,
                        "content": Value::Object(content)
                    }),
                );
            }

            op.insert(
                "responses".to_owned(),
                json!({
                    "200": {
                        "description": "OK"
                    }
                }),
            );

            path_item.insert(method, Value::Object(op));
        }
        paths_obj.insert(path, Value::Object(path_item));
    }

    let doc = json!({
        "openapi": "3.1.0",
        "info": {
            "title": resolved_title,
            "version": resolved_version
        },
        "servers": servers_list,
        "paths": Value::Object(paths_obj)
    });

    let raw_yaml = serde_yaml_ng::to_string(&doc)?;
    let content = normalize_lf_trailing_newline(&raw_yaml);

    Ok(ExportOutput {
        format: ExportFormat::OpenApi31,
        content,
        request_count,
        environment_count: 0,
        masked_secret_count: masked_secrets,
    })
}

fn is_openapi_http_method(method_lower: &str) -> bool {
    matches!(
        method_lower,
        "get" | "post" | "put" | "patch" | "delete" | "head" | "options" | "trace"
    )
}

fn extract_openapi_url_parts(
    raw_url: &str,
    mask_secrets: bool,
    masked_count: &mut usize,
) -> (Option<String>, String, Vec<(String, String)>) {
    let without_frag = raw_url.split_once('#').map_or(raw_url, |(b, _)| b).trim();
    let (base, query_opt) = match without_frag.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (without_frag, None),
    };

    let query_pairs = query_opt.map_or_else(Vec::new, parse_raw_query_pairs);

    if let Some((scheme, rest)) = base.split_once("://") {
        let (authority, path_rest) = match rest.split_once('/') {
            Some((auth, p)) => (auth, format!("/{p}")),
            None => (rest, "/".to_owned()),
        };
        let clean_authority = if let Some((_userinfo, host)) = authority.rsplit_once('@') {
            if mask_secrets {
                *masked_count += 1;
            }
            host.to_owned()
        } else {
            authority.to_owned()
        };
        let origin = format!("{scheme}://{clean_authority}");
        return (Some(origin), path_rest, query_pairs);
    }

    // Handle template base URL like `{{ env.BASE_URL }}/v1/users`.
    if base.starts_with("{{")
        && let Some(close_idx) = base.find("}}")
    {
        let origin = base[..close_idx + 2].to_owned();
        let after = &base[close_idx + 2..];
        let path = if after.is_empty() {
            "/".to_owned()
        } else if after.starts_with('/') {
            after.to_owned()
        } else {
            format!("/{after}")
        };
        return (Some(origin), path, query_pairs);
    }

    let path = if base.is_empty() {
        "/".to_owned()
    } else if base.starts_with('/') {
        base.to_owned()
    } else {
        format!("/{base}")
    };
    (None, path, query_pairs)
}

fn normalize_openapi_path(raw_path: &str) -> (String, Vec<String>) {
    let mut normalized_segments = Vec::new();
    let mut path_params = Vec::new();

    for seg in raw_path.split('/') {
        let trimmed = seg.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('{')
            && trimmed.ends_with('}')
            && trimmed.len() > 2
            && !trimmed.starts_with("{{")
        {
            let param_name = sanitize_path_param_name(&trimmed[1..trimmed.len() - 1]);
            path_params.push(param_name.clone());
            normalized_segments.push(format!("{{{param_name}}}"));
        } else if let Some(colon_param) = trimmed.strip_prefix(':')
            && !colon_param.is_empty()
        {
            let param_name = sanitize_path_param_name(colon_param);
            path_params.push(param_name.clone());
            normalized_segments.push(format!("{{{param_name}}}"));
        } else if trimmed.starts_with("{{") && trimmed.ends_with("}}") && trimmed.len() > 4 {
            let inner = trimmed[2..trimmed.len() - 2].trim();
            let raw_name = inner
                .strip_prefix("env.")
                .or_else(|| inner.strip_prefix("_."))
                .unwrap_or(inner);
            let param_name = sanitize_path_param_name(raw_name);
            path_params.push(param_name.clone());
            normalized_segments.push(format!("{{{param_name}}}"));
        } else {
            normalized_segments.push(trimmed.to_owned());
        }
    }

    if normalized_segments.is_empty() {
        ("/".to_owned(), path_params)
    } else {
        (format!("/{}", normalized_segments.join("/")), path_params)
    }
}

fn sanitize_path_param_name(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() { "id".to_owned() } else { out }
}

fn infer_scalar_query_type(val: &str) -> &'static str {
    let trimmed = val.trim();
    if trimmed.is_empty() || trimmed.contains("{{") {
        return "string";
    }
    if trimmed.eq_ignore_ascii_case("true") || trimmed.eq_ignore_ascii_case("false") {
        return "boolean";
    }
    if trimmed.parse::<i64>().is_ok() {
        return "integer";
    }
    if trimmed.parse::<f64>().is_ok() {
        return "number";
    }
    "string"
}

fn infer_json_schema(val: &Value, depth: usize) -> Value {
    if depth >= MAX_SCHEMA_INFER_DEPTH {
        return json!({});
    }
    match val {
        Value::Null => json!({ "type": "null" }),
        Value::Bool(_) => json!({ "type": "boolean" }),
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                json!({ "type": "integer" })
            } else {
                json!({ "type": "number" })
            }
        }
        Value::String(_) => json!({ "type": "string" }),
        Value::Array(arr) => {
            let item_schema = arr
                .first()
                .map_or_else(|| json!({}), |first| infer_json_schema(first, depth + 1));
            json!({
                "type": "array",
                "items": item_schema
            })
        }
        Value::Object(map) => {
            let mut props = Map::new();
            let mut required = Vec::with_capacity(map.len());
            for (k, v) in map {
                props.insert(k.clone(), infer_json_schema(v, depth + 1));
                if !v.is_null() {
                    required.push(Value::String(k.clone()));
                }
            }
            let mut schema = Map::new();
            schema.insert("type".to_owned(), Value::String("object".to_owned()));
            schema.insert("properties".to_owned(), Value::Object(props));
            if !required.is_empty() {
                schema.insert("required".to_owned(), Value::Array(required));
            }
            Value::Object(schema)
        }
    }
}

fn make_unique_operation_id(method: &str, path: &str, used: &mut BTreeSet<String>) -> String {
    let mut base = method.to_ascii_lowercase();
    for seg in path.split('/').filter(|s| !s.is_empty()) {
        let clean = seg.trim_matches(|c| c == '{' || c == '}');
        let mut chars = clean.chars().filter(char::is_ascii_alphanumeric);
        if let Some(first) = chars.next() {
            base.push(first.to_ascii_uppercase());
            for ch in chars {
                base.push(ch);
            }
        }
    }
    if base == method.to_ascii_lowercase() {
        base.push_str("Root");
    }
    if used.insert(base.clone()) {
        return base;
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base}_{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

fn detect_openapi_media_type(headers: &[HeaderItem], body: &str) -> String {
    if let Some(ct) = find_content_type_header(headers) {
        let bare = ct.split(';').next().unwrap_or(ct).trim();
        if !bare.is_empty() {
            return bare.to_owned();
        }
    }
    if serde_json::from_str::<Value>(body).is_ok() {
        "application/json".to_owned()
    } else if body.trim_start().starts_with('<') {
        "application/xml".to_owned()
    } else {
        "text/plain".to_owned()
    }
}

// ---------------------------------------------------------------------------
// HAR 1.2 Exporter
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_lines)]
fn export_har_12_output(
    requests: &[ExportRequestEntry],
    opts: ExportOptions,
) -> Result<ExportOutput, CompatError> {
    let mut masked_secrets = 0usize;
    let mut request_count = 0usize;
    let mut entries = Vec::new();

    for entry in requests {
        let Some(http) = http_spec_if_exportable(&entry.spec) else {
            continue;
        };
        request_count += 1;

        let parsed_url = sanitize_and_split_url(&http.url, opts.mask_secrets, &mut masked_secrets);
        let headers: Vec<Value> = http
            .headers
            .iter()
            .filter(|h| h.enabled)
            .map(|h| {
                let safe_val = sanitize_header_value(h, opts.mask_secrets, &mut masked_secrets);
                json!({
                    "name": h.name,
                    "value": safe_val
                })
            })
            .collect();

        let query_string: Vec<Value> = parsed_url
            .query_params
            .iter()
            .map(|(k, v)| {
                json!({
                    "name": k,
                    "value": v
                })
            })
            .collect();

        let (post_data_opt, body_size) = match &http.body {
            Some(raw_body) => {
                let safe_body = sanitize_body(raw_body, opts.mask_secrets, &mut masked_secrets);
                let mime = detect_body_mime(&http.headers, &safe_body);
                let size = safe_body.len();
                (
                    Some(json!({
                        "mimeType": mime,
                        "text": safe_body
                    })),
                    size,
                )
            }
            None => (None, 0usize),
        };

        let mut req_obj = Map::new();
        req_obj.insert(
            "method".to_owned(),
            Value::String(http.method.to_ascii_uppercase()),
        );
        req_obj.insert("url".to_owned(), Value::String(parsed_url.full_url));
        req_obj.insert(
            "httpVersion".to_owned(),
            Value::String("HTTP/1.1".to_owned()),
        );
        req_obj.insert("cookies".to_owned(), Value::Array(Vec::new()));
        req_obj.insert("headers".to_owned(), Value::Array(headers));
        req_obj.insert("queryString".to_owned(), Value::Array(query_string));
        if let Some(post_data) = post_data_opt {
            req_obj.insert("postData".to_owned(), post_data);
        }
        req_obj.insert("headersSize".to_owned(), json!(-1));
        req_obj.insert("bodySize".to_owned(), json!(body_size));

        entries.push(json!({
            "startedDateTime": "1970-01-01T00:00:00.000Z",
            "time": 0,
            "comment": fallback_str(&entry.spec.name, "Untitled Request"),
            "request": Value::Object(req_obj),
            "response": {
                "status": 0,
                "statusText": "",
                "httpVersion": "HTTP/1.1",
                "cookies": [],
                "headers": [],
                "content": {
                    "size": 0,
                    "mimeType": "application/octet-stream"
                },
                "redirectURL": "",
                "headersSize": -1,
                "bodySize": -1
            },
            "cache": {},
            "timings": {
                "send": 0,
                "wait": 0,
                "receive": 0
            }
        }));
    }

    let doc = json!({
        "log": {
            "version": "1.2",
            "creator": {
                "name": "Radome",
                "version": env!("CARGO_PKG_VERSION")
            },
            "entries": entries
        }
    });
    let content = serialize_json_pretty_lf(&doc)?;

    Ok(ExportOutput {
        format: ExportFormat::Har12,
        content,
        request_count,
        environment_count: 0,
        masked_secret_count: masked_secrets,
    })
}

// ---------------------------------------------------------------------------
// Shared Secret Masking & URL / Body Helpers
// ---------------------------------------------------------------------------

struct SanitizedUrl {
    base_without_query: String,
    query_params: Vec<(String, String)>,
    fragment: Option<String>,
    full_url: String,
}

fn sanitize_and_split_url(
    raw_url: &str,
    mask_secrets: bool,
    masked_count: &mut usize,
) -> SanitizedUrl {
    let (without_frag, fragment) = match raw_url.split_once('#') {
        Some((before, frag)) => (before, Some(frag.to_owned())),
        None => (raw_url, None),
    };
    let (raw_base, raw_query) = match without_frag.split_once('?') {
        Some((base, q)) => (base, Some(q)),
        None => (without_frag, None),
    };

    let base_without_query = sanitize_url_userinfo(raw_base, mask_secrets, masked_count);
    let base_without_query = sanitize_url_path(&base_without_query, mask_secrets, masked_count);

    let mut query_params = Vec::new();
    let mut rebuilt_query_parts = Vec::new();

    if let Some(q) = raw_query {
        for pair in q.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (raw_k, raw_v_opt) = match pair.split_once('=') {
                Some((k, v)) => (k, Some(v)),
                None => (pair, None),
            };
            let decoded_k = percent_decode_query_key(raw_k);
            let sensitive = is_sensitive_query_param(raw_k) || looks_like_secret_key(&decoded_k);
            let raw_v = raw_v_opt.unwrap_or("");

            if mask_secrets
                && ((sensitive && !is_safe_secret_placeholder(raw_v))
                    || looks_like_raw_secret_value(raw_v))
            {
                *masked_count += 1;
                let redacted = format!("<REDACTED:{}>", canonical_redaction_label(&decoded_k));
                rebuilt_query_parts.push(format!("{raw_k}={redacted}"));
                query_params.push((decoded_k, redacted));
            } else {
                if raw_v_opt.is_some() {
                    rebuilt_query_parts.push(format!("{raw_k}={raw_v}"));
                } else {
                    rebuilt_query_parts.push(raw_k.to_owned());
                }
                query_params.push((decoded_k, raw_v.to_owned()));
            }
        }
    }

    let fragment = fragment.map(|frag| sanitize_fragment(&frag, mask_secrets, masked_count));

    let mut full_url = base_without_query.clone();
    if !rebuilt_query_parts.is_empty() {
        full_url.push('?');
        full_url.push_str(&rebuilt_query_parts.join("&"));
    }
    if let Some(frag) = &fragment {
        full_url.push('#');
        full_url.push_str(frag);
    }

    SanitizedUrl {
        base_without_query,
        query_params,
        fragment,
        full_url,
    }
}

fn sanitize_fragment(fragment: &str, mask_secrets: bool, masked_count: &mut usize) -> String {
    if !mask_secrets {
        return fragment.to_owned();
    }
    let mut rebuilt = Vec::new();
    let mut masked_here = 0usize;
    for pair in fragment.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (raw_k, raw_v_opt) = match pair.split_once('=') {
            Some((k, v)) => (k, Some(v)),
            None => (pair, None),
        };
        let decoded_k = percent_decode_query_key(raw_k);
        let raw_v = raw_v_opt.unwrap_or("");
        let sensitive = looks_like_secret_key(&decoded_k);
        if (sensitive && !is_safe_secret_placeholder(raw_v)) || looks_like_raw_secret_value(raw_v) {
            masked_here += 1;
            let redacted = format!("<REDACTED:{}>", canonical_redaction_label(&decoded_k));
            rebuilt.push(format!("{raw_k}={redacted}"));
        } else {
            rebuilt.push(pair.to_owned());
        }
    }
    if masked_here > 0 {
        *masked_count += masked_here;
        return rebuilt.join("&");
    }
    if looks_like_raw_secret_value(fragment) {
        *masked_count += 1;
        return "<REDACTED:FRAGMENT>".to_owned();
    }
    fragment.to_owned()
}

fn sanitize_url_path(base: &str, mask_secrets: bool, masked_count: &mut usize) -> String {
    if !mask_secrets {
        return base.to_owned();
    }
    let Some((scheme, rest)) = base.split_once("://") else {
        return base.to_owned();
    };
    let Some(idx) = rest.find('/') else {
        return base.to_owned();
    };
    let (authority, path) = (&rest[..idx], &rest[idx..]);
    let mut rebuilt = Vec::new();
    let mut masked_here = 0usize;
    for segment in path.split('/') {
        let trimmed = segment.trim();
        if !trimmed.is_empty() && looks_like_raw_secret_value(trimmed) {
            masked_here += 1;
            rebuilt.push("<REDACTED:PATH_SECRET>");
        } else {
            rebuilt.push(segment);
        }
    }
    if masked_here == 0 {
        return base.to_owned();
    }
    *masked_count += masked_here;
    format!("{scheme}://{authority}{}", rebuilt.join("/"))
}

fn sanitize_url_userinfo(base: &str, mask_secrets: bool, masked_count: &mut usize) -> String {
    if !mask_secrets {
        return base.to_owned();
    }
    let Some((scheme, rest)) = base.split_once("://") else {
        return base.to_owned();
    };
    let (authority, path_suffix) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    let Some((userinfo, host)) = authority.rsplit_once('@') else {
        return base.to_owned();
    };
    if is_safe_secret_placeholder(userinfo) {
        return base.to_owned();
    }
    *masked_count += 1;
    format!("{scheme}://<REDACTED:URL_CREDENTIALS>@{host}{path_suffix}")
}

fn parse_raw_query_pairs(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((k, v)) => (k.to_owned(), v.to_owned()),
            None => (pair.to_owned(), String::new()),
        })
        .collect()
}

fn sanitize_header_value(
    header: &HeaderItem,
    mask_secrets: bool,
    masked_count: &mut usize,
) -> String {
    if !mask_secrets {
        return header.value.clone();
    }
    let sensitive = is_sensitive_header(&header.name) || looks_like_secret_key(&header.name);
    if (sensitive && !is_safe_secret_placeholder(&header.value))
        || looks_like_raw_secret_value(&header.value)
    {
        *masked_count += 1;
        return format!("<REDACTED:{}>", canonical_redaction_label(&header.name));
    }
    header.value.clone()
}

fn sanitize_env_value(
    key: &str,
    value: &str,
    mask_secrets: bool,
    masked_count: &mut usize,
) -> String {
    if !mask_secrets {
        return value.to_owned();
    }
    if (looks_like_secret_key(key) && !is_safe_secret_placeholder(value))
        || looks_like_raw_secret_value(value)
    {
        *masked_count += 1;
        return format!("<REDACTED:{}>", canonical_redaction_label(key));
    }
    if value.contains("://") {
        let before = *masked_count;
        let sanitized = sanitize_and_split_url(value, true, masked_count);
        if *masked_count > before {
            return sanitized.full_url;
        }
    }
    value.to_owned()
}

fn sanitize_body(body: &str, mask_secrets: bool, masked_count: &mut usize) -> String {
    if !mask_secrets {
        return body.to_owned();
    }
    let Ok(mut val) = serde_json::from_str::<Value>(body) else {
        let (sanitized, masked_here) = sanitize_non_json_body(body);
        if masked_here == 0 {
            return body.to_owned();
        }
        *masked_count += masked_here;
        return sanitized;
    };
    let mut masked_here = 0usize;
    mask_sensitive_json_value(&mut val, 0, &mut masked_here);
    if masked_here == 0 {
        return body.to_owned();
    }
    *masked_count += masked_here;
    serde_json::to_string(&val).unwrap_or_else(|_| body.to_owned())
}

fn looks_like_form_urlencoded(body: &str) -> bool {
    if body.contains('<') || body.contains('\n') || body.contains('\r') || !body.contains('=') {
        return false;
    }
    let mut parts = body.split('&').filter(|part| !part.is_empty());
    let Some(first) = parts.next() else {
        return false;
    };
    first.contains('=') && parts.all(|part| part.contains('='))
}

fn sanitize_non_json_body(body: &str) -> (String, usize) {
    if looks_like_form_urlencoded(body) {
        return sanitize_form_urlencoded_body(body);
    }
    let (xml_body, mut masked_here) = mask_xml_secret_tags(body);
    let (kv_body, kv_masked) = mask_text_key_values(&xml_body);
    masked_here += kv_masked;
    let (raw_body, raw_masked) = mask_standalone_raw_secrets(&kv_body);
    masked_here += raw_masked;
    if masked_here == 0 {
        (body.to_owned(), 0)
    } else {
        (raw_body, masked_here)
    }
}

fn sanitize_form_urlencoded_body(body: &str) -> (String, usize) {
    if !looks_like_form_urlencoded(body) {
        return (body.to_owned(), 0);
    }
    let parts: Vec<&str> = body.split('&').filter(|part| !part.is_empty()).collect();
    let mut rebuilt = Vec::with_capacity(parts.len());
    let mut masked_here = 0usize;
    for part in parts {
        let Some((raw_k, raw_v)) = part.split_once('=') else {
            continue;
        };
        let decoded_k = percent_decode_query_key(raw_k);
        if (looks_like_secret_key(&decoded_k) && !is_safe_secret_placeholder(raw_v))
            || looks_like_raw_secret_value(raw_v)
        {
            masked_here += 1;
            rebuilt.push(format!(
                "{raw_k}=<REDACTED:{}>",
                canonical_redaction_label(&decoded_k)
            ));
        } else {
            rebuilt.push(part.to_owned());
        }
    }
    if masked_here == 0 {
        (body.to_owned(), 0)
    } else {
        (rebuilt.join("&"), masked_here)
    }
}

const PLAINTEXT_SENSITIVE_KEYS: &[&str] = &[
    "password",
    "passwd",
    "secret",
    "client_secret",
    "token",
    "access_token",
    "refresh_token",
    "id_token",
    "auth_token",
    "session_token",
    "api_key",
    "apikey",
    "api-key",
    "x-api-key",
    "authorization",
];

const SENSITIVE_XML_TAGS: &[&str] = &[
    "password",
    "passwd",
    "secret",
    "client_secret",
    "token",
    "access_token",
    "refresh_token",
    "api_key",
    "apikey",
    "authorization",
];

fn is_plaintext_secret_key(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    PLAINTEXT_SENSITIVE_KEYS.contains(&lower.as_str())
}

fn is_text_key_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'
}

fn mask_xml_secret_tags(input: &str) -> (String, usize) {
    if !input.contains('<') {
        return (input.to_owned(), 0);
    }
    let mut out = String::with_capacity(input.len());
    let mut masked_here = 0usize;
    let mut i = 0usize;
    while i < input.len() {
        let ch = input[i..].chars().next().unwrap_or('\0');
        if ch == '<'
            && let Some(rel_end) = input[i + 1..].find('>')
        {
            let tag_close = i + 1 + rel_end;
            let tag_inner = &input[i + 1..tag_close];
            let name_end = tag_inner
                .find(|c: char| c.is_whitespace() || c == '/')
                .unwrap_or(tag_inner.len());
            let name = &tag_inner[..name_end];
            let lower_name = name.to_ascii_lowercase();
            if SENSITIVE_XML_TAGS.contains(&lower_name.as_str()) && !tag_inner.ends_with('/') {
                let content_start = tag_close + 1;
                let close_tag = format!("</{name}>");
                if let Some(rel_close) = input[content_start..].find(&close_tag) {
                    let inner = &input[content_start..content_start + rel_close];
                    if !inner.is_empty() && !is_safe_secret_placeholder(inner) {
                        out.push_str(&input[i..content_start]);
                        let _ = write!(out, "<REDACTED:{}>", canonical_redaction_label(name));
                        masked_here += 1;
                        i = content_start + rel_close;
                        continue;
                    }
                }
            }
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    (out, masked_here)
}

#[allow(clippy::too_many_lines)]
fn mask_text_key_values(input: &str) -> (String, usize) {
    let mut out = String::with_capacity(input.len());
    let mut masked_here = 0usize;
    let mut i = 0usize;
    while i < input.len() {
        let ch = input[i..].chars().next().unwrap_or('\0');
        let at_boundary = input[..i]
            .chars()
            .next_back()
            .is_none_or(|prev| !is_text_key_char(prev));
        if is_text_key_char(ch) && at_boundary {
            let key_start = i;
            let mut key_end = i;
            while key_end < input.len() {
                let c = input[key_end..].chars().next().unwrap_or('\0');
                if is_text_key_char(c) {
                    key_end += c.len_utf8();
                } else {
                    break;
                }
            }
            let key = &input[key_start..key_end];
            let mut sep_idx = key_end;
            while sep_idx < input.len() {
                let c = input[sep_idx..].chars().next().unwrap_or('\0');
                if c == ' ' || c == '\t' || c == '"' || c == '\'' {
                    sep_idx += c.len_utf8();
                } else {
                    break;
                }
            }
            if sep_idx < input.len() {
                let sep = input[sep_idx..].chars().next().unwrap_or('\0');
                if (sep == '=' || sep == ':') && is_plaintext_secret_key(key) {
                    let mut val_start = sep_idx + sep.len_utf8();
                    while val_start < input.len() {
                        let c = input[val_start..].chars().next().unwrap_or('\0');
                        if c == ' ' || c == '\t' {
                            val_start += c.len_utf8();
                        } else {
                            break;
                        }
                    }
                    if val_start < input.len() {
                        let first = input[val_start..].chars().next().unwrap_or('\0');
                        let label = canonical_redaction_label(key);
                        if first == '"' || first == '\'' {
                            let after_quote = val_start + first.len_utf8();
                            if let Some(rel_close) = input[after_quote..].find(first) {
                                let close_idx = after_quote + rel_close;
                                let inner = &input[after_quote..close_idx];
                                if !inner.is_empty() && !is_safe_secret_placeholder(inner) {
                                    out.push_str(&input[i..after_quote]);
                                    let _ = write!(out, "<REDACTED:{label}>");
                                    masked_here += 1;
                                    i = close_idx;
                                    continue;
                                }
                            }
                        } else {
                            let mut val_end = val_start;
                            if input[val_start..].starts_with("{{")
                                && let Some(rel_close) = input[val_start + 2..].find("}}")
                            {
                                val_end = val_start + 2 + rel_close + 2;
                            }
                            while val_end < input.len() {
                                let c = input[val_end..].chars().next().unwrap_or('\0');
                                if c.is_whitespace()
                                    || matches!(c, '&' | '"' | '\'' | '<' | '>' | ',' | ';')
                                {
                                    break;
                                }
                                val_end += c.len_utf8();
                            }
                            let value = &input[val_start..val_end];
                            if !value.is_empty() && !is_safe_secret_placeholder(value) {
                                out.push_str(&input[i..val_start]);
                                let _ = write!(out, "<REDACTED:{label}>");
                                masked_here += 1;
                                i = val_end;
                                continue;
                            }
                        }
                    }
                }
            }
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    (out, masked_here)
}

fn is_raw_secret_token_delimiter(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            '"' | '\'' | '`' | '<' | '>' | '&' | ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}'
        )
}

fn trim_token_punctuation(token: &str) -> &str {
    token.trim_matches(|c: char| {
        matches!(
            c,
            '.' | ','
                | ';'
                | ':'
                | '!'
                | '?'
                | '"'
                | '\''
                | '`'
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
        )
    })
}

fn flush_raw_secret_token(token: &mut String, out: &mut String, masked_here: &mut usize) {
    if token.is_empty() {
        return;
    }
    let candidate = trim_token_punctuation(token.trim());
    let mut is_raw = looks_like_raw_secret_value(candidate);
    if !is_raw && let Some((_, suffix)) = token.rsplit_once('=') {
        let suffix = trim_token_punctuation(suffix.trim());
        is_raw = looks_like_raw_secret_value(suffix);
    }
    if is_raw {
        *masked_here += 1;
        out.push_str("<REDACTED:SECRET>");
    } else {
        out.push_str(token);
    }
    token.clear();
}

fn mask_standalone_raw_secrets(input: &str) -> (String, usize) {
    let mut out = String::with_capacity(input.len());
    let mut masked_here = 0usize;
    let mut token = String::new();
    for ch in input.chars() {
        if is_raw_secret_token_delimiter(ch) {
            flush_raw_secret_token(&mut token, &mut out, &mut masked_here);
            out.push(ch);
        } else {
            token.push(ch);
        }
    }
    flush_raw_secret_token(&mut token, &mut out, &mut masked_here);
    (out, masked_here)
}

fn mask_sensitive_json_value(val: &mut Value, depth: usize, masked_here: &mut usize) {
    if depth >= MAX_SCHEMA_INFER_DEPTH {
        return;
    }
    match val {
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                if let Value::String(s) = v {
                    if (looks_like_secret_key(k) && !is_safe_secret_placeholder(s))
                        || looks_like_raw_secret_value(s)
                    {
                        *masked_here += 1;
                        *s = format!("<REDACTED:{}>", canonical_redaction_label(k));
                    }
                } else {
                    mask_sensitive_json_value(v, depth + 1, masked_here);
                }
            }
        }
        Value::Array(arr) => {
            for item in arr.iter_mut() {
                mask_sensitive_json_value(item, depth + 1, masked_here);
            }
        }
        _ => {}
    }
}

fn count_sensitive_json_fields(val: &Value, depth: usize) -> usize {
    if depth >= MAX_SCHEMA_INFER_DEPTH {
        return 0;
    }
    match val {
        Value::Object(map) => map
            .iter()
            .map(|(k, v)| match v {
                Value::String(s) => usize::from(
                    (looks_like_secret_key(k) && !is_safe_secret_placeholder(s))
                        || looks_like_raw_secret_value(s),
                ),
                other => count_sensitive_json_fields(other, depth + 1),
            })
            .sum(),
        Value::Array(arr) => arr
            .iter()
            .map(|item| count_sensitive_json_fields(item, depth + 1))
            .sum(),
        _ => 0,
    }
}

/// Returns `true` when `val` is empty or already a non-secret placeholder/template reference
/// (such as `$secret:KEY`, `<REDACTED:...>`, `{{ secret.KEY }}`, or `Bearer {{ secret.KEY }}`).
fn is_safe_secret_placeholder(val: &str) -> bool {
    let trimmed = val.trim();
    if trimmed.is_empty() || trimmed.starts_with("$secret:") || trimmed.starts_with("<REDACTED") {
        return true;
    }
    let body = strip_known_auth_scheme(trimmed).unwrap_or(trimmed);
    if body.is_empty() || body.starts_with("$secret:") || body.starts_with("<REDACTED") {
        return true;
    }
    is_pure_template_value(body)
}

fn strip_known_auth_scheme(val: &str) -> Option<&str> {
    let (scheme, rest) = val.split_once(' ')?;
    if matches!(
        scheme.to_ascii_lowercase().as_str(),
        "bearer" | "basic" | "token" | "apikey" | "digest" | "hawk"
    ) {
        Some(rest.trim())
    } else {
        None
    }
}

fn is_pure_template_value(val: &str) -> bool {
    let mut rest = val.trim();
    if !rest.starts_with("{{") {
        return false;
    }
    let mut saw_template = false;
    while !rest.is_empty() {
        let Some(after_open) = rest.strip_prefix("{{") else {
            return false;
        };
        let Some(close_idx) = after_open.find("}}") else {
            return false;
        };
        if after_open[..close_idx].trim().is_empty() {
            return false;
        }
        saw_template = true;
        rest = after_open[close_idx + 2..].trim_start();
    }
    saw_template
}

fn looks_like_base64_token(val: &str) -> bool {
    !val.is_empty()
        && val
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'-' | b'_'))
}

fn looks_like_raw_secret_value(val: &str) -> bool {
    let trimmed = val.trim();
    if trimmed.is_empty() || is_safe_secret_placeholder(trimmed) {
        return false;
    }
    if let Some((scheme, rest)) = trimmed.split_once(' ') {
        let basic_body = rest.trim();
        if scheme.eq_ignore_ascii_case("basic")
            && basic_body.len() >= 8
            && looks_like_base64_token(basic_body)
        {
            return true;
        }
    }
    let body = strip_known_auth_scheme(trimmed).unwrap_or(trimmed);
    if body.starts_with("eyJ")
        && body.len() >= 20
        && body.matches('.').count() >= 2
        && body
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '='))
    {
        return true;
    }
    if body.starts_with("whsec_") {
        return true;
    }
    [
        "sk_live_",
        "sk_test_",
        "sk-proj-",
        "ghp_",
        "gho_",
        "github_pat_",
        "glpat-",
        "xoxb-",
        "xoxp-",
        "AKIA",
        "ASIA",
        "-----BEGIN ",
    ]
    .iter()
    .any(|prefix| body.starts_with(prefix))
}

fn canonical_redaction_label(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_underscore = false;
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_uppercase());
            prev_underscore = false;
        } else if !prev_underscore && !out.is_empty() {
            out.push('_');
            prev_underscore = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        "SECRET".to_owned()
    } else {
        out
    }
}

fn is_exportable_http(spec: &RequestSpec) -> bool {
    http_spec_if_exportable(spec).is_some()
}

fn http_spec_if_exportable(spec: &RequestSpec) -> Option<&radome_core::HttpSpec> {
    if spec.protocol != ProtocolKind::Http {
        return None;
    }
    spec.http.as_ref()
}

fn clean_folder_segments(folder_path: &[String]) -> Vec<String> {
    folder_path
        .iter()
        .map(|seg| seg.trim())
        .filter(|seg| !seg.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn fallback_str<'a>(raw: &'a str, fallback: &'a str) -> &'a str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        fallback
    } else {
        trimmed
    }
}

fn unique_resource_id(
    candidate: &str,
    prefix: &str,
    counter: usize,
    used: &mut BTreeSet<String>,
) -> String {
    let trimmed = candidate.trim();
    if !trimmed.is_empty() && used.insert(trimmed.to_owned()) {
        return trimmed.to_owned();
    }
    let mut num = counter;
    loop {
        let generated = format!("{prefix}_{num}");
        if used.insert(generated.clone()) {
            return generated;
        }
        num += 1;
    }
}

fn find_content_type_header(headers: &[HeaderItem]) -> Option<&str> {
    headers
        .iter()
        .find(|h| h.enabled && h.name.eq_ignore_ascii_case("content-type"))
        .map(|h| h.value.as_str())
}

fn detect_body_mime(headers: &[HeaderItem], body: &str) -> String {
    if let Some(ct) = find_content_type_header(headers) {
        let bare = ct.split(';').next().unwrap_or(ct).trim();
        if !bare.is_empty() {
            return bare.to_owned();
        }
    }
    let trimmed = body.trim();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        "application/json".to_owned()
    } else if trimmed.starts_with('<') {
        "application/xml".to_owned()
    } else {
        "text/plain".to_owned()
    }
}

fn detect_postman_raw_language(headers: &[HeaderItem], body: &str) -> &'static str {
    let mime = detect_body_mime(headers, body).to_ascii_lowercase();
    if mime.contains("json") {
        "json"
    } else if mime.contains("xml") {
        "xml"
    } else if mime.contains("html") {
        "html"
    } else {
        "text"
    }
}

fn serialize_json_pretty_lf(value: &Value) -> Result<String, CompatError> {
    let raw = serde_json::to_string_pretty(value)?;
    Ok(normalize_lf_trailing_newline(&raw))
}

fn normalize_lf_trailing_newline(raw: &str) -> String {
    let lf = raw.replace("\r\n", "\n").replace('\r', "\n");
    if lf.ends_with('\n') {
        lf
    } else {
        format!("{lf}\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ImportFormat, detect_import_format, import_har_12, import_insomnia_v4, import_openapi3,
        import_postman_v21, parse_migration_bundle,
    };

    fn sample_requests() -> Vec<ExportRequestEntry> {
        let mut create_user = RequestSpec::new_http(
            "Create User",
            "POST",
            "https://api.example.com/v1/users?dry_run=false&api_key=raw-query-secret-999",
        );
        if let Some(http) = create_user.http.as_mut() {
            http.headers = vec![
                HeaderItem {
                    name: "Authorization".to_owned(),
                    value: "Bearer top-secret-bearer-token".to_owned(),
                    enabled: true,
                },
                HeaderItem {
                    name: "Content-Type".to_owned(),
                    value: "application/json".to_owned(),
                    enabled: true,
                },
                HeaderItem {
                    name: "X-Custom-Trace".to_owned(),
                    value: "trace-42".to_owned(),
                    enabled: true,
                },
            ];
            http.body = Some(
                r#"{"name":"Alice","age":30,"active":true,"password":"raw-body-password-777"}"#
                    .to_owned(),
            );
        }

        let mut get_user = RequestSpec::new_http(
            "Get User By ID",
            "GET",
            "https://api.example.com/v1/users/:id?include_roles=true&limit=25",
        );
        if let Some(http) = get_user.http.as_mut() {
            http.headers = vec![
                HeaderItem {
                    name: "Authorization".to_owned(),
                    value: "Bearer {{ secret.API_TOKEN }}".to_owned(),
                    enabled: true,
                },
                HeaderItem {
                    name: "Accept".to_owned(),
                    value: "application/json".to_owned(),
                    enabled: true,
                },
            ];
        }

        vec![
            ExportRequestEntry {
                folder_path: vec!["Core API".to_owned(), "Users".to_owned()],
                spec: create_user,
            },
            ExportRequestEntry {
                folder_path: vec!["Core API".to_owned(), "Users".to_owned()],
                spec: get_user,
            },
        ]
    }

    fn sample_environments() -> Vec<ExportEnvironmentEntry> {
        vec![
            ExportEnvironmentEntry {
                name: "base".to_owned(),
                is_production: false,
                variables: BTreeMap::from([
                    ("BASE_URL".to_owned(), "https://api.example.com".to_owned()),
                    ("API_SECRET".to_owned(), "raw-env-secret-555".to_owned()),
                    ("VAULT_REF".to_owned(), "$secret:EXISTING_KEY".to_owned()),
                ]),
            },
            ExportEnvironmentEntry {
                name: "production".to_owned(),
                is_production: true,
                variables: BTreeMap::from([
                    ("BASE_URL".to_owned(), "https://prod.example.com".to_owned()),
                    (
                        "STRIPE_KEY".to_owned(),
                        "sk_live_never_emit_this".to_owned(),
                    ),
                ]),
            },
        ]
    }

    #[test]
    fn insomnia_v4_round_trip_preserves_structure_and_masks_secrets() {
        let requests = sample_requests();
        let envs = sample_environments();

        let json_str = export_insomnia_v4(
            "Demo Workspace",
            &requests,
            &envs,
            ExportOptions { mask_secrets: true },
        )
        .unwrap();

        assert!(!json_str.contains("top-secret-bearer-token"));
        assert!(!json_str.contains("raw-query-secret-999"));
        assert!(!json_str.contains("raw-body-password-777"));
        assert!(!json_str.contains("raw-env-secret-555"));
        assert!(!json_str.contains("sk_live_never_emit_this"));
        assert!(json_str.contains("<REDACTED:AUTHORIZATION>"));
        assert!(json_str.contains("<REDACTED:API_KEY>"));
        assert!(json_str.contains("<REDACTED:PASSWORD>"));
        assert!(json_str.contains("Bearer {{ secret.API_TOKEN }}"));

        // Auto-detection & direct importer round-trip.
        assert_eq!(
            detect_import_format(&json_str).unwrap(),
            ImportFormat::InsomniaV4
        );
        let imported = import_insomnia_v4(&json_str).unwrap();
        assert_eq!(imported.len(), 2);
        assert_eq!(imported[0].name, "Create User");
        assert_eq!(imported[0].http.as_ref().unwrap().method, "POST");
        assert_eq!(
            imported[0].http.as_ref().unwrap().url,
            "https://api.example.com/v1/users"
        );
        assert_eq!(imported[1].name, "Get User By ID");

        // Full bundle round-trip verifies nested request_group folders, query params, and envs.
        let bundle = parse_migration_bundle(ImportFormat::InsomniaV4, &json_str).unwrap();
        assert_eq!(bundle.source_name.as_deref(), Some("Demo Workspace"));
        assert_eq!(bundle.requests.len(), 2);
        assert_eq!(bundle.requests[0].folder_path, vec!["Core API", "Users"]);
        assert!(
            bundle.requests[0]
                .spec
                .http
                .as_ref()
                .unwrap()
                .url
                .contains("dry_run=false")
        );
        assert_eq!(bundle.environments.len(), 2);
        assert_eq!(bundle.detected_secrets.len(), 0);
    }

    #[test]
    fn postman_v21_round_trip_preserves_folders_and_masks_secrets() {
        let requests = sample_requests();
        let envs = sample_environments();

        let json_str = export_postman_v21(
            "Demo Workspace",
            &requests,
            &envs,
            ExportOptions { mask_secrets: true },
        )
        .unwrap();

        assert!(!json_str.contains("top-secret-bearer-token"));
        assert!(!json_str.contains("raw-query-secret-999"));
        assert!(!json_str.contains("raw-body-password-777"));
        assert!(!json_str.contains("raw-env-secret-555"));
        assert!(!json_str.contains("sk_live_never_emit_this"));
        assert!(json_str.contains("<REDACTED:AUTHORIZATION>"));
        assert!(json_str.contains("<REDACTED:API_KEY>"));

        assert_eq!(
            detect_import_format(&json_str).unwrap(),
            ImportFormat::PostmanV21
        );
        let imported = import_postman_v21(&json_str).unwrap();
        assert_eq!(imported.len(), 2);
        assert_eq!(imported[0].name, "Create User");
        assert_eq!(imported[0].http.as_ref().unwrap().method, "POST");
        assert!(
            imported[0]
                .http
                .as_ref()
                .unwrap()
                .url
                .contains("dry_run=false")
        );
        assert!(
            imported[0]
                .http
                .as_ref()
                .unwrap()
                .url
                .contains("api_key=<REDACTED:API_KEY>")
        );

        let bundle = parse_migration_bundle(ImportFormat::PostmanV21, &json_str).unwrap();
        assert_eq!(bundle.source_name.as_deref(), Some("Demo Workspace"));
        assert_eq!(bundle.requests.len(), 2);
        assert_eq!(bundle.requests[0].folder_path, vec!["Core API", "Users"]);
        assert_eq!(bundle.detected_secrets.len(), 0);
    }

    #[test]
    fn openapi_31_round_trip_infers_paths_params_and_json_schema() {
        let requests = sample_requests();

        let yaml_str = export_openapi_31(
            "Users Service",
            "2.1.0",
            &requests,
            ExportOptions { mask_secrets: true },
        )
        .unwrap();

        assert!(yaml_str.contains("openapi: 3.1.0") || yaml_str.contains("openapi: '3.1.0'"));
        assert!(!yaml_str.contains("top-secret-bearer-token"));
        assert!(!yaml_str.contains("raw-query-secret-999"));
        assert!(!yaml_str.contains("raw-body-password-777"));

        let doc: Value = serde_yaml_ng::from_str(&yaml_str).unwrap();
        assert_eq!(doc["info"]["title"], "Users Service");
        assert_eq!(doc["info"]["version"], "2.1.0");
        assert_eq!(doc["servers"][0]["url"], "https://api.example.com");

        // Verify normalized path `/v1/users/{id}` and inferred query param schemas.
        let get_op = &doc["paths"]["/v1/users/{id}"]["get"];
        assert_eq!(get_op["summary"], "Get User By ID");
        let params = get_op["parameters"].as_array().unwrap();
        assert!(
            params
                .iter()
                .any(|p| p["name"] == "id" && p["in"] == "path")
        );
        assert!(
            params
                .iter()
                .any(|p| p["name"] == "limit" && p["schema"]["type"] == "integer")
        );
        assert!(
            params
                .iter()
                .any(|p| p["name"] == "include_roles" && p["schema"]["type"] == "boolean")
        );

        // Verify inferred JSON request body schema on POST /v1/users.
        let post_schema = &doc["paths"]["/v1/users"]["post"]["requestBody"]["content"]["application/json"]
            ["schema"];
        assert_eq!(post_schema["type"], "object");
        assert_eq!(post_schema["properties"]["name"]["type"], "string");
        assert_eq!(post_schema["properties"]["age"]["type"], "integer");
        assert_eq!(post_schema["properties"]["active"]["type"], "boolean");

        // Round-trip via `import_openapi3`.
        assert_eq!(
            detect_import_format(&yaml_str).unwrap(),
            ImportFormat::OpenApi3
        );
        let imported = import_openapi3(&yaml_str).unwrap();
        assert_eq!(imported.len(), 2);
        assert!(imported.iter().any(|r| {
            r.http
                .as_ref()
                .is_some_and(|h| h.method == "POST" && h.url == "https://api.example.com/v1/users")
        }));
        assert!(imported.iter().any(|r| {
            r.http.as_ref().is_some_and(|h| {
                h.method == "GET" && h.url == "https://api.example.com/v1/users/{id}"
            })
        }));
    }

    #[test]
    fn har_12_round_trip_and_secret_masking() {
        let requests = sample_requests();

        let har_str = export_har_12(&requests, ExportOptions { mask_secrets: true }).unwrap();

        assert!(!har_str.contains("top-secret-bearer-token"));
        assert!(!har_str.contains("raw-query-secret-999"));
        assert!(!har_str.contains("raw-body-password-777"));
        assert!(har_str.contains("<REDACTED:AUTHORIZATION>"));
        assert!(har_str.contains("<REDACTED:API_KEY>"));

        let parsed: Value = serde_json::from_str(&har_str).unwrap();
        assert_eq!(parsed["log"]["version"], "1.2");
        assert_eq!(parsed["log"]["creator"]["name"], "Radome");
        assert_eq!(parsed["log"]["entries"].as_array().unwrap().len(), 2);

        assert_eq!(detect_import_format(&har_str).unwrap(), ImportFormat::Har12);
        let imported = import_har_12(&har_str).unwrap();
        assert_eq!(imported.len(), 2);
        assert_eq!(imported[0].http.as_ref().unwrap().method, "POST");
        assert!(
            imported[0]
                .http
                .as_ref()
                .unwrap()
                .headers
                .iter()
                .any(|h| h.name == "Authorization" && h.value == "<REDACTED:AUTHORIZATION>")
        );
        assert!(
            imported[0]
                .http
                .as_ref()
                .unwrap()
                .body
                .as_deref()
                .unwrap()
                .contains("<REDACTED:PASSWORD>")
        );
    }

    #[test]
    fn url_userinfo_and_masked_secret_counts_are_tracked_accurately() {
        let mut req = RequestSpec::new_http(
            "Auth URL",
            "GET",
            "https://alice:hunter2@api.example.com/v1/me?token=tok-123",
        );
        if let Some(http) = req.http.as_mut() {
            http.headers.push(HeaderItem {
                name: "X-API-Key".to_owned(),
                value: "raw-key-456".to_owned(),
                enabled: true,
            });
        }
        let entries = vec![ExportRequestEntry {
            folder_path: Vec::new(),
            spec: req,
        }];

        let out = export_collection(
            ExportFormat::PostmanV21,
            "Security Test",
            "1.0.0",
            &entries,
            &[],
            ExportOptions { mask_secrets: true },
        )
        .unwrap();

        assert!(!out.content.contains("hunter2"));
        assert!(!out.content.contains("tok-123"));
        assert!(!out.content.contains("raw-key-456"));
        assert_eq!(out.request_count, 1);
        assert_eq!(out.masked_secret_count, 3);
    }

    #[test]
    fn unmasked_mode_preserves_literal_values_when_explicitly_requested() {
        let mut req = RequestSpec::new_http(
            "Local Debug",
            "GET",
            "https://localhost:8080/debug?token=local-dev-tok",
        );
        if let Some(http) = req.http.as_mut() {
            http.headers.push(HeaderItem {
                name: "Authorization".to_owned(),
                value: "Bearer local-dev-secret".to_owned(),
                enabled: true,
            });
        }
        let entries = vec![ExportRequestEntry {
            folder_path: Vec::new(),
            spec: req,
        }];

        let out = export_collection(
            ExportFormat::Har12,
            "Debug",
            "1.0.0",
            &entries,
            &[],
            ExportOptions {
                mask_secrets: false,
            },
        )
        .unwrap();
        assert!(out.content.contains("local-dev-secret"));
        assert!(out.content.contains("local-dev-tok"));
        assert_eq!(out.masked_secret_count, 0);
    }

    #[test]
    fn openapi_groups_same_path_methods_and_handles_template_urls() {
        let get_orders = RequestSpec::new_http(
            "List Orders",
            "GET",
            "{{ env.BASE_URL }}/v1/orders?page=1&min_total=12.5",
        );
        let mut create_order =
            RequestSpec::new_http("Create Order", "POST", "{{ env.BASE_URL }}/v1/orders");
        if let Some(http) = create_order.http.as_mut() {
            http.body = Some(r#"{"items":[{"sku":"A1","qty":2}],"notes":null}"#.to_owned());
        }
        let get_order = RequestSpec::new_http(
            "Get Order",
            "GET",
            "{{ env.BASE_URL }}/v1/orders/{{ env.ORDER_ID }}",
        );

        let entries = vec![
            ExportRequestEntry {
                folder_path: vec!["Orders".to_owned()],
                spec: get_orders,
            },
            ExportRequestEntry {
                folder_path: vec!["Orders".to_owned()],
                spec: create_order,
            },
            ExportRequestEntry {
                folder_path: vec!["Orders".to_owned()],
                spec: get_order,
            },
        ];

        let yaml = export_openapi_31(
            "Orders API",
            "1.2.0",
            &entries,
            ExportOptions { mask_secrets: true },
        )
        .unwrap();
        let doc: Value = serde_yaml_ng::from_str(&yaml).unwrap();
        assert_eq!(doc["servers"][0]["url"], "{{ env.BASE_URL }}");
        assert!(doc["paths"]["/v1/orders"]["get"].is_object());
        assert!(doc["paths"]["/v1/orders"]["post"].is_object());
        assert!(doc["paths"]["/v1/orders/{ORDER_ID}"]["get"].is_object());

        let post_schema = &doc["paths"]["/v1/orders"]["post"]["requestBody"]["content"]["application/json"]
            ["schema"];
        assert_eq!(post_schema["properties"]["items"]["type"], "array");
        assert_eq!(
            post_schema["properties"]["items"]["items"]["properties"]["qty"]["type"],
            "integer"
        );
        assert_eq!(post_schema["properties"]["notes"]["type"], "null");
    }

    const TEST_JWT: &str = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c";

    #[test]
    fn raw_secret_value_detection_covers_basic_jwt_and_webhook_secrets() {
        assert!(looks_like_raw_secret_value("Basic dXNlcjpwYXNz"));
        assert!(looks_like_raw_secret_value(TEST_JWT));
        assert!(looks_like_raw_secret_value("whsec_abc123"));
        assert!(looks_like_raw_secret_value("Bearer sk_live_abcdef123456"));
        assert!(looks_like_raw_secret_value("sk_live_abcdef123456"));
        assert!(!looks_like_raw_secret_value("Bearer {{ secret.TOKEN }}"));
        assert!(!looks_like_raw_secret_value("Basic {{ secret.TOKEN }}"));
        assert!(!looks_like_raw_secret_value("eyJshort"));
        assert!(!looks_like_raw_secret_value(
            "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.onlyone"
        ));
        assert!(!looks_like_raw_secret_value("hello world"));
    }

    #[test]
    fn form_urlencoded_body_masks_secrets_and_preserves_placeholders() {
        let mut count = 0usize;
        let masked = sanitize_body(
            "password=rawsecret&user=alice&api_key=abc",
            true,
            &mut count,
        );
        assert_eq!(count, 2);
        assert!(!masked.contains("rawsecret"));
        assert!(!masked.contains("api_key=abc"));
        assert!(masked.contains("password=<REDACTED:PASSWORD>"));
        assert!(masked.contains("user=alice"));
        assert!(masked.contains("api_key=<REDACTED:API_KEY>"));

        let mut placeholder_count = 0usize;
        let preserved = sanitize_body(
            "password=$secret:DB_PASS&refresh_token={{ secret.REFRESH }}&user=alice",
            true,
            &mut placeholder_count,
        );
        assert_eq!(placeholder_count, 0);
        assert_eq!(
            preserved,
            "password=$secret:DB_PASS&refresh_token={{ secret.REFRESH }}&user=alice"
        );

        let mut mixed_count = 0usize;
        let mixed = sanitize_body(
            "password=$secret:DB_PASS&api_key=abc",
            true,
            &mut mixed_count,
        );
        assert_eq!(mixed_count, 1);
        assert!(mixed.contains("password=$secret:DB_PASS"));
        assert!(mixed.contains("api_key=<REDACTED:API_KEY>"));
        assert!(!mixed.contains("abc"));
    }

    #[test]
    fn xml_and_plain_text_bodies_mask_secrets() {
        let mut count = 0usize;
        let xml = sanitize_body(
            "<auth><password>rawsecret</password><user>alice</user></auth>",
            true,
            &mut count,
        );
        assert_eq!(count, 1);
        assert!(!xml.contains("rawsecret"));
        assert!(xml.contains("<password><REDACTED:PASSWORD></password>"));
        assert!(xml.contains("<user>alice</user>"));

        let mut auth_count = 0usize;
        let authorization = sanitize_body(
            "Authorization: Bearer sk_live_abcdef123456",
            true,
            &mut auth_count,
        );
        assert!(auth_count >= 1);
        assert!(!authorization.contains("sk_live_abcdef123456"));
        assert!(authorization.contains("<REDACTED:AUTHORIZATION>"));

        let mut jwt_count = 0usize;
        let jwt_body = format!("user=alice\ntoken={TEST_JWT}");
        let jwt_masked = sanitize_body(&jwt_body, true, &mut jwt_count);
        assert_eq!(jwt_count, 1);
        assert!(!jwt_masked.contains(TEST_JWT));
        assert!(jwt_masked.contains("token=<REDACTED:TOKEN>"));
        assert!(jwt_masked.contains("user=alice"));

        let mut standalone_count = 0usize;
        let standalone = sanitize_body(
            "credentials include eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c and ghp_abc123DEF",
            true,
            &mut standalone_count,
        );
        assert_eq!(standalone_count, 2);
        assert!(!standalone.contains(TEST_JWT));
        assert!(!standalone.contains("ghp_abc123DEF"));
        assert!(standalone.contains("<REDACTED:SECRET>"));
    }

    #[test]
    fn url_userinfo_path_query_and_fragment_secrets_are_masked() {
        let mut count = 0usize;
        let parsed = sanitize_and_split_url(
            "https://user:pass@api.example.com/v1/keys/sk_live_abc123?api_key=secret#access_token=rawfrag",
            true,
            &mut count,
        );
        assert_eq!(count, 4);
        assert!(!parsed.full_url.contains("user:pass"));
        assert!(!parsed.full_url.contains("sk_live_abc123"));
        assert!(!parsed.full_url.contains("api_key=secret"));
        assert!(!parsed.full_url.contains("rawfrag"));
        assert!(parsed.full_url.contains("<REDACTED:URL_CREDENTIALS>"));
        assert!(parsed.full_url.contains("/v1/keys/<REDACTED:PATH_SECRET>"));
        assert!(parsed.full_url.contains("api_key=<REDACTED:API_KEY>"));
        assert!(
            parsed
                .full_url
                .contains("access_token=<REDACTED:ACCESS_TOKEN>")
        );
        assert_eq!(
            parsed.fragment.as_deref(),
            Some("access_token=<REDACTED:ACCESS_TOKEN>")
        );

        let mut frag_count = 0usize;
        let raw_fragment = sanitize_and_split_url(
            "https://api.example.com/callback#eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c",
            true,
            &mut frag_count,
        );
        assert_eq!(frag_count, 1);
        assert_eq!(
            raw_fragment.fragment.as_deref(),
            Some("<REDACTED:FRAGMENT>")
        );
        assert!(!raw_fragment.full_url.contains(TEST_JWT));
        assert!(raw_fragment.full_url.ends_with("#<REDACTED:FRAGMENT>"));
    }

    #[test]
    fn env_values_with_embedded_url_credentials_are_masked() {
        let mut count = 0usize;
        let db = sanitize_env_value(
            "DATABASE_URL",
            "postgres://dbuser:dbpass@db.example/app",
            true,
            &mut count,
        );
        assert_eq!(count, 1);
        assert!(!db.contains("dbuser"));
        assert!(!db.contains("dbpass"));
        assert!(db.contains("<REDACTED:URL_CREDENTIALS>@db.example/app"));

        let dsn = sanitize_env_value(
            "SENTRY_DSN",
            "https://abc123@o1.ingest.example/1",
            true,
            &mut count,
        );
        assert_eq!(count, 2);
        assert!(!dsn.contains("abc123"));
        assert!(dsn.contains("<REDACTED:URL_CREDENTIALS>@o1.ingest.example/1"));

        let base = sanitize_env_value("BASE_URL", "https://api.example.com", true, &mut count);
        assert_eq!(count, 2);
        assert_eq!(base, "https://api.example.com");
    }

    #[test]
    fn jwt_secrets_are_masked_in_headers_query_and_env() {
        let mut count = 0usize;
        let header = HeaderItem {
            name: "X-Session".to_owned(),
            value: TEST_JWT.to_owned(),
            enabled: true,
        };
        let masked_header = sanitize_header_value(&header, true, &mut count);
        assert!(!masked_header.contains(TEST_JWT));
        assert!(masked_header.starts_with("<REDACTED:"));

        let url = sanitize_and_split_url(
            &format!("https://api.example.com/me?data={TEST_JWT}"),
            true,
            &mut count,
        );
        assert!(!url.full_url.contains(TEST_JWT));
        assert!(url.full_url.contains("data=<REDACTED:DATA>"));

        let env = sanitize_env_value("SESSION_BLOB", TEST_JWT, true, &mut count);
        assert!(!env.contains(TEST_JWT));
        assert!(env.contains("<REDACTED:"));
        assert_eq!(count, 3);
    }

    #[test]
    fn empty_export_and_format_parser_behave_cleanly() {
        assert_eq!(
            ExportFormat::parse("insomnia-v4").unwrap(),
            ExportFormat::InsomniaV4
        );
        assert_eq!(
            ExportFormat::parse("postman").unwrap(),
            ExportFormat::PostmanV21
        );
        assert_eq!(
            ExportFormat::parse("openapi_3.1").unwrap(),
            ExportFormat::OpenApi31
        );
        assert_eq!(ExportFormat::parse("har").unwrap(), ExportFormat::Har12);
        assert!(ExportFormat::parse("unknown_fmt").is_err());

        for fmt in [
            ExportFormat::InsomniaV4,
            ExportFormat::PostmanV21,
            ExportFormat::OpenApi31,
            ExportFormat::Har12,
        ] {
            let out = export_collection(fmt, "", "", &[], &[], ExportOptions::default()).unwrap();
            assert_eq!(out.request_count, 0);
            assert_eq!(out.masked_secret_count, 0);
            assert!(out.content.ends_with('\n'));
        }
    }
}
