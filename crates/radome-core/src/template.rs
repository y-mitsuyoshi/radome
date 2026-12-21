//! Full M2 template and chain expression resolver.
//!
//! Supports single-pass (non-recursive) resolution of:
//! - `{{ env.KEY }}`
//! - `{{ secret.KEY }}` (resolved from secret map or closure returning `SecretString`)
//! - `{{ chain('req_id', '$.json.path') }}`
//! - Built-in functions:
//!   * `{{ uuidv4() }}`
//!   * `{{ uuidv7() }}`
//!   * `{{ now('iso8601') }}` (or `{{ now() }}` / `{{ now('rfc3339') }}`)
//!   * `{{ timestamp() }}` (or `{{ timestamp('ms') }}`)
//!   * `{{ random_int(min, max) }}`
//!   * `{{ base64_encode('...') }}`
//!   * `{{ hmac_sha256('key', 'msg') }}`

use std::collections::BTreeMap;
use std::fmt::Write as _;

use radome_crypto::{SecretString, base64_encode, fill_random_bytes, hmac_sha256_hex};
use time::OffsetDateTime;

use crate::chain::extract_json_path;
use crate::{CoreError, EnvironmentStack, RequestSpec};

/// Maximum nested function/expression depth allowed during template evaluation.
pub const MAX_TEMPLATE_DEPTH: usize = 32;

type SecretLookupFn = Box<dyn Fn(&str) -> Result<Option<SecretString>, CoreError> + Send + Sync>;

/// Non-secret preview of a template string.
///
/// Secret expressions (`{{ secret.* }}` and `$secret:*` environment values) are NEVER
/// expanded to plaintext in `resolved` or `masked`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplatePreview {
    pub resolved: String,
    pub masked: String,
    pub unresolved_vars: Vec<String>,
}

/// Execution context for full Radome template expansion.
///
/// Custom `Debug` omits all secret values so secrets never leak in diagnostics.
#[derive(Default)]
pub struct TemplateContext {
    env: EnvironmentStack,
    secrets: BTreeMap<String, SecretString>,
    secret_lookup: Option<SecretLookupFn>,
    chain_responses: BTreeMap<String, serde_json::Value>,
    clock_override: Option<OffsetDateTime>,
}

impl std::fmt::Debug for TemplateContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let secret_keys: Vec<&str> = self.secrets.keys().map(String::as_str).collect();
        f.debug_struct("TemplateContext")
            .field("env", &self.env)
            .field("secret_keys", &secret_keys)
            .field("has_secret_lookup", &self.secret_lookup.is_some())
            .field("chain_response_count", &self.chain_responses.len())
            .field("clock_override", &self.clock_override)
            .finish()
    }
}

impl TemplateContext {
    /// Creates an empty template context.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the 5-layer environment stack used for `{{ env.* }}` lookups.
    #[must_use]
    pub fn with_env(mut self, env: EnvironmentStack) -> Self {
        self.env = env;
        self
    }

    /// Inserts a named secret into the context's in-memory secret map.
    #[must_use]
    pub fn with_secret(mut self, key: impl Into<String>, value: SecretString) -> Self {
        self.secrets.insert(key.into(), value);
        self
    }

    /// Extends the context with a map of secrets.
    #[must_use]
    pub fn with_secrets(mut self, secrets: BTreeMap<String, SecretString>) -> Self {
        self.secrets.extend(secrets);
        self
    }

    /// Registers a dynamic secret lookup callback returning `SecretString`.
    #[must_use]
    pub fn with_secret_lookup<F>(mut self, lookup: F) -> Self
    where
        F: Fn(&str) -> Result<Option<SecretString>, CoreError> + Send + Sync + 'static,
    {
        self.secret_lookup = Some(Box::new(lookup));
        self
    }

    /// Registers a prior request's parsed JSON response for `{{ chain('req_id', '$.path') }}`.
    #[must_use]
    pub fn with_chain_response(
        mut self,
        request_id: impl Into<String>,
        response_json: serde_json::Value,
    ) -> Self {
        self.chain_responses
            .insert(request_id.into(), response_json);
        self
    }

    /// Overrides the UTC wall clock (useful for deterministic tests).
    #[must_use]
    pub fn with_clock(mut self, now: OffsetDateTime) -> Self {
        self.clock_override = Some(now);
        self
    }

    /// Resolves all template expressions in `input`, returning a zeroized `SecretString`.
    pub fn render(&self, input: &str) -> Result<SecretString, CoreError> {
        let env_map = self.env.resolve_all();
        let mut no_lookup = |_: &str| Ok(None);
        self.render_inner(input, &env_map, &mut no_lookup)
    }

