//! Cookie Jar IPC, Workspace Environments CRUD, Collection CRUD, Collection Runner,
//! and safe Request Template Preview.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use radome_core::cookies::StoredCookie;
use radome_core::{
    EnvironmentFile, EnvironmentStack, FOLDER_META_FILENAME, FolderSpec, HeaderItem, HttpSpec,
    ProtocolKind, RequestSpec, SCHEMA_VERSION, TemplateContext, normalize_posix_rel_path,
    read_yaml, resolve_workspace_rel_path, write_yaml_lf,
};
use radome_crypto::SecretString;
use radome_protocols::{HttpExecutionOptions, HttpRequestInput, PayloadStorage};
use radome_script::{
    AssertionRule, ResponseSnapshot, SandboxLimits, ScriptContext, ScriptRequestContext,
    ScriptResponseContext, evaluate_assertions, execute_script,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use ulid::Ulid;
use url::Url;

use crate::migration::slugify_segment;
use crate::{AppCoreState, CollectionNodeDto, CollectionRequestItemDto, request_spec_to_dto};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedPreviewDto {
    pub resolved_url: String,
    pub masked_url: String,
    pub resolved_headers: Vec<(String, String)>,
    pub unresolved_vars: Vec<String>,
    pub is_production: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CookieEntryDto {
    #[serde(default)]
    pub id: String,
    pub domain: String,
    #[serde(default = "default_cookie_path")]
    pub path: String,
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub http_only: bool,
    #[serde(default)]
    pub secure: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
}

fn default_cookie_path() -> String {
    "/".to_owned()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentFileDto {
    pub name: String,
    #[serde(default)]
    pub is_production: bool,
    #[serde(default)]
    pub variables: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveWorkspaceRequestSpecDto {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub protocol: Option<String>,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub sort_order: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionRunCaseDto {
    pub id: String,
    pub name: String,
    pub relative_path: String,
    pub method: String,
    pub url: String,
    pub passed: bool,
    pub status: Option<u16>,
    pub duration_ms: f64,
    pub failures: Vec<String>,
    pub logs: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionRunReportDto {
    pub folder_path: String,
    pub env_name: Option<String>,
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub total_duration_ms: f64,
    pub stopped_early: bool,
    pub cases: Vec<CollectionRunCaseDto>,
}

fn cookie_id(domain: &str, path: &str, name: &str) -> String {
    format!("{domain}|{path}|{name}")
}

fn parse_iso8601_utc(input: &str) -> Option<OffsetDateTime> {
    let trimmed = input.trim().strip_suffix('Z').unwrap_or(input.trim());
    let (date_part, time_part) = trimmed.split_once('T')?;
    let mut d_iter = date_part.split('-');
    let year: i32 = d_iter.next()?.parse().ok()?;
    let month_num: u8 = d_iter.next()?.parse().ok()?;
    let day: u8 = d_iter.next()?.parse().ok()?;
    let month = time::Month::try_from(month_num).ok()?;
    let time_core = time_part.split('.').next().unwrap_or(time_part);
    let mut t_iter = time_core.split(':');
    let hour: u8 = t_iter.next()?.parse().ok()?;
    let min: u8 = t_iter.next()?.parse().ok()?;
    let sec: u8 = t_iter.next()?.parse().ok()?;
    let date = time::Date::from_calendar_date(year, month, day).ok()?;
    let time = time::Time::from_hms(hour, min, sec).ok()?;
    Some(time::PrimitiveDateTime::new(date, time).assume_utc())
}

fn stored_cookie_to_dto(c: &StoredCookie) -> CookieEntryDto {
    CookieEntryDto {
        id: cookie_id(&c.domain, &c.path, &c.name),
        domain: c.domain.clone(),
        path: c.path.clone(),
        name: c.name.clone(),
        value: c.value.as_str().to_owned(),
        http_only: c.http_only,
        secure: c.secure,
        expires_at: c.expires_at.and_then(|dt| dt.format(&Rfc3339).ok()),
    }
}

fn mask_sensitive_url_query(raw_url: &str) -> String {
    let (without_frag, frag) = match raw_url.split_once('#') {
        Some((b, f)) => (b, Some(f)),
        None => (raw_url, None),
    };
    let Some((base, query)) = without_frag.split_once('?') else {
        return raw_url.to_owned();
    };
    let masked_pairs: Vec<String> = query
        .split('&')
        .map(|pair| {
            if let Some((k, v)) = pair.split_once('=')
                && radome_compat::looks_like_secret_key(k)
                && !v.is_empty()
                && !v.contains("••••")
            {
                format!("{k}=••••")
            } else {
                pair.to_owned()
            }
        })
        .collect();
    let mut out = format!("{base}?{}", masked_pairs.join("&"));
    if let Some(f) = frag {
        out.push('#');
        out.push_str(f);
    }
    out
}

impl AppCoreState {
    pub(crate) fn build_environment_stack(
        &self,
        env_name: Option<&str>,
        env_overrides: Option<&BTreeMap<String, String>>,
    ) -> Result<(EnvironmentStack, bool), String> {
        let mut stack = EnvironmentStack::default();
        let mut is_production = false;

        let root_opt = {
            let guard = self
                .workspace_root
                .read()
                .map_err(|_| "failed to acquire workspace lock".to_owned())?;
            guard.clone()
        };

        let policy_prod_names: Vec<String> = self.get_team_policy().map_or_else(
            |_| vec!["production".to_owned(), "prod".to_owned()],
            |p| p.production_env_names,
        );

        if let Some(root) = root_opt {
            let envs_dir = root.join("environments");
            let base_path = envs_dir.join("base.yaml");
            if base_path.is_file()
                && let Ok(base_file) = read_yaml::<EnvironmentFile>(&base_path)
            {
                stack.workspace_base = base_file.variables;
            }
            if let Some(name) = env_name.map(str::trim).filter(|s| !s.is_empty()) {
                if policy_prod_names
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(name))
                {
                    is_production = true;
                }
                if !name.eq_ignore_ascii_case("base")
                    && let Ok(safe) = normalize_posix_rel_path(Path::new(name))
                    && !safe.contains('/')
                {
                    let candidate = envs_dir.join(format!("{safe}.yaml"));
                    if candidate.is_file()
                        && let Ok(sub_file) = read_yaml::<EnvironmentFile>(&candidate)
                    {
                        if sub_file.is_production {
                            is_production = true;
                        }
                        stack.sub_environment = sub_file.variables;
                    }
                }
            }
        } else if let Some(name) = env_name.map(str::trim).filter(|s| !s.is_empty())
            && policy_prod_names
                .iter()
                .any(|p| p.eq_ignore_ascii_case(name))
        {
            is_production = true;
        }

        if let Some(overrides) = env_overrides {
            for (k, v) in overrides {
                stack.runtime_ephemeral.insert(k.clone(), v.clone());
            }
        }

        Ok((stack, is_production))
    }

    pub(crate) fn build_template_context(
        &self,
        env_name: Option<&str>,
        env_overrides: Option<&BTreeMap<String, String>>,
    ) -> Result<(TemplateContext, bool), String> {
        let (stack, is_production) = self.build_environment_stack(env_name, env_overrides)?;
        let secrets: BTreeMap<String, SecretString> = self.known_secrets()?.into_iter().collect();
        let chains: BTreeMap<String, serde_json::Value> = {
            let guard = self
                .chain_responses
                .read()
                .map_err(|_| "failed to acquire chain store read lock".to_owned())?;
            guard.clone()
        };

        let mut ctx = TemplateContext::new().with_env(stack).with_secrets(secrets);
        for (req_id, json_val) in chains {
            ctx = ctx.with_chain_response(req_id, json_val);
        }
        Ok((ctx, is_production))
    }

    pub(crate) fn expand_template_str(
        &self,
        ctx: &TemplateContext,
        input: &str,
    ) -> Result<String, String> {
        if !input.contains("{{") {
            return Ok(input.to_owned());
        }
        let rendered = ctx
            .render_with_secret_lookup(input, |key| Ok(self.lookup_secret_opt(key)))
            .map_err(|err| err.to_string())?;
        Ok(rendered.as_str().to_owned())
    }

    pub(crate) fn expand_template_secret(
        &self,
        ctx: &TemplateContext,
        input: &str,
    ) -> Result<SecretString, String> {
        if !input.contains("{{") {
            return Ok(SecretString::new(input.to_owned()));
        }
        ctx.render_with_secret_lookup(input, |key| Ok(self.lookup_secret_opt(key)))
            .map_err(|err| err.to_string())
    }

    pub fn resolve_request_preview(
        &self,
        url: &str,
        headers: &[(String, String)],
        env_name: Option<&str>,
        env_overrides: Option<&BTreeMap<String, String>>,
    ) -> Result<ResolvedPreviewDto, String> {
        let (ctx, is_production) = self.build_template_context(env_name, env_overrides)?;
        let url_preview = ctx.render_preview_masked(url);
        let mut unresolved = url_preview.unresolved_vars;
        let mut resolved_headers = Vec::with_capacity(headers.len());

        for (k, v) in headers {
            let kp = ctx.render_preview_masked(k);
            let vp = ctx.render_preview_masked(v);
            for item in kp.unresolved_vars.into_iter().chain(vp.unresolved_vars) {
                if !unresolved.contains(&item) {
                    unresolved.push(item);
                }
            }
            let safe_val = if radome_compat::looks_like_secret_key(&kp.masked)
                && !vp.masked.is_empty()
                && !vp.masked.contains("••••")
            {
                "••••".to_owned()
            } else {
                vp.masked
            };
            resolved_headers.push((kp.masked, safe_val));
        }

        let masked_url = mask_sensitive_url_query(&url_preview.masked);

        Ok(ResolvedPreviewDto {
            resolved_url: url_preview.resolved,
            masked_url,
            resolved_headers,
            unresolved_vars: unresolved,
            is_production,
        })
    }

    // -----------------------------------------------------------------------
    // Cookie Jar IPC
    // -----------------------------------------------------------------------

    pub fn list_cookies(&self) -> Result<Vec<CookieEntryDto>, String> {
        let guard = self
            .cookie_jar
            .read()
            .map_err(|_| "failed to acquire cookie jar read lock".to_owned())?;
        Ok(guard.cookies().iter().map(stored_cookie_to_dto).collect())
    }

    pub fn upsert_cookie(&self, mut cookie: CookieEntryDto) -> Result<CookieEntryDto, String> {
        let name = cookie.name.trim().to_owned();
        let domain = cookie
            .domain
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase();
        if name.is_empty() || domain.is_empty() {
            return Err("cookie name and domain must not be empty".to_owned());
        }
        let path = if cookie.path.trim().starts_with('/') {
            cookie.path.trim().to_owned()
        } else {
            format!("/{}", cookie.path.trim())
        };
        let expires_at = cookie
            .expires_at
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|s| {
                radome_core::cookies::parse_http_date(s).or_else(|| parse_iso8601_utc(s))
            });

        let stored = StoredCookie {
            name: name.clone(),
            value: SecretString::new(cookie.value.clone()),
            domain: domain.clone(),
            host_only: true,
            path: path.clone(),
            secure: cookie.secure,
            http_only: cookie.http_only,
            expires_at,
        };
        {
            let mut guard = self
                .cookie_jar
                .write()
                .map_err(|_| "failed to acquire cookie jar write lock".to_owned())?;
            guard.upsert_cookie(stored);
        }
        cookie.id = cookie_id(&domain, &path, &name);
        cookie.domain = domain;
        cookie.path = path;
        cookie.name = name;
        Ok(cookie)
    }

    pub fn delete_cookie(&self, domain: &str, path: &str, name: &str) -> Result<(), String> {
        let mut guard = self
            .cookie_jar
            .write()
            .map_err(|_| "failed to acquire cookie jar write lock".to_owned())?;
        let _ = guard.remove_cookie(domain, path, name);
        Ok(())
    }

    pub fn clear_cookies(&self) -> Result<(), String> {
        let mut guard = self
            .cookie_jar
            .write()
            .map_err(|_| "failed to acquire cookie jar write lock".to_owned())?;
        guard.clear();
        Ok(())
    }

    pub(crate) fn apply_cookies_to_request(
        &self,
        url_str: &str,
        headers: &mut Vec<(String, String)>,
    ) {
        let Ok(parsed) = Url::parse(url_str) else {
            return;
        };
        let Some(host) = parsed.host_str() else {
            return;
        };
        let is_https = parsed.scheme().eq_ignore_ascii_case("https");
        let path = parsed.path();
        let Ok(guard) = self.cookie_jar.read() else {
            return;
        };
        let Some(cookie_val) =
            guard.cookie_header_for(is_https, host, path, OffsetDateTime::now_utc())
        else {
            return;
        };
        if let Some((_, existing)) = headers
            .iter_mut()
            .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
        {
            if existing.trim().is_empty() {
                cookie_val.as_str().clone_into(existing);
            } else {
                existing.push_str("; ");
                existing.push_str(cookie_val.as_str());
            }
        } else {
            headers.push(("Cookie".to_owned(), cookie_val.as_str().to_owned()));
        }
    }

    pub(crate) fn capture_response_cookies(
        &self,
        final_url: &str,
        response_headers: &[(String, String)],
    ) {
        let Ok(parsed) = Url::parse(final_url) else {
            return;
        };
        let Some(host) = parsed.host_str() else {
            return;
        };
        let path = parsed.path();
        let now = OffsetDateTime::now_utc();
        let Ok(mut guard) = self.cookie_jar.write() else {
            return;
        };
        for (k, v) in response_headers {
            if k.eq_ignore_ascii_case("set-cookie") {
                guard.store_set_cookie(host, path, v, now);
            }
        }
    }

    // -----------------------------------------------------------------------
    // Environments CRUD
    // -----------------------------------------------------------------------

    pub fn list_environments(&self) -> Result<Vec<EnvironmentFileDto>, String> {
        let root_opt = {
            let guard = self
                .workspace_root
                .read()
                .map_err(|_| "failed to acquire workspace lock".to_owned())?;
            guard.clone()
        };
        let Some(root) = root_opt else {
            return Ok(Vec::new());
        };
        let envs_dir = root.join("environments");
        if !envs_dir.is_dir() {
            return Ok(Vec::new());
        }
        let policy_prod_names: Vec<String> = self.get_team_policy().map_or_else(
            |_| vec!["production".to_owned(), "prod".to_owned()],
            |p| p.production_env_names,
        );

        let mut envs = Vec::new();
        for entry in fs::read_dir(&envs_dir).map_err(|err| err.to_string())? {
            let entry = entry.map_err(|err| err.to_string())?;
            let path = entry.path();
            if !entry.file_type().is_ok_and(|ft| ft.is_file()) {
                continue;
            }
            if !path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("yaml") || e.eq_ignore_ascii_case("yml"))
            {
                continue;
            }
            if let Ok(file) = read_yaml::<EnvironmentFile>(&path) {
                let is_prod = file.is_production
                    || policy_prod_names
                        .iter()
                        .any(|p| p.eq_ignore_ascii_case(&file.name));
                envs.push(EnvironmentFileDto {
                    name: file.name,
                    is_production: is_prod,
                    variables: file.variables,
                });
            }
        }
        envs.sort_by(|a, b| {
            let a_base = a.name.eq_ignore_ascii_case("base");
            let b_base = b.name.eq_ignore_ascii_case("base");
            b_base.cmp(&a_base).then_with(|| a.name.cmp(&b.name))
        });
        Ok(envs)
    }

    pub fn save_environment(&self, env: EnvironmentFileDto) -> Result<EnvironmentFileDto, String> {
        let root = self.require_workspace_root()?;
        let clean_name = validate_env_name(&env.name)?;
        let file = EnvironmentFile {
            schema_version: SCHEMA_VERSION,
            name: clean_name.clone(),
            is_production: env.is_production,
            variables: env.variables.clone(),
        };
        let target = resolve_workspace_rel_path(&root, &format!("environments/{clean_name}.yaml"))
            .map_err(|err| err.to_string())?;
        write_yaml_lf(&target, &file).map_err(|err| err.to_string())?;
        Ok(EnvironmentFileDto {
            name: clean_name,
            is_production: env.is_production,
            variables: env.variables,
        })
    }

    pub fn delete_environment(&self, name: &str) -> Result<(), String> {
        let root = self.require_workspace_root()?;
        let clean_name = validate_env_name(name)?;
        if clean_name.eq_ignore_ascii_case("base") {
            return Err("cannot delete the `base` environment".to_owned());
        }
        let target = resolve_workspace_rel_path(&root, &format!("environments/{clean_name}.yaml"))
            .map_err(|err| err.to_string())?;
        if target.is_file() {
            fs::remove_file(&target).map_err(|err| err.to_string())?;
        }
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Collection CRUD
    // -----------------------------------------------------------------------

    pub fn save_workspace_request(
        &self,
        relative_path: &str,
        spec_dto: SaveWorkspaceRequestSpecDto,
    ) -> Result<CollectionNodeDto, String> {
        let root = self.require_workspace_root()?;
        let rel_posix = normalize_collection_rel_path(relative_path, Some(&spec_dto.name), true)?;
        let target =
            resolve_workspace_rel_path(&root, &rel_posix).map_err(|err| err.to_string())?;

        let protocol = match spec_dto
            .protocol
            .as_deref()
            .unwrap_or("http")
            .to_ascii_lowercase()
            .as_str()
        {
            "graphql" => ProtocolKind::Graphql,
            "grpc" => ProtocolKind::Grpc,
            "websocket" => ProtocolKind::Websocket,
            "sse" => ProtocolKind::Sse,
            "mcp" => ProtocolKind::Mcp,
            _ => ProtocolKind::Http,
        };

        let spec = RequestSpec {
            schema_version: SCHEMA_VERSION,
            id: spec_dto
                .id
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("req_{}", Ulid::new())),
            name: if spec_dto.name.trim().is_empty() {
                "Untitled Request".to_owned()
            } else {
                spec_dto.name.trim().to_owned()
            },
            protocol,
            sort_order: spec_dto.sort_order.unwrap_or(0),
            tags: spec_dto.tags,
            http: Some(HttpSpec {
                method: spec_dto
                    .method
                    .unwrap_or_else(|| "GET".to_owned())
                    .to_ascii_uppercase(),
                url: spec_dto.url.unwrap_or_default(),
                headers: spec_dto
                    .headers
                    .into_iter()
                    .map(|(name, value)| HeaderItem {
                        name,
                        value,
                        enabled: true,
                    })
                    .collect(),
                body: spec_dto.body,
            }),
        };

        write_yaml_lf(&target, &spec).map_err(|err| err.to_string())?;
        let mut item: CollectionRequestItemDto = request_spec_to_dto(spec);
        item.relative_path = Some(rel_posix);
        Ok(CollectionNodeDto::Request(item))
    }

    pub fn delete_workspace_request(&self, relative_path: &str) -> Result<(), String> {
        let root = self.require_workspace_root()?;
        let rel_posix = normalize_collection_rel_path(relative_path, None, false)?;
        if rel_posix == "collections" {
            return Err("cannot delete collections root directory".to_owned());
        }
        let target =
            resolve_workspace_rel_path(&root, &rel_posix).map_err(|err| err.to_string())?;
        if target.is_file() {
            fs::remove_file(&target).map_err(|err| err.to_string())?;
        } else if target.is_dir() {
            fs::remove_dir_all(&target).map_err(|err| err.to_string())?;
        }
        Ok(())
    }

    pub fn create_workspace_folder(
        &self,
        relative_path: &str,
        name: &str,
    ) -> Result<CollectionNodeDto, String> {
        let root = self.require_workspace_root()?;
        let display_name = name.trim();
        if display_name.is_empty() {
            return Err("folder name must not be empty".to_owned());
        }
        let slug = slugify_segment(display_name);
        let combined = if relative_path.trim().is_empty() {
            format!("collections/{slug}")
        } else {
            let parent_rel = normalize_collection_rel_path(relative_path, None, false)?;
            format!("{parent_rel}/{slug}")
        };
        let target_dir =
            resolve_workspace_rel_path(&root, &combined).map_err(|err| err.to_string())?;
        fs::create_dir_all(&target_dir).map_err(|err| err.to_string())?;

        let folder_spec = FolderSpec {
            schema_version: SCHEMA_VERSION,
            name: display_name.to_owned(),
            sort_order: 0,
            headers: Vec::new(),
            auth: None,
            variables: BTreeMap::new(),
        };
        write_yaml_lf(&target_dir.join(FOLDER_META_FILENAME), &folder_spec)
            .map_err(|err| err.to_string())?;

        Ok(CollectionNodeDto::Folder {
            id: format!("folder_{}", combined.replace('/', "_")),
            kind: "folder".to_owned(),
            name: display_name.to_owned(),
            relative_path: Some(combined),
            children: Vec::new(),
        })
    }

    // -----------------------------------------------------------------------
    // Collection Runner IPC
    // -----------------------------------------------------------------------

    #[allow(clippy::too_many_lines)]
    pub async fn run_collection(
        &self,
        folder_path: Option<String>,
        env_name: Option<String>,
        stop_on_error: bool,
    ) -> Result<CollectionRunReportDto, String> {
        let root = self.require_workspace_root()?;
        let clean_folder = match folder_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(rel) => normalize_collection_rel_path(rel, None, false)?,
            None => "collections".to_owned(),
        };
        let search_dir =
            resolve_workspace_rel_path(&root, &clean_folder).map_err(|err| err.to_string())?;
        if !search_dir.is_dir() {
            return Err(format!("collection folder not found: `{clean_folder}`"));
        }

        let mut req_files = Vec::new();
        collect_req_yaml_files(&search_dir, &mut req_files)?;
        req_files.sort();

        let (mut env_stack, _) = self.build_environment_stack(env_name.as_deref(), None)?;
        let secrets_map: BTreeMap<String, SecretString> =
            self.known_secrets()?.into_iter().collect();
        let mut chain_map: BTreeMap<String, serde_json::Value> = {
            let guard = self
                .chain_responses
                .read()
                .map_err(|_| "failed to acquire chain store read lock".to_owned())?;
            guard.clone()
        };

        let mut cases = Vec::with_capacity(req_files.len());
        let mut total_duration_ms = 0.0f64;
        let mut stopped_early = false;

        for file_path in req_files {
            let rel_posix = file_path
                .strip_prefix(&root)
                .ok()
                .and_then(|r| normalize_posix_rel_path(r).ok())
                .unwrap_or_else(|| file_path.display().to_string());

            let raw_val: serde_json::Value = match read_yaml(&file_path) {
                Ok(v) => v,
                Err(err) => {
                    cases.push(CollectionRunCaseDto {
                        id: format!("err_{}", Ulid::new()),
                        name: rel_posix.clone(),
                        relative_path: rel_posix,
                        method: "GET".to_owned(),
                        url: String::new(),
                        passed: false,
                        status: None,
                        duration_ms: 0.0,
                        failures: vec![format!("failed to read YAML: {err}")],
                        logs: Vec::new(),
                    });
                    if stop_on_error {
                        stopped_early = true;
                        break;
                    }
                    continue;
                }
            };

            let spec: RequestSpec = match serde_json::from_value(raw_val.clone()) {
                Ok(s) => s,
                Err(err) => {
                    cases.push(CollectionRunCaseDto {
                        id: format!("err_{}", Ulid::new()),
                        name: rel_posix.clone(),
                        relative_path: rel_posix,
                        method: "GET".to_owned(),
                        url: String::new(),
                        passed: false,
                        status: None,
                        duration_ms: 0.0,
                        failures: vec![format!("invalid request spec: {err}")],
                        logs: Vec::new(),
                    });
                    if stop_on_error {
                        stopped_early = true;
                        break;
                    }
                    continue;
                }
            };
            let Some(http) = &spec.http else {
                continue;
            };

            let assertions: Vec<AssertionRule> = raw_val
                .get("assertions")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let pre_script = raw_val
                .get("pre_script")
                .and_then(serde_json::Value::as_str)
                .map(ToOwned::to_owned);
            let post_script = raw_val
                .get("post_script")
                .or_else(|| raw_val.get("script"))
                .and_then(serde_json::Value::as_str)
                .map(ToOwned::to_owned);

            let mut failures = Vec::new();
            let mut logs = Vec::new();

            // Run optional pre_script.
            if let Some(code) = &pre_script {
                let sctx = ScriptContext {
                    request: ScriptRequestContext {
                        method: http.method.clone(),
                        url: http.url.clone(),
                        headers: http
                            .headers
                            .iter()
                            .filter(|h| h.enabled)
                            .map(|h| (h.name.clone(), h.value.clone()))
                            .collect(),
                        body: http.body.clone(),
                    },
                    response: None,
                    env: env_stack.resolve_all(),
                };
                let code_owned = code.clone();
                match tokio::task::spawn_blocking(move || {
                    execute_script(&code_owned, &sctx, SandboxLimits::default())
                })
                .await
                {
                    Ok(Ok(out)) => {
                        logs.extend(out.logs);
                        for (k, v) in out.env_updates {
                            env_stack.runtime_ephemeral.insert(k, v);
                        }
                        for k in out.env_unset {
                            env_stack.runtime_ephemeral.remove(&k);
                        }
                    }
                    Ok(Err(err)) => failures.push(format!("pre-script error: {err}")),
                    Err(err) => failures.push(format!("pre-script join error: {err}")),
                }
            }

            let mut tctx = TemplateContext::new()
                .with_env(env_stack.clone())
                .with_secrets(secrets_map.clone());
            for (k, v) in &chain_map {
                tctx = tctx.with_chain_response(k.clone(), v.clone());
            }

            let expanded_url = match self.expand_template_str(&tctx, &http.url) {
                Ok(u) => u,
                Err(err) => {
                    failures.push(format!("template URL error: {err}"));
                    cases.push(CollectionRunCaseDto {
                        id: spec.id,
                        name: spec.name,
                        relative_path: rel_posix,
                        method: http.method.clone(),
                        url: http.url.clone(),
                        passed: false,
                        status: None,
                        duration_ms: 0.0,
                        failures,
                        logs,
                    });
                    if stop_on_error {
                        stopped_early = true;
                        break;
                    }
                    continue;
                }
            };

            let mut expanded_headers = Vec::new();
            for h in http.headers.iter().filter(|h| h.enabled) {
                match (
                    self.expand_template_str(&tctx, &h.name),
                    self.expand_template_str(&tctx, &h.value),
                ) {
                    (Ok(k), Ok(v)) => expanded_headers.push((k, v)),
                    (Err(err), _) | (_, Err(err)) => {
                        failures.push(format!("template header error: {err}"));
                        break;
                    }
                }
            }
            let expanded_body = match &http.body {
                Some(raw_b) => match self.expand_template_str(&tctx, raw_b) {
                    Ok(b) => Some(b),
                    Err(err) => {
                        failures.push(format!("template body error: {err}"));
                        None
                    }
                },
                None => None,
            };

            if !failures.is_empty() {
                cases.push(CollectionRunCaseDto {
                    id: spec.id,
                    name: spec.name,
                    relative_path: rel_posix,
                    method: http.method.clone(),
                    url: expanded_url,
                    passed: false,
                    status: None,
                    duration_ms: 0.0,
                    failures,
                    logs,
                });
                if stop_on_error {
                    stopped_early = true;
                    break;
                }
                continue;
            }

            self.apply_cookies_to_request(&expanded_url, &mut expanded_headers);

            let input = HttpRequestInput {
                method: http.method.clone(),
                url: expanded_url.clone(),
                headers: expanded_headers.clone(),
                body: expanded_body.as_ref().map(|b| b.as_bytes().to_vec()),
                max_redirects: radome_protocols::DEFAULT_MAX_REDIRECTS,
            };
            let options = HttpExecutionOptions {
                body: None,
                tls_configs: Vec::new(),
                proxy: None,
                measure_connection_timing: false,
            };

            match self.http_engine.execute_detailed(&input, &options).await {
                Ok(detailed) => {
                    let res = detailed.result;
                    let duration_ms = res.timing.total_ms;
                    total_duration_ms += duration_ms;
                    self.capture_response_cookies(&res.final_url, &res.headers);

                    let body_text = match &res.payload {
                        PayloadStorage::Inline { bytes } => {
                            String::from_utf8_lossy(bytes).into_owned()
                        }
                        PayloadStorage::SpilledFile { path, .. } => {
                            let bytes = fs::read(path).unwrap_or_default();
                            let _ = fs::remove_file(path);
                            String::from_utf8_lossy(&bytes).into_owned()
                        }
                    };

                    if let Ok(json_val) = serde_json::from_str::<serde_json::Value>(&body_text) {
                        chain_map.insert(spec.id.clone(), json_val.clone());
                        chain_map.insert("last".to_owned(), json_val);
                    }

                    let has_checks = !assertions.is_empty() || post_script.is_some();
                    if !assertions.is_empty() {
                        let snap = ResponseSnapshot {
                            status: res.status,
                            duration_ms,
                            headers: &res.headers,
                            body_text: &body_text,
                        };
                        for outcome in evaluate_assertions(&snap, &assertions) {
                            if !outcome.passed {
                                failures.push(format!("assertion failed: {}", outcome.message));
                            }
                        }
                    }

                    if let Some(code) = &post_script {
                        let sctx = ScriptContext {
                            request: ScriptRequestContext {
                                method: http.method.clone(),
                                url: expanded_url.clone(),
                                headers: expanded_headers,
                                body: expanded_body,
                            },
                            response: Some(ScriptResponseContext {
                                status: res.status,
                                duration_ms,
                                headers: res.headers.clone(),
                                body_text,
                            }),
                            env: env_stack.resolve_all(),
                        };
                        let code_owned = code.clone();
                        match tokio::task::spawn_blocking(move || {
                            execute_script(&code_owned, &sctx, SandboxLimits::default())
                        })
                        .await
                        {
                            Ok(Ok(out)) => {
                                logs.extend(out.logs);
                                for (k, v) in out.env_updates {
                                    env_stack.runtime_ephemeral.insert(k, v);
                                }
                                for k in out.env_unset {
                                    env_stack.runtime_ephemeral.remove(&k);
                                }
                                for t in out.tests {
                                    if !t.passed {
                                        failures.push(format!(
                                            "script test `{}` failed: {}",
                                            t.name,
                                            t.error.unwrap_or_else(|| "failed".to_owned())
                                        ));
                                    }
                                }
                            }
                            Ok(Err(err)) => failures.push(format!("post-script error: {err}")),
                            Err(err) => failures.push(format!("post-script join error: {err}")),
                        }
                    }

                    if !has_checks && res.status >= 400 {
                        failures.push(format!("HTTP {}", res.status));
                    }

                    let passed = failures.is_empty();
                    cases.push(CollectionRunCaseDto {
                        id: spec.id,
                        name: spec.name,
                        relative_path: rel_posix,
                        method: http.method.clone(),
                        url: expanded_url,
                        passed,
                        status: Some(res.status),
                        duration_ms,
                        failures,
                        logs,
                    });
                    if !passed && stop_on_error {
                        stopped_early = true;
                        break;
                    }
                }
                Err(err) => {
                    failures.push(err.to_string());
                    cases.push(CollectionRunCaseDto {
                        id: spec.id,
                        name: spec.name,
                        relative_path: rel_posix,
                        method: http.method.clone(),
                        url: expanded_url,
                        passed: false,
                        status: None,
                        duration_ms: 0.0,
                        failures,
                        logs,
                    });
                    if stop_on_error {
                        stopped_early = true;
                        break;
                    }
                }
            }
        }

        let passed = cases.iter().filter(|c| c.passed).count();
        let failed = cases.len() - passed;

        Ok(CollectionRunReportDto {
            folder_path: clean_folder,
            env_name,
            total: cases.len(),
            passed,
            failed,
            total_duration_ms,
            stopped_early,
            cases,
        })
    }
}

fn validate_env_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err("environment name must be 1..64 characters".to_owned());
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(
            "environment name may only contain ASCII letters, digits, `-`, and `_`".to_owned(),
        );
    }
    Ok(trimmed.to_owned())
}

fn normalize_collection_rel_path(
    raw: &str,
    fallback_name: Option<&str>,
    require_req_ext: bool,
) -> Result<String, String> {
    let trimmed = raw.trim();
    let candidate = if trimmed.is_empty() {
        let slug = slugify_segment(fallback_name.unwrap_or("request"));
        format!("collections/{slug}.req.yaml")
    } else {
        let norm = normalize_posix_rel_path(Path::new(trimmed)).map_err(|err| err.to_string())?;
        if norm == "collections" || norm.starts_with("collections/") {
            norm
        } else {
            format!("collections/{norm}")
        }
    };
    if require_req_ext && !candidate.ends_with(".req.yaml") {
        Ok(format!("{candidate}.req.yaml"))
    } else {
        Ok(candidate)
    }
}

fn collect_req_yaml_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|err| err.to_string())? {
        let entry = entry.map_err(|err| err.to_string())?;
        let ft = entry.file_type().map_err(|err| err.to_string())?;
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            collect_req_yaml_files(&path, out)?;
        } else if ft.is_file()
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".req.yaml"))
        {
            out.push(path);
        }
    }
    Ok(())
}
