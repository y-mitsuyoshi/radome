//! Full 1-click migration parser for Insomnia v4/v5, Postman v2.1, Postman Environments,
//! Bruno `.bru`, `OpenAPI` 3, HAR 1.2, and cURL.
//!
//! Preserves nested folders, headers, query parameters, bodies, auth metadata, pre/post
//! scripts, environments, template syntax translation, and automatic secret extraction.

use std::collections::{BTreeMap, BTreeSet};

use radome_core::{EnvironmentFile, HeaderItem, RequestSpec, SecretString};
use serde_json::Value;

use crate::{
    CompatError, ImportFormat, import_bruno, import_curl, import_har_12, import_openapi3,
    is_sensitive_header,
};

/// A detected secret extracted during migration.
///
/// Custom `Debug` always redacts `value` so plaintext credentials never appear in logs.
#[derive(Clone, PartialEq, Eq)]
pub struct DetectedSecret {
    pub key: String,
    pub source: String,
    pub value: SecretString,
}

impl std::fmt::Debug for DetectedSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DetectedSecret")
            .field("key", &self.key)
            .field("source", &self.source)
            .field("value", &"[REDACTED]")
            .finish()
    }
}

/// A single migrated request with folder ancestry, body mode, auth summary, and scripts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigratedRequest {
    pub folder_path: Vec<String>,
    pub spec: RequestSpec,
    pub body_mode: Option<String>,
    pub auth_summary: Option<String>,
    pub pre_script: Option<String>,
    pub post_script: Option<String>,
}

/// Complete migration bundle produced by [`parse_migration_bundle`].
#[derive(Debug, Clone)]
pub struct MigrationBundle {
    pub detected_format: ImportFormat,
    pub source_name: Option<String>,
    pub folders: Vec<String>,
    pub requests: Vec<MigratedRequest>,
    pub environments: Vec<EnvironmentFile>,
    pub detected_secrets: Vec<DetectedSecret>,
    pub warnings: Vec<String>,
}

/// Auto-detects the import format of `raw` (JSON, YAML, Bruno `.bru`, or cURL).
pub fn detect_import_format(raw: &str) -> Result<ImportFormat, CompatError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CompatError::UnsupportedFormat(
            "empty migration input".to_owned(),
        ));
    }

    if trimmed
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("curl"))
        && trimmed
            .as_bytes()
            .get(4)
            .is_none_or(u8::is_ascii_whitespace)
    {
        return Ok(ImportFormat::Curl);
    }

    if let Ok(json_val) = serde_json::from_str::<Value>(trimmed)
        && let Some(fmt) = detect_from_value(&json_val)
    {
        return Ok(fmt);
    }

    // Bruno `.bru` detection before YAML (since `.bru` blocks contain colons and braces).
    if looks_like_bruno(trimmed) {
        return Ok(ImportFormat::Bruno);
    }

    if let Ok(yaml_val) = serde_yaml_ng::from_str::<Value>(trimmed)
        && let Some(fmt) = detect_from_value(&yaml_val)
    {
        return Ok(fmt);
    }

    Err(CompatError::UnsupportedFormat(
        "could not auto-detect format (supported: Insomnia v4/v5, Postman v2.1, Postman Environment, Bruno, OpenAPI 3, HAR 1.2, cURL)".to_owned(),
    ))
}

fn detect_from_value(val: &Value) -> Option<ImportFormat> {
    let obj = val.as_object()?;
    if obj.get("_type").and_then(Value::as_str) == Some("export")
        || obj.get("resources").and_then(Value::as_array).is_some()
    {
        return Some(ImportFormat::InsomniaV4);
    }
    if obj
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|t| t.starts_with("collection.insomnia.rest"))
        || obj.get("collection").and_then(Value::as_array).is_some()
    {
        return Some(ImportFormat::InsomniaV5);
    }
    if obj.get("_postman_variable_scope").and_then(Value::as_str) == Some("environment")
        || (obj.get("values").and_then(Value::as_array).is_some()
            && obj.get("item").is_none()
            && obj.get("name").and_then(Value::as_str).is_some())
    {
        return Some(ImportFormat::PostmanEnvironment);
    }
    if obj.get("item").and_then(Value::as_array).is_some()
        || obj
            .get("info")
            .and_then(|i| i.get("schema"))
            .and_then(Value::as_str)
            .is_some_and(|s| s.contains("getpostman.com"))
    {
        return Some(ImportFormat::PostmanV21);
    }
    if obj
        .get("log")
        .and_then(|l| l.get("entries"))
        .and_then(Value::as_array)
        .is_some()
    {
        return Some(ImportFormat::Har12);
    }
    if obj.get("openapi").is_some() && obj.get("paths").and_then(Value::as_object).is_some() {
        return Some(ImportFormat::OpenApi3);
    }
    None
}

fn looks_like_bruno(text: &str) -> bool {
    let has_block = |prefix: &str| {
        text.lines().any(|line| {
            let t = line.trim();
            t.starts_with(prefix) && t.ends_with('{')
        })
    };
    has_block("meta ")
        || has_block("get ")
        || has_block("post ")
        || has_block("put ")
        || has_block("delete ")
        || has_block("patch ")
        || has_block("headers ")
}