    /// Resolves all template expressions using an ad-hoc secret lookup closure
    /// (checked if the key is not already present in the context's secret map).
    pub fn render_with_secret_lookup<F>(
        &self,
        input: &str,
        mut lookup: F,
    ) -> Result<SecretString, CoreError>
    where
        F: FnMut(&str) -> Result<Option<SecretString>, CoreError>,
    {
        let env_map = self.env.resolve_all();
        self.render_inner(input, &env_map, &mut lookup)
    }

    /// Produces a safe preview of `input` without ever returning plaintext secrets.
    ///
    /// - `{{ env.KEY }}` expands non-secret values; `$secret:<SKEY>` env values stay masked.
    /// - `{{ secret.KEY }}` and ANY function expression referencing `secret.*` or a `$secret:*`
    ///   environment variable is kept as its raw placeholder in `resolved` and replaced with
    ///   `••••` in `masked` (plaintext secrets are NEVER evaluated in preview).
    /// - Unresolved variables/secrets are collected in `unresolved_vars` instead of erroring.
    pub fn render_preview_masked(&self, input: &str) -> TemplatePreview {
        let env_map = self.env.resolve_all();
        let mut resolved = String::with_capacity(input.len());
        let mut masked = String::with_capacity(input.len());
        let mut unresolved = Vec::new();
        let mut rest = input;

        while let Some(start) = rest.find("{{") {
            let prefix = &rest[..start];
            resolved.push_str(prefix);
            masked.push_str(prefix);
            let after_open = &rest[start + 2..];
            let Some(end) = find_closing_braces(after_open) else {
                resolved.push_str(&rest[start..]);
                masked.push_str(&rest[start..]);
                return TemplatePreview {
                    resolved,
                    masked,
                    unresolved_vars: unresolved,
                };
            };
            let raw_placeholder = &rest[start..start + 2 + end + 2];
            let expr = after_open[..end].trim();

            match self.eval_expr_preview(expr, &env_map, 0) {
                PreviewEval::Value(val) => {
                    resolved.push_str(&val);
                    masked.push_str(&val);
                }
                PreviewEval::Secret {
                    resolved_placeholder,
                    missing_secrets,
                } => {
                    for missing in missing_secrets {
                        push_unique(&mut unresolved, missing);
                    }
                    resolved.push_str(resolved_placeholder.as_deref().unwrap_or(raw_placeholder));
                    masked.push_str("••••");
                }
                PreviewEval::Unresolved(items) => {
                    for item in items {
                        push_unique(&mut unresolved, item);
                    }
                    resolved.push_str(raw_placeholder);
                    masked.push_str(raw_placeholder);
                }
            }

            rest = &after_open[end + 2..];
        }
        resolved.push_str(rest);
        masked.push_str(rest);

        TemplatePreview {
            resolved,
            masked,
            unresolved_vars: unresolved,
        }
    }

    fn has_secret(&self, key: &str) -> bool {
        let mut no_lookup = |_: &str| Ok(None);
        self.lookup_secret(key, &mut no_lookup).is_ok()
    }

    #[allow(clippy::too_many_lines)]
    fn eval_expr_preview(
        &self,
        expr: &str,
        env_map: &BTreeMap<String, String>,
        depth: usize,
    ) -> PreviewEval {
        if depth > MAX_TEMPLATE_DEPTH || expr.is_empty() {
            return PreviewEval::Unresolved(vec![expr.to_owned()]);
        }

        if let Some(key) = expr.strip_prefix("secret.") {
            let key = key.trim();
            let missing = if self.has_secret(key) {
                Vec::new()
            } else {
                vec![format!("secret.{key}")]
            };
            return PreviewEval::Secret {
                resolved_placeholder: None,
                missing_secrets: missing,
            };
        }

        if let Some(key) = expr.strip_prefix("env.") {
            let key = key.trim();
            return if let Some(val) = env_map.get(key) {
                if let Some(secret_key) = val.strip_prefix("$secret:") {
                    let secret_key = secret_key.trim();
                    let missing = if self.has_secret(secret_key) {
                        Vec::new()
                    } else {
                        vec![format!("secret.{secret_key}")]
                    };
                    PreviewEval::Secret {
                        resolved_placeholder: Some(format!("{{{{ secret.{secret_key} }}}}")),
                        missing_secrets: missing,
                    }
                } else {
                    PreviewEval::Value(val.clone())
                }
            } else {
                PreviewEval::Unresolved(vec![format!("env.{key}")])
            };
        }

        if let Ok(Some((func_name, raw_args))) = parse_function_call(expr) {
            let Ok(args) = split_args(raw_args) else {
                return PreviewEval::Unresolved(vec![expr.to_owned()]);
            };
            let mut saw_secret = false;
            let mut missing_secrets = Vec::new();
            let mut unresolved = Vec::new();
            for arg in &args {
                let trimmed = arg.trim();
                if matches!(parse_string_literal(trimmed), Ok(Some(_)))
                    || parse_i64_arg(trimmed).is_ok()
                {
                    continue;
                }
                match self.eval_expr_preview(trimmed, env_map, depth + 1) {
                    PreviewEval::Value(_) => {}
                    PreviewEval::Secret {
                        missing_secrets: ms,
                        ..
                    } => {
                        saw_secret = true;
                        missing_secrets.extend(ms);
                    }
                    PreviewEval::Unresolved(u) => {
                        unresolved.extend(u);
                    }
                }
            }
            if saw_secret {
                return PreviewEval::Secret {
                    resolved_placeholder: None,
                    missing_secrets,
                };
            }
            if !unresolved.is_empty() {
                return PreviewEval::Unresolved(unresolved);
            }
            // Safe to evaluate using a secret-free context (zero secrets & zero `$secret:` envs).
            let safe_env_map: BTreeMap<String, String> = env_map
                .iter()
                .filter(|(_, v)| !v.starts_with("$secret:"))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            let safe_ctx = Self {
                env: EnvironmentStack::default(),
                secrets: BTreeMap::new(),
                secret_lookup: None,
                chain_responses: self.chain_responses.clone(),
                clock_override: self.clock_override,
            };
            let mut no_lookup = |_: &str| Ok(None);
            return match safe_ctx.eval_function(
                func_name,
                &args,
                &safe_env_map,
                &mut no_lookup,
                depth + 1,
            ) {
                Ok(val) => PreviewEval::Value(val.as_str().to_owned()),
                Err(CoreError::UnresolvedVariable(v)) => {
                    PreviewEval::Unresolved(vec![format!("env.{v}")])
                }
                Err(CoreError::UnresolvedSecret(s)) => PreviewEval::Secret {
                    resolved_placeholder: None,
                    missing_secrets: vec![format!("secret.{s}")],
                },
                Err(_) => PreviewEval::Unresolved(vec![expr.to_owned()]),
            };
        }

        PreviewEval::Unresolved(vec![expr.to_owned()])
    }

    fn render_inner<F>(
        &self,
        input: &str,
        env_map: &BTreeMap<String, String>,
        ad_hoc_lookup: &mut F,
    ) -> Result<SecretString, CoreError>
    where
        F: FnMut(&str) -> Result<Option<SecretString>, CoreError>,
    {
        let mut output = SecretString::new(String::with_capacity(input.len()));
        let mut rest = input;

        while let Some(start) = rest.find("{{") {
            output.push_str(&rest[..start]);
            let after_open = &rest[start + 2..];
            let Some(end) = find_closing_braces(after_open) else {
                output.push_str(&rest[start..]);
                return Ok(output);
            };
            let expr = after_open[..end].trim();
            let resolved = self.eval_expr(expr, env_map, ad_hoc_lookup, 0)?;
            output.push_str(resolved.as_str());
            rest = &after_open[end + 2..];
        }
        output.push_str(rest);
        Ok(output)
    }

    fn lookup_secret<F>(&self, key: &str, ad_hoc_lookup: &mut F) -> Result<SecretString, CoreError>
    where
        F: FnMut(&str) -> Result<Option<SecretString>, CoreError>,
    {
        if let Some(val) = self.secrets.get(key) {
            return Ok(val.clone());
        }
        if let Some(val) = ad_hoc_lookup(key)? {
            return Ok(val);
        }
        if let Some(lookup) = &self.secret_lookup
            && let Some(val) = lookup(key)?
        {
            return Ok(val);
        }
        Err(CoreError::UnresolvedSecret(key.to_owned()))
    }

    fn now_utc(&self) -> OffsetDateTime {
        self.clock_override.unwrap_or_else(OffsetDateTime::now_utc)
    }

    fn eval_expr<F>(
        &self,
        expr: &str,
        env_map: &BTreeMap<String, String>,
        ad_hoc_lookup: &mut F,
        depth: usize,
    ) -> Result<SecretString, CoreError>
    where
        F: FnMut(&str) -> Result<Option<SecretString>, CoreError>,
    {
        if depth > MAX_TEMPLATE_DEPTH {
            return Err(CoreError::TemplateError(format!(
                "template nesting depth exceeded maximum of {MAX_TEMPLATE_DEPTH}"
            )));
        }
        if expr.is_empty() {
            return Err(CoreError::TemplateError(
                "empty template expression".to_owned(),
            ));
        }

        if let Some(key) = expr.strip_prefix("env.") {
            let key = key.trim();
            let value = env_map
                .get(key)
                .ok_or_else(|| CoreError::UnresolvedVariable(key.to_owned()))?;
            if let Some(secret_key) = value.strip_prefix("$secret:") {
                return self.lookup_secret(secret_key.trim(), ad_hoc_lookup);
            }
            return Ok(SecretString::new(value.clone()));
        }

        if let Some(key) = expr.strip_prefix("secret.") {
            let key = key.trim();
            return self.lookup_secret(key, ad_hoc_lookup);
        }

        if let Some((func_name, raw_args)) = parse_function_call(expr)? {
            let args = split_args(raw_args)?;
            return self.eval_function(func_name, &args, env_map, ad_hoc_lookup, depth + 1);
        }

        Err(CoreError::TemplateError(format!(
            "unsupported template expression: {expr}"
        )))
    }