/// Parses an external collection or environment export into a full [`MigrationBundle`].
#[allow(clippy::too_many_lines)]
pub fn parse_migration_bundle(
    format: ImportFormat,
    raw: &str,
) -> Result<MigrationBundle, CompatError> {
    let resolved_format = match format {
        ImportFormat::Auto => detect_import_format(raw)?,
        other => other,
    };

    match resolved_format {
        ImportFormat::Auto => Err(CompatError::UnsupportedFormat(
            "could not resolve auto format".to_owned(),
        )),
        ImportFormat::InsomniaV4 => parse_insomnia_v4_bundle(raw),
        ImportFormat::InsomniaV5 => parse_insomnia_v5_bundle(raw),
        ImportFormat::PostmanV21 => parse_postman_v21_bundle(raw),
        ImportFormat::PostmanEnvironment => parse_postman_environment_bundle(raw),
        ImportFormat::Bruno => {
            let mut spec = import_bruno(raw)?;
            let mut secrets = SecretCollector::new();
            sanitize_request_spec(&mut spec, &mut secrets);
            Ok(MigrationBundle {
                detected_format: ImportFormat::Bruno,
                source_name: Some(spec.name.clone()),
                folders: Vec::new(),
                requests: vec![MigratedRequest {
                    folder_path: Vec::new(),
                    spec,
                    body_mode: None,
                    auth_summary: None,
                    pre_script: None,
                    post_script: None,
                }],
                environments: Vec::new(),
                detected_secrets: secrets.into_vec(),
                warnings: Vec::new(),
            })
        }
        ImportFormat::OpenApi3 => {
            let specs = import_openapi3(raw)?;
            let requests = specs
                .into_iter()
                .map(|spec| MigratedRequest {
                    folder_path: Vec::new(),
                    spec,
                    body_mode: None,
                    auth_summary: None,
                    pre_script: None,
                    post_script: None,
                })
                .collect();
            Ok(MigrationBundle {
                detected_format: ImportFormat::OpenApi3,
                source_name: None,
                folders: Vec::new(),
                requests,
                environments: Vec::new(),
                detected_secrets: Vec::new(),
                warnings: Vec::new(),
            })
        }
        ImportFormat::Har12 => {
            let mut secrets = SecretCollector::new();
            let specs = import_har_12(raw)?;
            let requests = specs
                .into_iter()
                .map(|mut spec| {
                    sanitize_request_spec(&mut spec, &mut secrets);
                    MigratedRequest {
                        folder_path: Vec::new(),
                        spec,
                        body_mode: None,
                        auth_summary: None,
                        pre_script: None,
                        post_script: None,
                    }
                })
                .collect();
            Ok(MigrationBundle {
                detected_format: ImportFormat::Har12,
                source_name: Some("HAR 1.2 Capture".to_owned()),
                folders: Vec::new(),
                requests,
                environments: Vec::new(),
                detected_secrets: secrets.into_vec(),
                warnings: Vec::new(),
            })
        }
        ImportFormat::Curl => {
            let mut secrets = SecretCollector::new();
            let mut spec = import_curl(raw)?;
            sanitize_request_spec(&mut spec, &mut secrets);
            Ok(MigrationBundle {
                detected_format: ImportFormat::Curl,
                source_name: Some(spec.name.clone()),
                folders: Vec::new(),
                requests: vec![MigratedRequest {
                    folder_path: Vec::new(),
                    spec,
                    body_mode: None,
                    auth_summary: None,
                    pre_script: None,
                    post_script: None,
                }],
                environments: Vec::new(),
                detected_secrets: secrets.into_vec(),
                warnings: Vec::new(),
            })
        }
    }
}

/// Translates Insomnia (`{{ _.var }}`) and Postman (`{{var}}`, `{{$guid}}`, etc.)
/// template expressions into Radome `{{ env.* }}` / `{{ secret.* }}` / built-in syntax.
pub fn translate_template_syntax(input: &str, secret_var_names: &BTreeSet<String>) -> String {
    if !input.contains("{{") {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];
        let Some(end) = after_open.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let expr = after_open[..end].trim();
        let translated = translate_single_expr(expr, secret_var_names);
        out.push_str(&translated);
        rest = &after_open[end + 2..];
    }
    out.push_str(rest);
    out
}

fn translate_single_expr(expr: &str, secret_var_names: &BTreeSet<String>) -> String {
    if expr.is_empty() {
        return "{{}}".to_owned();
    }
    // Already valid Radome syntax.
    if expr.starts_with("env.")
        || expr.starts_with("secret.")
        || expr.starts_with("chain(")
        || expr.contains('(')
    {
        return format!("{{{{ {expr} }}}}");
    }

    // Postman dynamic variables (`$guid`, `$timestamp`, etc.).
    match expr {
        "$guid" | "$randomUUID" => return "{{ uuidv4() }}".to_owned(),
        "$timestamp" => return "{{ timestamp() }}".to_owned(),
        "$isoTimestamp" => return "{{ now('iso8601') }}".to_owned(),
        "$randomInt" => return "{{ random_int(0, 1000) }}".to_owned(),
        _ => {}
    }

    // Insomnia `_.var` or `_.nested.var`
    let raw_key = expr.strip_prefix("_.").unwrap_or(expr).trim();
    let clean_key = normalize_var_key(raw_key);
    let upper_key = canonical_secret_env_key(&clean_key);
    if secret_var_names.contains(&clean_key)
        || secret_var_names.contains(raw_key)
        || secret_var_names.contains(&upper_key)
    {
        format!("{{{{ secret.{upper_key} }}}}")
    } else {
        format!("{{{{ env.{clean_key} }}}}")
    }
}

fn normalize_var_key(raw: &str) -> String {
    raw.trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

pub(crate) fn canonical_secret_env_key(raw: &str) -> String {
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
        "MIGRATED_SECRET".to_owned()
    } else {
        out
    }
}

/// Returns `true` if a variable/header/field name looks like a credential or secret.
pub fn looks_like_secret_key(key: &str) -> bool {
    let lower = key.trim().to_ascii_lowercase();
    let compact: String = lower
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    [
        "token",
        "secret",
        "password",
        "passwd",
        "api_key",
        "apikey",
        "auth",
        "bearer",
        "private_key",
        "privatekey",
        "access_key",
        "accesskey",
        "client_secret",
        "signing_key",
        "session_key",
        "cookie",
    ]
    .iter()
    .any(|needle| compact.contains(needle))
}

fn is_already_placeholder(val: &str) -> bool {
    let trimmed = val.trim();
    trimmed.is_empty()
        || trimmed.starts_with("$secret:")
        || (trimmed.contains("{{") && trimmed.contains("}}"))
        || trimmed.starts_with("<REDACTED")
}

struct SecretCollector {
    by_key: BTreeMap<String, DetectedSecret>,
    secret_var_names: BTreeSet<String>,
}

impl SecretCollector {
    fn new() -> Self {
        Self {
            by_key: BTreeMap::new(),
            secret_var_names: BTreeSet::new(),
        }
    }