    fn eval_arg<F>(
        &self,
        raw: &str,
        env_map: &BTreeMap<String, String>,
        ad_hoc_lookup: &mut F,
        depth: usize,
    ) -> Result<SecretString, CoreError>
    where
        F: FnMut(&str) -> Result<Option<SecretString>, CoreError>,
    {
        let trimmed = raw.trim();
        if let Some(lit) = parse_string_literal(trimmed)? {
            return Ok(SecretString::new(lit));
        }
        self.eval_expr(trimmed, env_map, ad_hoc_lookup, depth)
    }

    fn eval_chain<F>(
        &self,
        args: &[String],
        env_map: &BTreeMap<String, String>,
        ad_hoc_lookup: &mut F,
        depth: usize,
    ) -> Result<SecretString, CoreError>
    where
        F: FnMut(&str) -> Result<Option<SecretString>, CoreError>,
    {
        if args.len() != 2 {
            return Err(CoreError::TemplateError(
                "chain() expects exactly 2 arguments: (request_id, json_path)".to_owned(),
            ));
        }
        let req_id = self.eval_arg(&args[0], env_map, ad_hoc_lookup, depth)?;
        let path = self.eval_arg(&args[1], env_map, ad_hoc_lookup, depth)?;
        // Never interpolate resolved argument values (which may originate from
        // secrets) into error messages.
        let response = self.chain_responses.get(req_id.as_str()).ok_or_else(|| {
            CoreError::TemplateError(
                "chain response not found for referenced request id".to_owned(),
            )
        })?;
        let extracted = extract_json_path(response, path.as_str()).ok_or_else(|| {
            CoreError::TemplateError("json path not found in referenced chain response".to_owned())
        })?;
        Ok(SecretString::new(json_value_to_string(extracted)?))
    }

    fn eval_timestamp<F>(
        &self,
        args: &[String],
        env_map: &BTreeMap<String, String>,
        ad_hoc_lookup: &mut F,
        depth: usize,
    ) -> Result<SecretString, CoreError>
    where
        F: FnMut(&str) -> Result<Option<SecretString>, CoreError>,
    {
        if args.len() > 1 {
            return Err(CoreError::TemplateError(
                "timestamp() accepts at most 1 unit argument".to_owned(),
            ));
        }
        let now = self.now_utc();
        let rendered = if let Some(arg) = args.first() {
            let unit = self.eval_arg(arg, env_map, ad_hoc_lookup, depth)?;
            match unit.as_str() {
                "s" | "sec" | "seconds" => now.unix_timestamp().to_string(),
                "ms" | "millis" | "milliseconds" => {
                    (now.unix_timestamp_nanos() / 1_000_000).to_string()
                }
                _ => {
                    return Err(CoreError::TemplateError(
                        "unsupported timestamp() unit; expected one of: s, sec, seconds, ms, millis, milliseconds"
                            .to_owned(),
                    ));
                }
            }
        } else {
            now.unix_timestamp().to_string()
        };
        Ok(SecretString::new(rendered))
    }