    fn record(&mut self, raw_key: &str, source: String, raw_value: &str) -> String {
        let key = canonical_secret_env_key(raw_key);
        self.secret_var_names.insert(raw_key.trim().to_owned());
        self.secret_var_names.insert(normalize_var_key(raw_key));
        self.secret_var_names.insert(key.clone());
        self.by_key
            .entry(key.clone())
            .or_insert_with(|| DetectedSecret {
                key: key.clone(),
                source,
                value: SecretString::new(raw_value.to_owned()),
            });
        key
    }

    fn into_vec(self) -> Vec<DetectedSecret> {
        self.by_key.into_values().collect()
    }
}

fn sanitize_request_spec(spec: &mut RequestSpec, secrets: &mut SecretCollector) {
    if let Some(http) = spec.http.as_mut() {
        http.url = translate_template_syntax(&http.url, &secrets.secret_var_names);
        for hdr in &mut http.headers {
            hdr.value = translate_template_syntax(&hdr.value, &secrets.secret_var_names);
            if is_sensitive_header(&hdr.name) && !is_already_placeholder(&hdr.value) {
                if let Some((scheme, rest)) = split_auth_scheme(&hdr.value) {
                    if !is_already_placeholder(rest) {
                        let key = secrets.record(
                            &format!("{}_{}", spec.name, hdr.name),
                            format!("header:{}", hdr.name),
                            rest,
                        );
                        hdr.value = format!("{scheme} {{{{ secret.{key} }}}}");
                    }
                } else {
                    let key = secrets.record(
                        &format!("{}_{}", spec.name, hdr.name),
                        format!("header:{}", hdr.name),
                        &hdr.value,
                    );
                    hdr.value = format!("{{{{ secret.{key} }}}}");
                }
            }
        }
        if let Some(body) = http.body.as_mut() {
            *body = translate_template_syntax(body, &secrets.secret_var_names);
        }
    }
}

fn split_auth_scheme(val: &str) -> Option<(&str, &str)> {
    let trimmed = val.trim();
    let (scheme, rest) = trimmed.split_once(' ')?;
    let rest = rest.trim();
    if matches!(
        scheme.to_ascii_lowercase().as_str(),
        "bearer" | "basic" | "token" | "apikey" | "digest" | "hawk"
    ) && !rest.is_empty()
    {
        Some((scheme, rest))
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Insomnia v4
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_lines)]
fn parse_insomnia_v4_bundle(raw: &str) -> Result<MigrationBundle, CompatError> {
    let root: Value = serde_json::from_str(raw)?;
    let resources = root
        .get("resources")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            CompatError::UnsupportedFormat("missing Insomnia resources array".to_owned())
        })?;

    let mut secrets = SecretCollector::new();
    let mut warnings = Vec::new();
    let mut source_name: Option<String> = None;

    // Index folders (`request_group`) & workspaces by `_id`.
    let mut group_info: BTreeMap<String, (String, Option<String>)> = BTreeMap::new();
    let mut environments = Vec::new();

    // Pass 1: collect workspaces, folder hierarchy, and environments (extracting secrets first so
    // request templates know which variable names became secrets!).
    for res in resources {
        let res_type = res.get("_type").and_then(Value::as_str).unwrap_or("");
        let id = res.get("_id").and_then(Value::as_str).unwrap_or("");
        let name = res.get("name").and_then(Value::as_str).unwrap_or("");
        let parent_id = res
            .get("parentId")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);

        match res_type {
            "workspace" => {
                if source_name.is_none() && !name.is_empty() {
                    source_name = Some(name.to_owned());
                }
            }
            "request_group" => {
                if !id.is_empty() {
                    group_info.insert(
                        id.to_owned(),
                        (
                            if name.is_empty() {
                                "Folder".to_owned()
                            } else {
                                name.to_owned()
                            },
                            parent_id,
                        ),
                    );
                }
            }
            "environment" => {
                if let Some(data_obj) = res.get("data").and_then(Value::as_object) {
                    let env_name = normalize_env_name(if name.is_empty() { "base" } else { name });
                    let mut env_file = EnvironmentFile::new(&env_name);
                    env_file.is_production = is_prod_env_name(&env_name);
                    flatten_env_object(
                        data_obj,
                        "",
                        &env_name,
                        &mut env_file.variables,
                        &mut secrets,
                    );
                    if !env_file.variables.is_empty() || env_name == "base" {
                        environments.push(env_file);
                    }
                }
            }
            _ => {}
        }
    }

    // Pass 2: collect requests with resolved folder paths.
    let mut requests = Vec::new();
    let mut folder_set = BTreeSet::new();

    for res in resources {
        if res.get("_type").and_then(Value::as_str) != Some("request") {
            continue;
        }
        let parent_id = res.get("parentId").and_then(Value::as_str);
        let folder_path = resolve_insomnia_folder_path(parent_id, &group_info);
        if !folder_path.is_empty() {
            folder_set.insert(folder_path.join("/"));
        }
        let migrated = parse_insomnia_request(res, folder_path, &mut secrets, &mut warnings);
        requests.push(migrated);
    }

    Ok(MigrationBundle {
        detected_format: ImportFormat::InsomniaV4,
        source_name,
        folders: folder_set.into_iter().collect(),
        requests,
        environments,
        detected_secrets: secrets.into_vec(),
        warnings,
    })
}

fn resolve_insomnia_folder_path(
    start_parent: Option<&str>,
    groups: &BTreeMap<String, (String, Option<String>)>,
) -> Vec<String> {
    let mut chain = Vec::new();
    let mut current = start_parent.map(ToOwned::to_owned);
    let mut visited = BTreeSet::new();
    while let Some(id) = current.take() {
        if !visited.insert(id.clone()) {
            break;
        }
        if let Some((name, next_parent)) = groups.get(&id) {
            chain.push(name.clone());
            current.clone_from(next_parent);
        } else {
            break;
        }
    }
    chain.reverse();
    chain
}