    fn eval_function<F>(
        &self,
        name: &str,
        args: &[String],
        env_map: &BTreeMap<String, String>,
        ad_hoc_lookup: &mut F,
        depth: usize,
    ) -> Result<SecretString, CoreError>
    where
        F: FnMut(&str) -> Result<Option<SecretString>, CoreError>,
    {
        if depth > MAX_TEMPLATE_DEPTH {
            return Err(CoreError::TemplateError(format!(
                "template nesting depth exceeded maximum of {MAX_TEMPLATE_DEPTH}"
            )));
        }
        match name {
            "chain" => self.eval_chain(args, env_map, ad_hoc_lookup, depth),
            "uuidv4" => {
                if !args.is_empty() {
                    return Err(CoreError::TemplateError(
                        "uuidv4() takes no arguments".to_owned(),
                    ));
                }
                Ok(SecretString::new(generate_uuid_v4()))
            }
            "uuidv7" => {
                if !args.is_empty() {
                    return Err(CoreError::TemplateError(
                        "uuidv7() takes no arguments".to_owned(),
                    ));
                }
                Ok(SecretString::new(generate_uuid_v7(self.now_utc())))
            }
            "now" => {
                if args.len() > 1 {
                    return Err(CoreError::TemplateError(
                        "now() accepts at most 1 format argument".to_owned(),
                    ));
                }
                let fmt_arg = if let Some(arg) = args.first() {
                    self.eval_arg(arg, env_map, ad_hoc_lookup, depth)?
                } else {
                    SecretString::new("iso8601".to_owned())
                };
                Ok(SecretString::new(format_now(
                    self.now_utc(),
                    fmt_arg.as_str(),
                )?))
            }
            "timestamp" => self.eval_timestamp(args, env_map, ad_hoc_lookup, depth),
            "random_int" => {
                if args.len() != 2 {
                    return Err(CoreError::TemplateError(
                        "random_int() expects exactly 2 arguments: (min, max)".to_owned(),
                    ));
                }
                let min = parse_i64_arg(&args[0])?;
                let max = parse_i64_arg(&args[1])?;
                Ok(SecretString::new(
                    generate_random_int(min, max)?.to_string(),
                ))
            }
            "concat" => {
                if args.is_empty() {
                    return Err(CoreError::TemplateError(
                        "concat() expects at least 1 argument".to_owned(),
                    ));
                }
                let mut out = SecretString::new(String::new());
                for arg in args {
                    let piece = self.eval_arg(arg, env_map, ad_hoc_lookup, depth)?;
                    out.push_str(piece.as_str());
                }
                Ok(out)
            }
            "base64_encode" => {
                if args.len() != 1 {
                    return Err(CoreError::TemplateError(
                        "base64_encode() expects exactly 1 argument".to_owned(),
                    ));
                }
                let payload = self.eval_arg(&args[0], env_map, ad_hoc_lookup, depth)?;
                Ok(SecretString::new(base64_encode(payload.as_bytes())))
            }
            "hmac_sha256" => {
                if args.len() != 2 {
                    return Err(CoreError::TemplateError(
                        "hmac_sha256() expects exactly 2 arguments: (key, message)".to_owned(),
                    ));
                }
                let key = self.eval_arg(&args[0], env_map, ad_hoc_lookup, depth)?;
                let msg = self.eval_arg(&args[1], env_map, ad_hoc_lookup, depth)?;
                Ok(SecretString::new(hmac_sha256_hex(
                    key.as_bytes(),
                    msg.as_bytes(),
                )))
            }
            other => Err(CoreError::TemplateError(format!(
                "unknown template function: {other}"
            ))),
        }
    }
}

/// Extracts all referenced `request_id`s from `{{ chain('req_id', '$.path') }}` expressions in `input`.
pub fn extract_chain_dependencies(input: &str) -> Vec<String> {
    let mut deps = Vec::new();
    let mut rest = input;
    while let Some(start) = rest.find("{{") {
        let after_open = &rest[start + 2..];
        let Some(end) = find_closing_braces(after_open) else {
            break;
        };
        let expr = after_open[..end].trim();
        collect_chain_deps_in_expr(expr, &mut deps, 0);
        rest = &after_open[end + 2..];
    }
    deps
}

/// Extracts all referenced `chain(...)` prerequisite request IDs across a `RequestSpec`'s URL, headers, and body.
pub fn extract_request_chain_dependencies(spec: &RequestSpec) -> Vec<String> {
    let mut deps = Vec::new();
    if let Some(http) = &spec.http {
        deps.extend(extract_chain_dependencies(&http.url));
        for header in &http.headers {
            if header.enabled {
                deps.extend(extract_chain_dependencies(&header.name));
                deps.extend(extract_chain_dependencies(&header.value));
            }
        }
        if let Some(body) = &http.body {
            deps.extend(extract_chain_dependencies(body));
        }
    }
    deps.sort();
    deps.dedup();
    deps
}

fn collect_chain_deps_in_expr(expr: &str, out: &mut Vec<String>, depth: usize) {
    if depth > MAX_TEMPLATE_DEPTH {
        return;
    }
    let Ok(Some((func_name, raw_args))) = parse_function_call(expr) else {
        return;
    };
    let Ok(args) = split_args(raw_args) else {
        return;
    };
    if func_name == "chain"
        && let Some(first) = args.first()
        && let Ok(Some(req_id)) = parse_string_literal(first.trim())
    {
        out.push(req_id);
        return;
    }
    for arg in &args {
        collect_chain_deps_in_expr(arg.trim(), out, depth + 1);
    }
}

enum PreviewEval {
    Value(String),
    Secret {
        resolved_placeholder: Option<String>,
        missing_secrets: Vec<String>,
    },
    Unresolved(Vec<String>),
}