fn parse_insomnia_v5_bundle(raw: &str) -> Result<MigrationBundle, CompatError> {
    let root: Value = serde_yaml_ng::from_str(raw)?;
    if root.get("resources").and_then(Value::as_array).is_some() {
        let json = serde_json::to_string(&root)?;
        let mut bundle = parse_insomnia_v4_bundle(&json)?;
        bundle.detected_format = ImportFormat::InsomniaV5;
        return Ok(bundle);
    }
    let collection = root
        .get("collection")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            CompatError::UnsupportedFormat("missing Insomnia v5 `collection` array".to_owned())
        })?;

    let source_name = root
        .get("name")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let mut secrets = SecretCollector::new();
    let mut warnings = Vec::new();
    let mut environments = Vec::new();

    if let Some(env_val) = root.get("environments") {
        extract_insomnia_v5_envs(env_val, &mut environments, &mut secrets);
    }

    let mut requests = Vec::new();
    let mut folder_set = BTreeSet::new();
    collect_insomnia_v5_bundle_items(
        collection,
        &[],
        &mut folder_set,
        &mut requests,
        &mut secrets,
        &mut warnings,
    );

    Ok(MigrationBundle {
        detected_format: ImportFormat::InsomniaV5,
        source_name,
        folders: folder_set.into_iter().collect(),
        requests,
        environments,
        detected_secrets: secrets.into_vec(),
        warnings,
    })
}

fn extract_insomnia_v5_envs(
    env_val: &Value,
    out: &mut Vec<EnvironmentFile>,
    secrets: &mut SecretCollector,
) {
    if let Some(obj) = env_val.as_object() {
        let env_name =
            normalize_env_name(obj.get("name").and_then(Value::as_str).unwrap_or("base"));
        if let Some(data) = obj.get("data").and_then(Value::as_object) {
            let mut env_file = EnvironmentFile::new(&env_name);
            env_file.is_production = is_prod_env_name(&env_name);
            flatten_env_object(data, "", &env_name, &mut env_file.variables, secrets);
            out.push(env_file);
        }
        if let Some(subs) = obj.get("subEnvironments").and_then(Value::as_array) {
            for sub in subs {
                extract_insomnia_v5_envs(sub, out, secrets);
            }
        }
    }
}

fn collect_insomnia_v5_bundle_items(
    items: &[Value],
    prefix: &[String],
    folders: &mut BTreeSet<String>,
    requests: &mut Vec<MigratedRequest>,
    secrets: &mut SecretCollector,
    warnings: &mut Vec<String>,
) {
    for item in items {
        if let Some(children) = item.get("children").and_then(Value::as_array) {
            let folder_name = item
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Folder")
                .to_owned();
            let mut next_prefix = prefix.to_vec();
            next_prefix.push(folder_name);
            folders.insert(next_prefix.join("/"));
            collect_insomnia_v5_bundle_items(
                children,
                &next_prefix,
                folders,
                requests,
                secrets,
                warnings,
            );
            continue;
        }
        if item.get("url").and_then(Value::as_str).is_some() {
            let migrated = parse_insomnia_request(item, prefix.to_vec(), secrets, warnings);
            requests.push(migrated);
        }
    }
}

#[allow(clippy::too_many_lines)]
fn parse_insomnia_request(
    res: &Value,
    folder_path: Vec<String>,
    secrets: &mut SecretCollector,
    warnings: &mut Vec<String>,
) -> MigratedRequest {
    let name = res
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Imported Request");
    let method = res
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("GET")
        .to_ascii_uppercase();
    let mut url = translate_template_syntax(
        res.get("url").and_then(Value::as_str).unwrap_or(""),
        &secrets.secret_var_names,
    );

    // Append Insomnia query `parameters`.
    if let Some(params) = res.get("parameters").and_then(Value::as_array) {
        let pairs: Vec<String> = params
            .iter()
            .filter(|p| !p.get("disabled").and_then(Value::as_bool).unwrap_or(false))
            .filter_map(|p| {
                let k = p.get("name").and_then(Value::as_str)?;
                if k.is_empty() {
                    return None;
                }
                let v = translate_template_syntax(
                    p.get("value").and_then(Value::as_str).unwrap_or(""),
                    &secrets.secret_var_names,
                );
                Some(format!("{k}={v}"))
            })
            .collect();
        if !pairs.is_empty() {
            url = crate::append_query_string(&url, &pairs.join("&"));
        }
    }

    let mut headers = Vec::new();
    if let Some(arr) = res.get("headers").and_then(Value::as_array) {
        for h in arr {
            let h_name = h.get("name").and_then(Value::as_str).unwrap_or("");
            let h_val = h.get("value").and_then(Value::as_str).unwrap_or("");
            let disabled = h.get("disabled").and_then(Value::as_bool).unwrap_or(false);
            if !h_name.is_empty() {
                headers.push(HeaderItem {
                    name: h_name.to_owned(),
                    value: translate_template_syntax(h_val, &secrets.secret_var_names),
                    enabled: !disabled,
                });
            }
        }
    }

    let (body_mode, body) = extract_insomnia_body(res.get("body"), &mut headers, secrets);

    // Auth conversion.
    let auth_summary = apply_insomnia_auth(
        res.get("authentication"),
        name,
        &mut url,
        &mut headers,
        secrets,
        warnings,
    );

    let pre_script = res
        .get("preRequestScript")
        .or_else(|| res.get("scripts").and_then(|s| s.get("preRequest")))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let post_script = res
        .get("afterResponseScript")
        .or_else(|| res.get("scripts").and_then(|s| s.get("afterResponse")))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let mut spec = RequestSpec::new_http(name, method, url);
    if let Some(http) = spec.http.as_mut() {
        http.headers = headers;
        http.body = body;
    }
    sanitize_request_spec(&mut spec, secrets);

    MigratedRequest {
        folder_path,
        spec,
        body_mode,
        auth_summary,
        pre_script,
        post_script,
    }
}

fn extract_insomnia_body(
    body_val: Option<&Value>,
    headers: &mut Vec<HeaderItem>,
    secrets: &SecretCollector,
) -> (Option<String>, Option<String>) {
    let Some(b) = body_val else {
        return (None, None);
    };
    let mime = b.get("mimeType").and_then(Value::as_str).unwrap_or("");
    let mode = if mime.contains("json") {
        Some("json".to_owned())
    } else if mime.contains("xml") {
        Some("xml".to_owned())
    } else if mime.contains("x-www-form-urlencoded") {
        Some("form".to_owned())
    } else if mime.contains("multipart/form-data") {
        Some("multipart".to_owned())
    } else if mime.contains("octet-stream") || b.get("fileName").is_some() {
        Some("binary".to_owned())
    } else if !mime.is_empty() {
        Some("raw".to_owned())
    } else {
        None
    };

    if !mime.is_empty()
        && !headers
            .iter()
            .any(|h| h.name.eq_ignore_ascii_case("content-type"))
    {
        headers.push(HeaderItem {
            name: "Content-Type".to_owned(),
            value: mime.to_owned(),
            enabled: true,
        });
    }

    let text = b
        .get("text")
        .and_then(Value::as_str)
        .map(|s| translate_template_syntax(s, &secrets.secret_var_names))
        .or_else(|| {
            b.get("params")
                .and_then(Value::as_array)
                .map(|params| {
                    params
                        .iter()
                        .filter(|p| !p.get("disabled").and_then(Value::as_bool).unwrap_or(false))
                        .filter_map(|p| {
                            let k = p.get("name").and_then(Value::as_str)?;
                            let v = translate_template_syntax(
                                p.get("value").and_then(Value::as_str).unwrap_or(""),
                                &secrets.secret_var_names,
                            );
                            Some(format!("{k}={v}"))
                        })
                        .collect::<Vec<_>>()
                        .join("&")
                })
                .filter(|s| !s.is_empty())
        });
    (mode, text)
}

#[allow(clippy::too_many_lines)]
fn apply_insomnia_auth(
    auth_val: Option<&Value>,
    req_name: &str,
    url: &mut String,
    headers: &mut Vec<HeaderItem>,
    secrets: &mut SecretCollector,
    warnings: &mut Vec<String>,
) -> Option<String> {
    let auth = auth_val?.as_object()?;
    let auth_type = auth.get("type").and_then(Value::as_str).unwrap_or("");
    if auth_type.is_empty() || auth_type == "none" {
        return None;
    }
    let has_auth_header = headers
        .iter()
        .any(|h| h.name.eq_ignore_ascii_case("authorization"));

    match auth_type {
        "bearer" => {
            let raw_tok = auth.get("token").and_then(Value::as_str).unwrap_or("");
            let tok = translate_template_syntax(raw_tok, &secrets.secret_var_names);
            let final_tok = if is_already_placeholder(&tok) {
                tok
            } else {
                let key = secrets.record(
                    &format!("{req_name}_BEARER_TOKEN"),
                    format!("auth:bearer:{req_name}"),
                    &tok,
                );
                format!("{{{{ secret.{key} }}}}")
            };
            if !has_auth_header && !final_tok.is_empty() {
                let prefix = auth
                    .get("prefix")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Bearer");
                headers.push(HeaderItem {
                    name: "Authorization".to_owned(),
                    value: format!("{prefix} {final_tok}"),
                    enabled: true,
                });
            }
            Some("bearer".to_owned())
        }
        "basic" => {
            let user = translate_template_syntax(
                auth.get("username").and_then(Value::as_str).unwrap_or(""),
                &secrets.secret_var_names,
            );
            let pass_raw = translate_template_syntax(
                auth.get("password").and_then(Value::as_str).unwrap_or(""),
                &secrets.secret_var_names,
            );
            let pass_ref = if is_already_placeholder(&pass_raw) {
                pass_raw
            } else {
                let key = secrets.record(
                    &format!("{req_name}_BASIC_PASSWORD"),
                    format!("auth:basic:{req_name}"),
                    &pass_raw,
                );
                format!("{{{{ secret.{key} }}}}")
            };
            if !has_auth_header && (!user.is_empty() || !pass_ref.is_empty()) {
                headers.push(HeaderItem {
                    name: "Authorization".to_owned(),
                    value: build_basic_auth_template_header(&user, &pass_ref),
                    enabled: true,
                });
            }
            Some("basic".to_owned())
        }
        "apikey" => {
            let k_name = auth
                .get("key")
                .and_then(Value::as_str)
                .unwrap_or("X-API-Key");
            let k_val = translate_template_syntax(
                auth.get("value").and_then(Value::as_str).unwrap_or(""),
                &secrets.secret_var_names,
            );
            let final_val = if is_already_placeholder(&k_val) {
                k_val
            } else {
                let key = secrets.record(
                    &format!("{req_name}_{k_name}"),
                    format!("auth:apikey:{req_name}"),
                    &k_val,
                );
                format!("{{{{ secret.{key} }}}}")
            };
            let add_to = auth
                .get("addTo")
                .and_then(Value::as_str)
                .unwrap_or("header");
            if add_to == "queryParams" {
                *url = crate::append_query_string(url, &format!("{k_name}={final_val}"));
            } else if !headers.iter().any(|h| h.name.eq_ignore_ascii_case(k_name)) {
                headers.push(HeaderItem {
                    name: k_name.to_owned(),
                    value: final_val,
                    enabled: true,
                });
            }
            Some("api_key".to_owned())
        }
        "oauth2" | "iam" | "digest" | "hawk" => {
            for secret_field in [
                "clientSecret",
                "secretAccessKey",
                "password",
                "key",
                "token",
            ] {
                if let Some(raw_sec) = auth.get(secret_field).and_then(Value::as_str)
                    && !is_already_placeholder(raw_sec)
                {
                    let _ = secrets.record(
                        &format!("{req_name}_{auth_type}_{secret_field}"),
                        format!("auth:{auth_type}:{req_name}"),
                        raw_sec,
                    );
                }
            }
            warnings.push(format!(
                "Request `{req_name}` uses `{auth_type}` auth — credentials extracted to secrets; verify Auth tab settings."
            ));
            Some(if auth_type == "iam" {
                "aws_sigv4".to_owned()
            } else {
                auth_type.to_owned()
            })
        }
        other => Some(other.to_owned()),
    }
}