fn push_unique(list: &mut Vec<String>, item: String) {
    if !list.contains(&item) {
        list.push(item);
    }
}

fn find_closing_braces(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut in_quote: Option<u8> = None;
    let mut escaped = false;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                in_quote = None;
            }
        } else if b == b'\'' || b == b'"' {
            in_quote = Some(b);
        } else if b == b'}' && i + 1 < bytes.len() && bytes[i + 1] == b'}' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn parse_function_call(expr: &str) -> Result<Option<(&str, &str)>, CoreError> {
    let Some(open_idx) = expr.find('(') else {
        return Ok(None);
    };
    if !expr.ends_with(')') {
        return Err(CoreError::TemplateError(format!(
            "unclosed function call: {expr}"
        )));
    }
    let name = expr[..open_idx].trim();
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(CoreError::TemplateError(format!(
            "invalid function name: {name}"
        )));
    }
    let args = &expr[open_idx + 1..expr.len() - 1];
    Ok(Some((name, args)))
}

fn split_args(raw: &str) -> Result<Vec<String>, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    let mut depth: usize = 0;

    for ch in trimmed.chars() {
        if let Some(q) = in_quote {
            current.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                in_quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' => {
                in_quote = Some(ch);
                current.push(ch);
            }
            '(' => {
                depth += 1;
                current.push(ch);
            }
            ')' => {
                depth = depth.checked_sub(1).ok_or_else(|| {
                    CoreError::TemplateError("unbalanced closing parenthesis".to_owned())
                })?;
                current.push(ch);
            }
            ',' if depth == 0 => {
                let piece = current.trim();
                if piece.is_empty() {
                    return Err(CoreError::TemplateError(
                        "empty argument in template function call".to_owned(),
                    ));
                }
                args.push(piece.to_owned());
                current.clear();
            }
            _ => current.push(ch),
        }
    }

    if in_quote.is_some() {
        return Err(CoreError::TemplateError(
            "unterminated string literal in template".to_owned(),
        ));
    }
    if depth != 0 {
        return Err(CoreError::TemplateError(
            "unbalanced parentheses in template".to_owned(),
        ));
    }
    let piece = current.trim();
    if piece.is_empty() {
        return Err(CoreError::TemplateError(
            "trailing comma in template function call".to_owned(),
        ));
    }
    args.push(piece.to_owned());
    Ok(args)
}

fn parse_string_literal(s: &str) -> Result<Option<String>, CoreError> {
    let first = s.chars().next();
    let quote = match first {
        Some('\'') => '\'',
        Some('"') => '"',
        _ => return Ok(None),
    };
    if !s.ends_with(quote) || s.len() < 2 {
        return Err(CoreError::TemplateError(format!(
            "unterminated string literal: {s}"
        )));
    }
    let inner = &s[1..s.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some('\'') => out.push('\''),
                Some('"') => out.push('"'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => {
                    return Err(CoreError::TemplateError(
                        "trailing escape in string literal".to_owned(),
                    ));
                }
            }
        } else {
            out.push(ch);
        }
    }
    Ok(Some(out))
}

fn parse_i64_arg(raw: &str) -> Result<i64, CoreError> {
    raw.trim()
        .parse::<i64>()
        .map_err(|_| CoreError::TemplateError(format!("expected integer argument, got '{raw}'")))
}

fn json_value_to_string(value: &serde_json::Value) -> Result<String, CoreError> {
    match value {
        serde_json::Value::String(s) => Ok(s.clone()),
        serde_json::Value::Number(n) => Ok(n.to_string()),
        serde_json::Value::Bool(b) => Ok(b.to_string()),
        serde_json::Value::Null => Ok("null".to_owned()),
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => {
            Ok(serde_json::to_string(value)?)
        }
    }
}

fn format_now(dt: OffsetDateTime, format_name: &str) -> Result<String, CoreError> {
    let utc = dt.to_offset(time::UtcOffset::UTC);
    match format_name.to_ascii_lowercase().as_str() {
        "iso8601" | "rfc3339" => Ok(format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            utc.year(),
            u8::from(utc.month()),
            utc.day(),
            utc.hour(),
            utc.minute(),
            utc.second()
        )),
        "date" => Ok(format!(
            "{:04}-{:02}-{:02}",
            utc.year(),
            u8::from(utc.month()),
            utc.day()
        )),
        _ => Err(CoreError::TemplateError(
            "unsupported now() format; expected one of: iso8601, rfc3339, date".to_owned(),
        )),
    }
}