// ---------------------------------------------------------------------------
// Postman Collection v2.1 & Postman Environment
// ---------------------------------------------------------------------------

fn parse_postman_v21_bundle(raw: &str) -> Result<MigrationBundle, CompatError> {
    let root: Value = serde_json::from_str(raw)?;
    let items = root
        .get("item")
        .and_then(Value::as_array)
        .ok_or_else(|| CompatError::UnsupportedFormat("missing Postman item array".to_owned()))?;

    let source_name = root
        .get("info")
        .and_then(|i| i.get("name"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);

    let mut secrets = SecretCollector::new();
    let mut warnings = Vec::new();
    let mut environments = Vec::new();

    // Extract collection-level variables into a migrated environment file.
    if let Some(vars) = root.get("variable").and_then(Value::as_array) {
        let env_name = normalize_env_name(source_name.as_deref().unwrap_or("postman"));
        let mut env_file = EnvironmentFile::new(&env_name);
        env_file.is_production = is_prod_env_name(&env_name);
        for v in vars {
            if v.get("disabled").and_then(Value::as_bool).unwrap_or(false) {
                continue;
            }
            let Some(k) = v
                .get("key")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let val = v.get("value").and_then(Value::as_str).unwrap_or("");
            let is_secret =
                v.get("type").and_then(Value::as_str) == Some("secret") || looks_like_secret_key(k);
            if is_secret && !is_already_placeholder(val) {
                let sec_key = secrets.record(k, format!("environment:{env_name}"), val);
                env_file
                    .variables
                    .insert(normalize_var_key(k), format!("$secret:{sec_key}"));
            } else {
                env_file
                    .variables
                    .insert(normalize_var_key(k), val.to_owned());
            }
        }
        if !env_file.variables.is_empty() {
            environments.push(env_file);
        }
    }

    let mut folder_set = BTreeSet::new();
    let mut requests = Vec::new();
    collect_postman_bundle_items(
        items,
        &[],
        &mut folder_set,
        &mut requests,
        &mut secrets,
        &mut warnings,
    );

    Ok(MigrationBundle {
        detected_format: ImportFormat::PostmanV21,
        source_name,
        folders: folder_set.into_iter().collect(),
        requests,
        environments,
        detected_secrets: secrets.into_vec(),
        warnings,
    })
}

fn parse_postman_environment_bundle(raw: &str) -> Result<MigrationBundle, CompatError> {
    let root: Value = serde_json::from_str(raw)?;
    let values = root
        .get("values")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            CompatError::UnsupportedFormat("missing Postman environment `values` array".to_owned())
        })?;
    let raw_name = root
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("postman-env");
    let env_name = normalize_env_name(raw_name);
    let mut env_file = EnvironmentFile::new(&env_name);
    env_file.is_production = is_prod_env_name(&env_name);
    let mut secrets = SecretCollector::new();

    for entry in values {
        let enabled = entry
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        if !enabled {
            continue;
        }
        let Some(k) = entry
            .get("key")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let val = entry.get("value").and_then(Value::as_str).unwrap_or("");
        let is_secret =
            entry.get("type").and_then(Value::as_str) == Some("secret") || looks_like_secret_key(k);
        if is_secret && !is_already_placeholder(val) {
            let sec_key = secrets.record(k, format!("environment:{env_name}"), val);
            env_file
                .variables
                .insert(normalize_var_key(k), format!("$secret:{sec_key}"));
        } else {
            env_file
                .variables
                .insert(normalize_var_key(k), val.to_owned());
        }
    }

    Ok(MigrationBundle {
        detected_format: ImportFormat::PostmanEnvironment,
        source_name: Some(raw_name.to_owned()),
        folders: Vec::new(),
        requests: Vec::new(),
        environments: vec![env_file],
        detected_secrets: secrets.into_vec(),
        warnings: Vec::new(),
    })
}

#[allow(clippy::too_many_lines)]
fn collect_postman_bundle_items(
    items: &[Value],
    prefix: &[String],
    folders: &mut BTreeSet<String>,
    requests: &mut Vec<MigratedRequest>,
    secrets: &mut SecretCollector,
    warnings: &mut Vec<String>,
) {
    for item in items {
        if let Some(children) = item.get("item").and_then(Value::as_array) {
            let folder_name = item
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Folder")
                .to_owned();
            let mut next_prefix = prefix.to_vec();
            next_prefix.push(folder_name);
            folders.insert(next_prefix.join("/"));
            collect_postman_bundle_items(
                children,
                &next_prefix,
                folders,
                requests,
                secrets,
                warnings,
            );
            continue;
        }

        let Some(req) = item.get("request") else {
            continue;
        };
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Postman Request");
        let method = req
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("GET")
            .to_ascii_uppercase();
        let raw_url = match req.get("url") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Object(obj)) => obj
                .get("raw")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            _ => String::new(),
        };
        let mut url = translate_template_syntax(&raw_url, &secrets.secret_var_names);

        let mut headers = Vec::new();
        if let Some(arr) = req.get("header").and_then(Value::as_array) {
            for h in arr {
                let k = h.get("key").and_then(Value::as_str).unwrap_or("");
                let v = h.get("value").and_then(Value::as_str).unwrap_or("");
                let disabled = h.get("disabled").and_then(Value::as_bool).unwrap_or(false);
                if !k.is_empty() {
                    headers.push(HeaderItem {
                        name: k.to_owned(),
                        value: translate_template_syntax(v, &secrets.secret_var_names),
                        enabled: !disabled,
                    });
                }
            }
        }

        let (body_mode, body) = extract_postman_body(req.get("body"), &mut headers, secrets);
        let auth_summary = apply_postman_auth(
            req.get("auth"),
            name,
            &mut url,
            &mut headers,
            secrets,
            warnings,
        );

        let (pre_script, post_script) = extract_postman_scripts(item.get("event"));

        let mut spec = RequestSpec::new_http(name, method, url);
        if let Some(http) = spec.http.as_mut() {
            http.headers = headers;
            http.body = body;
        }
        sanitize_request_spec(&mut spec, secrets);

        requests.push(MigratedRequest {
            folder_path: prefix.to_vec(),
            spec,
            body_mode,
            auth_summary,
            pre_script,
            post_script,
        });
    }
}

#[allow(clippy::too_many_lines)]
fn extract_postman_body(
    body_val: Option<&Value>,
    headers: &mut Vec<HeaderItem>,
    secrets: &SecretCollector,
) -> (Option<String>, Option<String>) {
    let Some(b) = body_val else {
        return (None, None);
    };
    let mode = b.get("mode").and_then(Value::as_str).unwrap_or("");
    let has_ct = headers
        .iter()
        .any(|h| h.name.eq_ignore_ascii_case("content-type"));

    match mode {
        "raw" => {
            let lang = b
                .get("options")
                .and_then(|o| o.get("raw"))
                .and_then(|r| r.get("language"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let mapped = match lang {
                "json" => {
                    if !has_ct {
                        headers.push(HeaderItem {
                            name: "Content-Type".to_owned(),
                            value: "application/json".to_owned(),
                            enabled: true,
                        });
                    }
                    "json"
                }
                "xml" => {
                    if !has_ct {
                        headers.push(HeaderItem {
                            name: "Content-Type".to_owned(),
                            value: "application/xml".to_owned(),
                            enabled: true,
                        });
                    }
                    "xml"
                }
                _ => "raw",
            };
            let raw = b
                .get("raw")
                .and_then(Value::as_str)
                .map(|s| translate_template_syntax(s, &secrets.secret_var_names));
            (Some(mapped.to_owned()), raw)
        }
        "urlencoded" => {
            if !has_ct {
                headers.push(HeaderItem {
                    name: "Content-Type".to_owned(),
                    value: "application/x-www-form-urlencoded".to_owned(),
                    enabled: true,
                });
            }
            let encoded = b
                .get("urlencoded")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter(|p| !p.get("disabled").and_then(Value::as_bool).unwrap_or(false))
                        .filter_map(|p| {
                            let k = p.get("key").and_then(Value::as_str)?;
                            let v = translate_template_syntax(
                                p.get("value").and_then(Value::as_str).unwrap_or(""),
                                &secrets.secret_var_names,
                            );
                            Some(format!("{k}={v}"))
                        })
                        .collect::<Vec<_>>()
                        .join("&")
                })
                .filter(|s| !s.is_empty());
            (Some("form".to_owned()), encoded)
        }
        "formdata" => {
            let encoded = b
                .get("formdata")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter(|p| !p.get("disabled").and_then(Value::as_bool).unwrap_or(false))
                        .filter_map(|p| {
                            let k = p.get("key").and_then(Value::as_str)?;
                            let v = translate_template_syntax(
                                p.get("value")
                                    .or_else(|| p.get("src"))
                                    .and_then(Value::as_str)
                                    .unwrap_or(""),
                                &secrets.secret_var_names,
                            );
                            Some(format!("{k}={v}"))
                        })
                        .collect::<Vec<_>>()
                        .join("&")
                })
                .filter(|s| !s.is_empty());
            (Some("multipart".to_owned()), encoded)
        }
        "file" => (Some("binary".to_owned()), None),
        _ => (
            None,
            b.get("raw")
                .and_then(Value::as_str)
                .map(|s| translate_template_syntax(s, &secrets.secret_var_names)),
        ),
    }
}

fn postman_kv_lookup<'a>(arr: &'a [Value], key: &str) -> Option<&'a str> {
    arr.iter().find_map(|entry| {
        if entry.get("key").and_then(Value::as_str) == Some(key) {
            entry.get("value").and_then(Value::as_str)
        } else {
            None
        }
    })
}

#[allow(clippy::too_many_lines)]
fn apply_postman_auth(
    auth_val: Option<&Value>,
    req_name: &str,
    url: &mut String,
    headers: &mut Vec<HeaderItem>,
    secrets: &mut SecretCollector,
    warnings: &mut Vec<String>,
) -> Option<String> {
    let auth = auth_val?.as_object()?;
    let auth_type = auth.get("type").and_then(Value::as_str).unwrap_or("");
    if auth_type.is_empty() || auth_type == "noauth" {
        return None;
    }
    let has_auth_header = headers
        .iter()
        .any(|h| h.name.eq_ignore_ascii_case("authorization"));

    match auth_type {
        "bearer" => {
            let raw_tok = auth
                .get("bearer")
                .and_then(Value::as_array)
                .and_then(|arr| postman_kv_lookup(arr, "token"))
                .unwrap_or("");
            let tok = translate_template_syntax(raw_tok, &secrets.secret_var_names);
            let final_tok = if is_already_placeholder(&tok) {
                tok
            } else {
                let key = secrets.record(
                    &format!("{req_name}_BEARER_TOKEN"),
                    format!("auth:bearer:{req_name}"),
                    &tok,
                );
                format!("{{{{ secret.{key} }}}}")
            };
            if !has_auth_header && !final_tok.is_empty() {
                headers.push(HeaderItem {
                    name: "Authorization".to_owned(),
                    value: format!("Bearer {final_tok}"),
                    enabled: true,
                });
            }
            Some("bearer".to_owned())
        }
        "basic" => {
            let arr = auth.get("basic").and_then(Value::as_array);
            let user = translate_template_syntax(
                arr.and_then(|a| postman_kv_lookup(a, "username"))
                    .unwrap_or(""),
                &secrets.secret_var_names,
            );
            let pass_raw = translate_template_syntax(
                arr.and_then(|a| postman_kv_lookup(a, "password"))
                    .unwrap_or(""),
                &secrets.secret_var_names,
            );
            let pass_ref = if is_already_placeholder(&pass_raw) {
                pass_raw
            } else {
                let key = secrets.record(
                    &format!("{req_name}_BASIC_PASSWORD"),
                    format!("auth:basic:{req_name}"),
                    &pass_raw,
                );
                format!("{{{{ secret.{key} }}}}")
            };
            if !has_auth_header && (!user.is_empty() || !pass_ref.is_empty()) {
                headers.push(HeaderItem {
                    name: "Authorization".to_owned(),
                    value: build_basic_auth_template_header(&user, &pass_ref),
                    enabled: true,
                });
            }
            Some("basic".to_owned())
        }
        "apikey" => {
            let arr = auth.get("apikey").and_then(Value::as_array);
            let k_name = arr
                .and_then(|a| postman_kv_lookup(a, "key"))
                .unwrap_or("X-API-Key");
            let k_val = translate_template_syntax(
                arr.and_then(|a| postman_kv_lookup(a, "value"))
                    .unwrap_or(""),
                &secrets.secret_var_names,
            );
            let final_val = if is_already_placeholder(&k_val) {
                k_val
            } else {
                let key = secrets.record(
                    &format!("{req_name}_{k_name}"),
                    format!("auth:apikey:{req_name}"),
                    &k_val,
                );
                format!("{{{{ secret.{key} }}}}")
            };
            let loc = arr
                .and_then(|a| postman_kv_lookup(a, "in"))
                .unwrap_or("header");
            if loc == "query" {
                *url = crate::append_query_string(url, &format!("{k_name}={final_val}"));
            } else if !headers.iter().any(|h| h.name.eq_ignore_ascii_case(k_name)) {
                headers.push(HeaderItem {
                    name: k_name.to_owned(),
                    value: final_val,
                    enabled: true,
                });
            }
            Some("api_key".to_owned())
        }
        "oauth2" | "awsv4" | "digest" | "hawk" => {
            if let Some(arr) = auth.get(auth_type).and_then(Value::as_array) {
                for entry in arr {
                    let k = entry.get("key").and_then(Value::as_str).unwrap_or("");
                    let v = entry.get("value").and_then(Value::as_str).unwrap_or("");
                    if looks_like_secret_key(k) && !is_already_placeholder(v) {
                        let _ = secrets.record(
                            &format!("{req_name}_{auth_type}_{k}"),
                            format!("auth:{auth_type}:{req_name}"),
                            v,
                        );
                    }
                }
            }
            warnings.push(format!(
                "Request `{req_name}` uses Postman `{auth_type}` auth — credentials extracted to secrets."
            ));
            Some(if auth_type == "awsv4" {
                "aws_sigv4".to_owned()
            } else {
                auth_type.to_owned()
            })
        }
        other => Some(other.to_owned()),
    }
}