fn generate_uuid_v4() -> String {
    let mut bytes = [0u8; 16];
    fill_random_bytes(&mut bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format_uuid(&bytes)
}

fn generate_uuid_v7(now: OffsetDateTime) -> String {
    let mut bytes = [0u8; 16];
    fill_random_bytes(&mut bytes);
    let unix_ms = u64::try_from(now.unix_timestamp_nanos() / 1_000_000).unwrap_or(0);
    let ts_bytes = unix_ms.to_be_bytes();
    bytes[0..6].copy_from_slice(&ts_bytes[2..8]);
    bytes[6] = (bytes[6] & 0x0f) | 0x70;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format_uuid(&bytes)
}

fn format_uuid(bytes: &[u8; 16]) -> String {
    let mut out = String::with_capacity(36);
    for (idx, b) in bytes.iter().enumerate() {
        if matches!(idx, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn generate_random_int(min: i64, max: i64) -> Result<i64, CoreError> {
    if min > max {
        return Err(CoreError::TemplateError(format!(
            "random_int() min ({min}) must be <= max ({max})"
        )));
    }
    if min == max {
        return Ok(min);
    }
    let span: u128 = i128::from(max)
        .saturating_sub(i128::from(min))
        .try_into()
        .unwrap_or(0);
    let range: u128 = span + 1;

    let mut buf = [0u8; 8];
    fill_random_bytes(&mut buf);
    let raw = u128::from(u64::from_le_bytes(buf));
    let offset = raw % range;
    let result = i128::from(min) + i128::try_from(offset).unwrap_or(0);
    i64::try_from(result).map_err(|_| CoreError::TemplateError("random_int() overflow".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn resolves_env_secret_and_chain_expressions() {
        let mut stack = EnvironmentStack::default();
        stack
            .workspace_base
            .insert("BASE_URL".to_owned(), "https://api.example".to_owned());

        let ctx = TemplateContext::new()
            .with_env(stack)
            .with_secret("API_KEY", SecretString::new("sk_live_secret".to_owned()))
            .with_secret_lookup(|key| {
                if key == "DYNAMIC_TOKEN" {
                    Ok(Some(SecretString::new("dyn_tok_42".to_owned())))
                } else {
                    Ok(None)
                }
            })
            .with_chain_response(
                "login",
                serde_json::json!({ "data": { "access_token": "jwt_abc", "user_id": 7 } }),
            );

        let rendered = ctx
            .render(
                "{{ env.BASE_URL }}/users/{{ chain('login', '$.data.user_id') }}?k={{ secret.API_KEY }}&t={{ secret.DYNAMIC_TOKEN }}&tok={{ chain('login', '$.data.access_token') }}",
            )
            .unwrap();
        assert_eq!(
            rendered.as_str(),
            "https://api.example/users/7?k=sk_live_secret&t=dyn_tok_42&tok=jwt_abc"
        );
    }

    #[test]
    fn resolves_all_builtin_functions() {
        let fixed_now = datetime!(2026-12-20 15:30:45 UTC);
        let ctx = TemplateContext::new()
            .with_clock(fixed_now)
            .with_secret("SIGN_KEY", SecretString::new("Jefe".to_owned()));

        let v4 = ctx.render("{{ uuidv4() }}").unwrap();
        assert_eq!(v4.len(), 36);
        assert_eq!(v4.as_bytes()[14], b'4');
        assert!(matches!(v4.as_bytes()[19], b'8' | b'9' | b'a' | b'b'));

        let v7 = ctx.render("{{ uuidv7() }}").unwrap();
        assert_eq!(v7.len(), 36);
        assert_eq!(v7.as_bytes()[14], b'7');
        assert!(matches!(v7.as_bytes()[19], b'8' | b'9' | b'a' | b'b'));

        assert_eq!(
            ctx.render("{{ now('iso8601') }}").unwrap().as_str(),
            "2026-12-20T15:30:45Z"
        );
        assert_eq!(
            ctx.render("{{ timestamp() }}").unwrap().as_str(),
            fixed_now.unix_timestamp().to_string()
        );
        assert_eq!(
            ctx.render("{{ timestamp('ms') }}").unwrap().as_str(),
            (fixed_now.unix_timestamp_nanos() / 1_000_000).to_string()
        );

        for _ in 0..20 {
            let n: i64 = ctx
                .render("{{ random_int(10, 20) }}")
                .unwrap()
                .as_str()
                .parse()
                .unwrap();
            assert!((10..=20).contains(&n));
        }
        assert_eq!(
            ctx.render("{{ random_int(-5, -5) }}").unwrap().as_str(),
            "-5"
        );

        assert_eq!(
            ctx.render("{{ base64_encode('hello world') }}")
                .unwrap()
                .as_str(),
            "aGVsbG8gd29ybGQ="
        );
        // RFC 4231 Test Case 2 via literal and via secret reference
        assert_eq!(
            ctx.render("{{ hmac_sha256('Jefe', 'what do ya want for nothing?') }}")
                .unwrap()
                .as_str(),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert_eq!(
            ctx.render("{{ hmac_sha256(secret.SIGN_KEY, 'what do ya want for nothing?') }}")
                .unwrap()
                .as_str(),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn template_context_debug_redacts_secrets_and_avoids_reexpansion() {
        let mut stack = EnvironmentStack::default();
        stack
            .workspace_base
            .insert("INJECT".to_owned(), "{{ secret.API_KEY }}".to_owned());

        let ctx = TemplateContext::new()
            .with_env(stack)
            .with_secret("API_KEY", SecretString::new("never_leak_me_999".to_owned()));

        let debug_str = format!("{ctx:?}");
        assert!(!debug_str.contains("never_leak_me_999"));
        assert!(debug_str.contains("API_KEY"));

        // Non-recursive: env.INJECT must not expand secret.API_KEY!
        let rendered = ctx.render("val={{ env.INJECT }}").unwrap();
        assert_eq!(rendered.as_str(), "val={{ secret.API_KEY }}");
    }

    #[test]
    fn template_error_cases_and_dependency_extraction() {
        let ctx = TemplateContext::new();
        assert!(matches!(
            ctx.render("{{ secret.MISSING }}"),
            Err(CoreError::UnresolvedSecret(ref k)) if k == "MISSING"
        ));
        assert!(matches!(
            ctx.render("{{ random_int(10, 5) }}"),
            Err(CoreError::TemplateError(_))
        ));
        assert!(matches!(
            ctx.render("{{ unknown_fn() }}"),
            Err(CoreError::TemplateError(_))
        ));
        assert!(matches!(
            ctx.render("{{ chain('missing_req', '$.id') }}"),
            Err(CoreError::TemplateError(_))
        ));

        let mut req = RequestSpec::new_http(
            "Order",
            "POST",
            "https://api.example/orders?uid={{ chain('get_user', '$.id') }}",
        );
        if let Some(http) = req.http.as_mut() {
            http.headers.push(crate::HeaderItem {
                name: "Authorization".to_owned(),
                value: "Bearer {{ chain('login', '$.token') }}".to_owned(),
                enabled: true,
            });
            http.body =
                Some("{\"sig\":\"{{ hmac_sha256('k', chain('login', '$.nonce')) }}\"}".to_owned());
        }
        assert_eq!(
            extract_request_chain_dependencies(&req),
            vec!["get_user".to_owned(), "login".to_owned()]
        );
    }

    #[test]
    fn render_with_ad_hoc_secret_lookup_closure() {
        let ctx = TemplateContext::new();
        let out = ctx
            .render_with_secret_lookup("Bearer {{ secret.AD_HOC }}", |k| {
                if k == "AD_HOC" {
                    Ok(Some(SecretString::new("tok_closure".to_owned())))
                } else {
                    Ok(None)
                }
            })
            .unwrap();
        assert_eq!(out.as_str(), "Bearer tok_closure");
    }

    #[test]
    fn template_rejects_excessive_nesting_depth() {
        let ctx = TemplateContext::new();
        let mut deeply_nested = "'seed'".to_owned();
        for _ in 0..40 {
            deeply_nested = format!("base64_encode({deeply_nested})");
        }
        let template = format!("{{{{ {deeply_nested} }}}}");
        let err = ctx.render(&template).unwrap_err();
        assert!(matches!(
            err,
            CoreError::TemplateError(ref msg) if msg.contains("nesting depth")
        ));
        // Dependency extractor also bounds recursion safely without stack overflow.
        let deps = extract_chain_dependencies(&template);
        assert_eq!(deps, Vec::<String>::new());
    }

    #[test]
    fn template_errors_do_not_embed_resolved_secret_values() {
        let marker = "SUPER_SECRET_TEMPLATE_VALUE_42";
        let ctx = TemplateContext::new()
            .with_secret("CHAIN_REQ", SecretString::new(format!("req_{marker}")))
            .with_secret("CHAIN_PATH", SecretString::new(format!("$.{marker}")))
            .with_secret("TIME_UNIT", SecretString::new(marker.to_owned()))
            .with_chain_response("login", serde_json::json!({ "data": { "id": 1 } }));

        for template in [
            "{{ chain(secret.CHAIN_REQ, '$.id') }}",
            "{{ chain('login', secret.CHAIN_PATH) }}",
            "{{ timestamp(secret.TIME_UNIT) }}",
            "{{ now(secret.TIME_UNIT) }}",
        ] {
            let err = ctx.render(template).unwrap_err();
            let message = err.to_string();
            assert!(
                matches!(&err, CoreError::TemplateError(_)),
                "expected TemplateError for {template}, got {err:?}"
            );
            assert!(
                !message.contains(marker),
                "template error for {template} leaked resolved secret: {message}"
            );
        }
    }
}