fn extract_postman_scripts(events_val: Option<&Value>) -> (Option<String>, Option<String>) {
    let Some(events) = events_val.and_then(Value::as_array) else {
        return (None, None);
    };
    let mut pre = Vec::new();
    let mut post = Vec::new();
    for ev in events {
        let listen = ev.get("listen").and_then(Value::as_str).unwrap_or("");
        let exec_lines: Vec<String> = ev
            .get("script")
            .and_then(|s| s.get("exec"))
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(ToOwned::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let joined = exec_lines.join("\n").trim().to_owned();
        if joined.is_empty() {
            continue;
        }
        match listen {
            "prerequest" => pre.push(joined),
            "test" => post.push(joined),
            _ => {}
        }
    }
    (
        if pre.is_empty() {
            None
        } else {
            Some(pre.join("\n"))
        },
        if post.is_empty() {
            None
        } else {
            Some(post.join("\n"))
        },
    )
}

fn flatten_env_object(
    obj: &serde_json::Map<String, Value>,
    prefix: &str,
    env_name: &str,
    out: &mut BTreeMap<String, String>,
    secrets: &mut SecretCollector,
) {
    for (k, v) in obj {
        let full_key = if prefix.is_empty() {
            normalize_var_key(k)
        } else {
            format!("{prefix}_{}", normalize_var_key(k))
        };
        match v {
            Value::Object(nested) => {
                flatten_env_object(nested, &full_key, env_name, out, secrets);
            }
            Value::Null => {}
            other => {
                let text = match other {
                    Value::String(s) => s.clone(),
                    _ => other.to_string(),
                };
                if looks_like_secret_key(&full_key) && !is_already_placeholder(&text) {
                    let sec_key =
                        secrets.record(&full_key, format!("environment:{env_name}"), &text);
                    out.insert(full_key, format!("$secret:{sec_key}"));
                } else {
                    out.insert(full_key, text);
                }
            }
        }
    }
}

fn normalize_env_name(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    if lower == "base environment" || lower.is_empty() {
        return "base".to_owned();
    }
    let slug: String = lower
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "imported".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn is_prod_env_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == "prod" || lower == "production" || lower.contains("prod")
}

/// Builds a single-pass Radome template `Authorization: Basic ...` header using
/// `base64_encode(concat(...))` so nested `{{ env.* }}` and `{{ secret.* }}` references
/// evaluate cleanly at request execution time without double-pass expansion.
fn build_basic_auth_template_header(user: &str, pass: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    push_concat_segments(user, &mut parts);
    parts.push("':'".to_owned());
    push_concat_segments(pass, &mut parts);
    if parts.len() == 1 {
        format!("Basic {{{{ base64_encode({}) }}}}", parts[0])
    } else {
        format!(
            "Basic {{{{ base64_encode(concat({})) }}}}",
            parts.join(", ")
        )
    }
}

fn push_concat_segments(input: &str, out: &mut Vec<String>) {
    let mut rest = input;
    while let Some(start) = rest.find("{{") {
        let prefix = &rest[..start];
        if !prefix.is_empty() {
            out.push(quote_template_literal(prefix));
        }
        let after = &rest[start + 2..];
        if let Some(end) = after.find("}}") {
            let expr = after[..end].trim();
            if !expr.is_empty() {
                out.push(expr.to_owned());
            }
            rest = &after[end + 2..];
        } else {
            out.push(quote_template_literal(&rest[start..]));
            return;
        }
    }
    if !rest.is_empty() {
        out.push(quote_template_literal(rest));
    }
}

fn quote_template_literal(raw: &str) -> String {
    let escaped = raw
        .replace('\\', "\\\\")
        .replace('\'', "\\'")
        .replace('\n', "\\n")
        .replace('\r', "\\r");
    format!("'{escaped}'")
}
