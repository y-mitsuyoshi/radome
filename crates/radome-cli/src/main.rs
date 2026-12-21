//! Headless CLI binary (`radome`) sharing the exact same Rust core crates as the desktop app.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::collections::hash_map::RandomState;
use std::fmt::Write as _;
use std::fs::{self, DirBuilder};
use std::hash::{BuildHasher, Hasher};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use clap::{Parser, Subcommand, ValueEnum};
use radome_compat::{
    ImportFormat, SnippetLanguage, generate_snippet, import_collection, looks_like_secret_key,
    parse_migration_bundle,
};
use radome_core::{
    EncryptedVault, EnvironmentFile, EnvironmentStack, KdfParams, RequestSpec, SecretString,
    TEAM_POLICY_FILENAME, TeamPolicy, VAULT_FILENAME, WORKSPACE_META_DIR, WorkspaceConfig,
    init_workspace_dir, normalize_posix_rel_path, read_yaml, resolve_workspace_rel_path,
    write_yaml_lf,
};
use radome_mock::{
    LintSeverity, MockServerConfig, lint_openapi, routes_from_openapi, spawn_mock_server,
};
use radome_protocols::{HttpEngine, HttpRequestInput, PayloadStorage};
use radome_script::{
    AssertionRule, ResponseSnapshot, SandboxLimits, ScriptContext, ScriptRequestContext,
    ScriptResponseContext, evaluate_assertions, execute_script,
};

static SPILL_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Maximum spilled response body bytes loaded into memory when evaluating
/// declarative assertions or `QuickJS` post-scripts (32 MiB).
const MAX_CLI_ASSERTION_BODY_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Parser)]
#[command(
    name = "radome",
    version,
    about = "Fast, local-first, security-hardened API client CLI"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliImportFormat {
    Auto,
    Curl,
    Insomnia,
    InsomniaV5,
    Postman,
    PostmanEnv,
    Bruno,
    Openapi,
    Har,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliSnippetLang {
    Curl,
    Rust,
    Go,
    Ts,
    Python,
    Swift,
    Kotlin,
}

#[derive(Debug, Subcommand)]
enum VaultSubcommand {
    /// Initialize a new encrypted `.radome/secrets.vault.enc` vault.
    Init {
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
        #[arg(long)]
        passphrase: Option<String>,
    },
    /// Encrypt and store a secret key in `.radome/secrets.vault.enc`.
    Set {
        key: String,
        value: String,
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
        #[arg(long)]
        passphrase: Option<String>,
    },
    /// List secret key names stored in `.radome/secrets.vault.enc` (never prints values).
    List {
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
        #[arg(long)]
        passphrase: Option<String>,
    },
    /// Delete a secret key from `.radome/secrets.vault.enc`.
    Delete {
        key: String,
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
        #[arg(long)]
        passphrase: Option<String>,
    },
    /// Rotate the vault passphrase with a fresh Argon2id salt and DEK.
    Rotate {
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
        #[arg(long)]
        passphrase: Option<String>,
        #[arg(long)]
        new_passphrase: String,
    },
}

#[derive(Debug, Subcommand)]
enum BundleSubcommand {
    /// Export a shareable team bundle JSON (strictly zero plaintext secrets).
    Export {
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
        #[arg(short, long)]
        out: PathBuf,
        #[arg(long, default_value_t = false)]
        include_encrypted_vault: bool,
    },
    /// Import a shareable team bundle JSON into a workspace directory.
    Import {
        bundle_file: PathBuf,
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
        #[arg(long, default_value_t = false)]
        overwrite: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum CliOutputFormat {
    Text,
    Json,
    Junit,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Initialize a new Git-friendly Radome workspace directory.
    Init {
        #[arg(default_value = ".")]
        path: PathBuf,
        #[arg(short, long, default_value = "Radome Workspace")]
        name: String,
    },
    /// Send a single HTTP request using the streaming Radome protocol engine.
    Send {
        url: String,
        #[arg(short = 'X', long, default_value = "GET")]
        method: String,
        #[arg(short = 'H', long = "header")]
        headers: Vec<String>,
        /// Request body payload (`--data` / `-d` / `--body`).
        #[arg(short = 'd', long = "data", alias = "body")]
        data: Option<String>,
        /// Optional workspace environment name (loads `environments/<name>.yaml`).
        #[arg(long)]
        env: Option<String>,
        /// Optional workspace root directory used to locate `environments/*.yaml`.
        #[arg(long)]
        workspace: Option<PathBuf>,
        #[arg(long, default_value_t = 40)]
        preview_lines: usize,
    },
    /// Run all `*.req.yaml` files recursively inside a collection directory (CI/CD Collection Runner).
    Run {
        collection_dir: PathBuf,
        /// Optional environment name (loads `environments/base.yaml` + `environments/<name>.yaml`).
        #[arg(long)]
        env: Option<String>,
        /// Optional workspace root directory used to locate `environments/*.yaml`.
        #[arg(long)]
        workspace: Option<PathBuf>,
        /// Output format printed to stdout (`text`, `json`, or `junit`).
        #[arg(long, value_enum, default_value_t = CliOutputFormat::Text)]
        format: CliOutputFormat,
        /// Optional path to write a `JUnit` XML report.
        #[arg(long)]
        junit: Option<PathBuf>,
    },
    /// Import requests from cURL, Insomnia v4/v5, Postman v2.1, Bruno, HAR 1.2, or `OpenAPI` 3 into YAML files.
    Import {
        #[arg(value_enum)]
        format: CliImportFormat,
        /// Input file path (or raw cURL string when format=curl).
        input: String,
        /// Output directory for generated `*.req.yaml` files.
        #[arg(short, long, default_value = "collections/imported")]
        out_dir: PathBuf,
    },
    /// Generate a code snippet from a `*.req.yaml` file (secrets masked by default).
    Snippet {
        #[arg(value_enum)]
        lang: CliSnippetLang,
        request_file: PathBuf,
        #[arg(long, default_value_t = false)]
        include_secrets: bool,
    },
    /// Lint an `OpenAPI` 3.0 / 3.1 YAML or JSON specification.
    Lint { spec_file: PathBuf },
    /// Start a local mock server generated from an `OpenAPI` 3.0 / 3.1 specification.
    Mock {
        /// Path to an `OpenAPI` 3.0 / 3.1 YAML or JSON specification file.
        #[arg(long)]
        spec: PathBuf,
        /// TCP port to bind on localhost (`0` picks an ephemeral port).
        #[arg(short, long, default_value_t = 4010)]
        port: u16,
        /// Bind host address.
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        /// Artificial response latency injected in milliseconds.
        #[arg(long, default_value_t = 0)]
        latency_ms: u64,
    },
    /// Manage the workspace encrypted vault (`.radome/secrets.vault.enc`).
    Vault {
        #[command(subcommand)]
        action: VaultSubcommand,
    },
    /// Export or import a zero-plaintext-secret Team Bundle.
    Bundle {
        #[command(subcommand)]
        action: BundleSubcommand,
    },
    /// 1-click migration from Insomnia v4/v5, Postman v2.1/Env, Bruno, `OpenAPI`, HAR, or cURL.
    Migrate {
        file: PathBuf,
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
        #[arg(long, value_enum, default_value_t = CliImportFormat::Auto)]
        format: CliImportFormat,
        #[arg(long)]
        target_folder: Option<String>,
        #[arg(long, default_value_t = false)]
        dry_run: bool,
    },
}

/// Private, unpredictable temporary directory for spilled HTTP response payloads.
///
/// Created atomically with `0o700` permissions on Unix (retrying on `AlreadyExists`)
/// and recursively deleted on `Drop`.
struct SpillTempDir {
    path: PathBuf,
}

impl SpillTempDir {
    fn create() -> Result<Self, String> {
        let base = std::env::temp_dir();
        for _ in 0..32 {
            let candidate = base.join(format!("radome-cli-spill-{}", random_dir_token()));
            #[cfg(unix)]
            let builder = {
                use std::os::unix::fs::DirBuilderExt as _;
                let mut builder = DirBuilder::new();
                builder.mode(0o700);
                builder
            };
            #[cfg(not(unix))]
            let builder = DirBuilder::new();
            match builder.create(&candidate) {
                Ok(()) => return Ok(Self { path: candidate }),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(err) => {
                    return Err(format!(
                        "failed to create private spill directory at {}: {err}",
                        candidate.display()
                    ));
                }
            }
        }
        Err("failed to allocate unique spill directory after 32 attempts".to_owned())
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for SpillTempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn random_dir_token() -> String {
    let mut hasher_a = RandomState::new().build_hasher();
    let mut hasher_b = RandomState::new().build_hasher();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0u128, |d| d.as_nanos());
    let seq = SPILL_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();

    hasher_a.write_u128(nanos);
    hasher_a.write_u64(seq);
    hasher_a.write_u32(pid);

    hasher_b.write_u64(seq.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    hasher_b.write_u128(nanos ^ 0xA5A5_5A5A_F0F0_0F0F);
    hasher_b.write_u32(pid);

    format!("{:016x}{:016x}", hasher_a.finish(), hasher_b.finish())
}

fn cleanup_spilled_payload(payload: &PayloadStorage) {
    if let PayloadStorage::SpilledFile { path, .. } = payload {
        let _ = fs::remove_file(path);
    }
}

fn read_response_body_text_capped(payload: &PayloadStorage) -> Result<String, String> {
    match payload {
        PayloadStorage::Inline { bytes } => Ok(String::from_utf8_lossy(bytes).into_owned()),
        PayloadStorage::SpilledFile { path, .. } => {
            let file = fs::File::open(path).map_err(|err| err.to_string())?;
            let mut limited = file.take(MAX_CLI_ASSERTION_BODY_BYTES);
            let mut bytes = Vec::new();
            limited
                .read_to_end(&mut bytes)
                .map_err(|err| err.to_string())?;
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        }
    }
}

fn find_workspace_root(start: &Path) -> Option<PathBuf> {
    let mut current = if start.is_file() {
        start.parent()?.to_path_buf()
    } else {
        start.to_path_buf()
    };
    loop {
        if current.join(".radome").join("workspace.yaml").is_file()
            || current.join("environments").is_dir()
        {
            return Some(current);
        }
        if !current.pop() {
            return None;
        }
    }
}

fn load_environment_stack(
    workspace_hint: Option<&Path>,
    search_start: &Path,
    env_name: Option<&str>,
) -> Result<EnvironmentStack, String> {
    let mut stack = EnvironmentStack::default();

    let workspace_root = workspace_hint
        .map(Path::to_path_buf)
        .or_else(|| find_workspace_root(search_start));

    let Some(root) = workspace_root else {
        if let Some(name) = env_name {
            let direct = Path::new(name);
            if direct.is_file() {
                let env_file: EnvironmentFile = read_yaml(direct).map_err(|err| err.to_string())?;
                stack.sub_environment = env_file.variables;
                return Ok(stack);
            }
            return Err(format!(
                "environment `{name}` requested, but no Radome workspace or `environments/` directory was found"
            ));
        }
        return Ok(stack);
    };

    let envs_dir = root.join("environments");
    let base_path = envs_dir.join("base.yaml");
    if base_path.is_file() {
        let base_file: EnvironmentFile = read_yaml(&base_path).map_err(|err| err.to_string())?;
        stack.workspace_base = base_file.variables;
    }

    if let Some(name) = env_name {
        let candidate = if Path::new(name).is_file() {
            PathBuf::from(name)
        } else {
            let has_yaml_ext = Path::new(name).extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("yaml") || ext.eq_ignore_ascii_case("yml")
            });
            let file_name = if has_yaml_ext {
                name.to_owned()
            } else {
                format!("{name}.yaml")
            };
            envs_dir.join(file_name)
        };
        if !candidate.is_file() {
            return Err(format!(
                "environment file not found: {}",
                candidate.display()
            ));
        }
        let sub_file: EnvironmentFile = read_yaml(&candidate).map_err(|err| err.to_string())?;
        stack.sub_environment = sub_file.variables;
    }

    Ok(stack)
}

fn discover_req_files_recursive(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    collect_req_files(root, &mut files)?;
    files.sort();
    Ok(files)
}

fn collect_req_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let file_type = entry.file_type().map_err(|e| e.to_string())?;
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            collect_req_files(&path, out)?;
        } else if file_type.is_file()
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

struct ParsedRequestFile {
    spec: RequestSpec,
    assertions: Vec<AssertionRule>,
    post_script: Option<String>,
}

fn load_request_file(path: &Path) -> Result<ParsedRequestFile, String> {
    let raw: serde_json::Value = read_yaml(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let spec: RequestSpec = serde_json::from_value(raw.clone())
        .map_err(|e| format!("{}: invalid RequestSpec: {e}", path.display()))?;
    let assertions: Vec<AssertionRule> = match raw.get("assertions") {
        Some(val) if !val.is_null() => serde_json::from_value(val.clone())
            .map_err(|e| format!("{}: invalid assertions: {e}", path.display()))?,
        _ => Vec::new(),
    };
    let post_script = raw
        .get("post_script")
        .or_else(|| raw.get("script"))
        .and_then(serde_json::Value::as_str)
        .map(ToOwned::to_owned);

    Ok(ParsedRequestFile {
        spec,
        assertions,
        post_script,
    })
}

struct CaseReport {
    name: String,
    file: String,
    passed: bool,
    status: Option<u16>,
    duration_ms: f64,
    failures: Vec<String>,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Result<(), String> {
    match cli.command {
        Commands::Init { path, name } => {
            let cfg = init_workspace_dir(&path, &name).map_err(|err| err.to_string())?;
            println!(
                "Initialized Radome workspace `{}` ({}) at {}",
                cfg.name,
                cfg.id,
                path.display()
            );
            Ok(())
        }
        Commands::Send {
            url,
            method,
            headers,
            data,
            env,
            workspace,
            preview_lines,
        } => {
            run_send(
                url,
                method,
                headers,
                data,
                env.as_deref(),
                workspace.as_deref(),
                preview_lines,
            )
            .await
        }
        Commands::Run {
            collection_dir,
            env,
            workspace,
            format,
            junit,
        } => {
            run_collection(
                &collection_dir,
                env.as_deref(),
                workspace.as_deref(),
                format,
                junit.as_deref(),
            )
            .await
        }
        Commands::Import {
            format,
            input,
            out_dir,
        } => run_import(format, &input, &out_dir),
        Commands::Snippet {
            lang,
            request_file,
            include_secrets,
        } => run_snippet(lang, &request_file, include_secrets),
        Commands::Lint { spec_file } => run_lint(&spec_file),
        Commands::Mock {
            spec,
            port,
            host,
            latency_ms,
        } => run_mock(&spec, &host, port, latency_ms).await,
        Commands::Vault { action } => run_vault(action),
        Commands::Bundle { action } => run_bundle(action),
        Commands::Migrate {
            file,
            workspace,
            format,
            target_folder,
            dry_run,
        } => run_migrate(&file, &workspace, format, target_folder.as_deref(), dry_run),
    }
}

async fn run_send(
    url: String,
    method: String,
    headers: Vec<String>,
    data: Option<String>,
    env_name: Option<&str>,
    workspace: Option<&Path>,
    preview_lines: usize,
) -> Result<(), String> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let env_stack = if env_name.is_some() || workspace.is_some() {
        load_environment_stack(workspace, &cwd, env_name)?
    } else {
        EnvironmentStack::default()
    };

    let expanded_url = env_stack
        .render_template(&url)
        .map_err(|err| err.to_string())?;

    let mut parsed_headers = Vec::with_capacity(headers.len());
    for raw in headers {
        let Some((k, v)) = raw.split_once(':') else {
            return Err(format!(
                "invalid header format (expected `Key: Value`): {raw}"
            ));
        };
        let exp_k = env_stack
            .render_template(k.trim())
            .map_err(|err| err.to_string())?;
        let exp_v = env_stack
            .render_template(v.trim())
            .map_err(|err| err.to_string())?;
        parsed_headers.push((exp_k, exp_v));
    }

    let expanded_body = match data {
        Some(raw_body) => Some(
            env_stack
                .render_template(&raw_body)
                .map_err(|err| err.to_string())?
                .into_bytes(),
        ),
        None => None,
    };

    let spill_dir = SpillTempDir::create()?;
    let engine = HttpEngine::new(spill_dir.path().to_path_buf()).map_err(|err| err.to_string())?;
    let result = engine
        .execute(&HttpRequestInput {
            method,
            url: expanded_url,
            headers: parsed_headers,
            body: expanded_body,
            max_redirects: 10,
        })
        .await
        .map_err(|err| err.to_string())?;

    let storage_label = match &result.payload {
        PayloadStorage::Inline { .. } => "inline".to_owned(),
        PayloadStorage::SpilledFile { path, .. } => format!("spilled({})", path.display()),
    };

    println!(
        "HTTP {} ({:.1} ms total, {:.1} ms TTFB, {} bytes, {} lines, storage: {})",
        result.status,
        result.timing.total_ms,
        result.timing.ttfb_ms,
        result.total_bytes,
        result.total_lines,
        storage_label
    );

    let preview = result.read_line_range(0, preview_lines);
    cleanup_spilled_payload(&result.payload);
    let preview = preview.map_err(|err| err.to_string())?;
    println!("{}", String::from_utf8_lossy(&preview));
    Ok(())
}

#[allow(clippy::too_many_lines)]
async fn run_collection(
    collection_dir: &Path,
    env_name: Option<&str>,
    workspace: Option<&Path>,
    format: CliOutputFormat,
    junit_path: Option<&Path>,
) -> Result<(), String> {
    let req_files = discover_req_files_recursive(collection_dir)?;
    let mut env_stack = load_environment_stack(workspace, collection_dir, env_name)?;

    let spill_dir = SpillTempDir::create()?;
    let engine = HttpEngine::new(spill_dir.path().to_path_buf()).map_err(|e| e.to_string())?;

    let mut cases: Vec<CaseReport> = Vec::with_capacity(req_files.len());

    for path in &req_files {
        let file_label = path.display().to_string();
        let parsed = match load_request_file(path) {
            Ok(parsed) => parsed,
            Err(err) => {
                if format == CliOutputFormat::Text {
                    println!("FAIL [ERR] {file_label}: {err}");
                }
                cases.push(CaseReport {
                    name: file_label.clone(),
                    file: file_label,
                    passed: false,
                    status: None,
                    duration_ms: 0.0,
                    failures: vec![err],
                });
                continue;
            }
        };
        let Some(http) = &parsed.spec.http else {
            continue;
        };

        let expanded_url = match env_stack.render_template(&http.url) {
            Ok(u) => u,
            Err(err) => {
                cases.push(CaseReport {
                    name: parsed.spec.name.clone(),
                    file: file_label,
                    passed: false,
                    status: None,
                    duration_ms: 0.0,
                    failures: vec![format!("template error: {err}")],
                });
                continue;
            }
        };

        let mut expanded_headers = Vec::new();
        let mut header_err = None;
        for h in http.headers.iter().filter(|h| h.enabled) {
            match (
                env_stack.render_template(&h.name),
                env_stack.render_template(&h.value),
            ) {
                (Ok(k), Ok(v)) => expanded_headers.push((k, v)),
                (Err(err), _) | (_, Err(err)) => {
                    header_err = Some(format!("template error: {err}"));
                    break;
                }
            }
        }
        if let Some(err) = header_err {
            cases.push(CaseReport {
                name: parsed.spec.name.clone(),
                file: file_label,
                passed: false,
                status: None,
                duration_ms: 0.0,
                failures: vec![err],
            });
            continue;
        }

        let expanded_body = match &http.body {
            Some(raw_body) => match env_stack.render_template(raw_body) {
                Ok(b) => Some(b),
                Err(err) => {
                    cases.push(CaseReport {
                        name: parsed.spec.name.clone(),
                        file: file_label,
                        passed: false,
                        status: None,
                        duration_ms: 0.0,
                        failures: vec![format!("template error: {err}")],
                    });
                    continue;
                }
            },
            None => None,
        };

        let input = HttpRequestInput {
            method: http.method.clone(),
            url: expanded_url.clone(),
            headers: expanded_headers.clone(),
            body: expanded_body.as_ref().map(|b| b.as_bytes().to_vec()),
            max_redirects: 10,
        };

        match engine.execute(&input).await {
            Ok(res) => {
                let has_explicit_checks =
                    !parsed.assertions.is_empty() || parsed.post_script.is_some();
                let body_text = if has_explicit_checks {
                    let text = read_response_body_text_capped(&res.payload);
                    cleanup_spilled_payload(&res.payload);
                    text?
                } else {
                    cleanup_spilled_payload(&res.payload);
                    String::new()
                };

                let mut failures = Vec::new();

                // Evaluate declarative assertions (Rust-native).
                if !parsed.assertions.is_empty() {
                    let snapshot = ResponseSnapshot {
                        status: res.status,
                        duration_ms: res.timing.total_ms,
                        headers: &res.headers,
                        body_text: &body_text,
                    };
                    for outcome in evaluate_assertions(&snapshot, &parsed.assertions) {
                        if !outcome.passed {
                            failures.push(format!("assertion failed: {}", outcome.message));
                        }
                    }
                }

                // Execute optional QuickJS sandboxed post-response script.
                if let Some(script_src) = &parsed.post_script {
                    let script_ctx = ScriptContext {
                        request: ScriptRequestContext {
                            method: http.method.clone(),
                            url: expanded_url,
                            headers: expanded_headers,
                            body: expanded_body,
                        },
                        response: Some(ScriptResponseContext {
                            status: res.status,
                            duration_ms: res.timing.total_ms,
                            headers: res.headers.clone(),
                            body_text: body_text.clone(),
                        }),
                        env: env_stack.resolve_all(),
                    };
                    match execute_script(script_src, &script_ctx, SandboxLimits::default()) {
                        Ok(script_out) => {
                            for (k, v) in script_out.env_updates {
                                env_stack.runtime_ephemeral.insert(k, v);
                            }
                            for k in script_out.env_unset {
                                env_stack.runtime_ephemeral.remove(&k);
                            }
                            for test in script_out.tests {
                                if !test.passed {
                                    let detail = test.error.unwrap_or_else(|| "failed".to_owned());
                                    failures.push(format!(
                                        "script test `{}` failed: {detail}",
                                        test.name
                                    ));
                                }
                            }
                        }
                        Err(err) => {
                            failures.push(format!("script error: {err}"));
                        }
                    }
                }

                // Default status check when no explicit assertions or scripts were provided.
                if !has_explicit_checks && res.status >= 400 {
                    failures.push(format!("HTTP {}", res.status));
                }

                let case_passed = failures.is_empty();
                if format == CliOutputFormat::Text {
                    if case_passed {
                        println!(
                            "PASS [{}] {} ({:.1} ms)",
                            res.status, parsed.spec.name, res.timing.total_ms
                        );
                    } else {
                        println!(
                            "FAIL [{}] {} ({:.1} ms): {}",
                            res.status,
                            parsed.spec.name,
                            res.timing.total_ms,
                            failures.join("; ")
                        );
                    }
                }

                cases.push(CaseReport {
                    name: parsed.spec.name,
                    file: file_label,
                    passed: case_passed,
                    status: Some(res.status),
                    duration_ms: res.timing.total_ms,
                    failures,
                });
            }
            Err(err) => {
                if format == CliOutputFormat::Text {
                    println!("FAIL [ERR] {}: {err}", parsed.spec.name);
                }
                cases.push(CaseReport {
                    name: parsed.spec.name,
                    file: file_label,
                    passed: false,
                    status: None,
                    duration_ms: 0.0,
                    failures: vec![err.to_string()],
                });
            }
        }
    }

    let passed = cases.iter().filter(|c| c.passed).count();
    let failed = cases.len() - passed;
    let junit_xml = render_junit_xml(&cases, failed);

    if let Some(junit_out) = junit_path {
        fs::write(junit_out, &junit_xml).map_err(|e| e.to_string())?;
    }

    match format {
        CliOutputFormat::Text => {
            println!("Summary: {passed} passed, {failed} failed");
        }
        CliOutputFormat::Json => {
            let report = serde_json::json!({
                "total": cases.len(),
                "passed": passed,
                "failed": failed,
                "cases": cases.iter().map(|c| serde_json::json!({
                    "name": c.name,
                    "file": c.file,
                    "passed": c.passed,
                    "status": c.status,
                    "duration_ms": c.duration_ms,
                    "failures": c.failures,
                })).collect::<Vec<_>>(),
            });
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
            );
        }
        CliOutputFormat::Junit => {
            print!("{junit_xml}");
        }
    }

    if failed > 0 {
        return Err(format!("{failed} request(s) failed"));
    }
    Ok(())
}

fn render_junit_xml(cases: &[CaseReport], failed: usize) -> String {
    let mut junit_cases = String::new();
    for case in cases {
        let secs = case.duration_ms / 1000.0;
        if case.passed {
            let _ = writeln!(
                junit_cases,
                "  <testcase name=\"{}\" time=\"{secs:.3}\" />",
                xml_escape(&case.name)
            );
        } else {
            let msg = case.failures.join("; ");
            let _ = writeln!(
                junit_cases,
                "  <testcase name=\"{}\" time=\"{secs:.3}\"><failure message=\"{}\" /></testcase>",
                xml_escape(&case.name),
                xml_escape(&msg)
            );
        }
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuite name=\"radome\" tests=\"{}\" failures=\"{failed}\">\n{junit_cases}</testsuite>\n",
        cases.len()
    )
}

fn run_import(format: CliImportFormat, input: &str, out_dir: &Path) -> Result<(), String> {
    let (compat_fmt, payload) = match format {
        CliImportFormat::Auto => (
            ImportFormat::Auto,
            if Path::new(input).is_file() {
                fs::read_to_string(input).map_err(|e| e.to_string())?
            } else {
                input.to_owned()
            },
        ),
        CliImportFormat::Curl => (ImportFormat::Curl, input.to_owned()),
        CliImportFormat::Insomnia => (
            ImportFormat::InsomniaV4,
            fs::read_to_string(input).map_err(|e| e.to_string())?,
        ),
        CliImportFormat::InsomniaV5 => (
            ImportFormat::InsomniaV5,
            fs::read_to_string(input).map_err(|e| e.to_string())?,
        ),
        CliImportFormat::Postman => (
            ImportFormat::PostmanV21,
            fs::read_to_string(input).map_err(|e| e.to_string())?,
        ),
        CliImportFormat::PostmanEnv => (
            ImportFormat::PostmanEnvironment,
            fs::read_to_string(input).map_err(|e| e.to_string())?,
        ),
        CliImportFormat::Bruno => (
            ImportFormat::Bruno,
            fs::read_to_string(input).map_err(|e| e.to_string())?,
        ),
        CliImportFormat::Openapi => (
            ImportFormat::OpenApi3,
            fs::read_to_string(input).map_err(|e| e.to_string())?,
        ),
        CliImportFormat::Har => (
            ImportFormat::Har12,
            fs::read_to_string(input).map_err(|e| e.to_string())?,
        ),
    };

    let specs = import_collection(compat_fmt, &payload).map_err(|e| e.to_string())?;

    for (idx, spec) in specs.iter().enumerate() {
        let slug: String = spec
            .name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .take(40)
            .collect();
        let file_path = out_dir.join(format!("{:02}_{slug}.req.yaml", idx + 1));
        write_yaml_lf(&file_path, spec).map_err(|e| e.to_string())?;
    }
    println!(
        "Imported {} request(s) into {}",
        specs.len(),
        out_dir.display()
    );
    Ok(())
}

fn run_snippet(lang: CliSnippetLang, req_file: &Path, include_secrets: bool) -> Result<(), String> {
    let spec: RequestSpec = read_yaml(req_file).map_err(|e| e.to_string())?;
    let target = match lang {
        CliSnippetLang::Curl => SnippetLanguage::Curl,
        CliSnippetLang::Rust => SnippetLanguage::RustReqwest,
        CliSnippetLang::Go => SnippetLanguage::GoNetHttp,
        CliSnippetLang::Ts => SnippetLanguage::TypeScriptFetch,
        CliSnippetLang::Python => SnippetLanguage::PythonHttpx,
        CliSnippetLang::Swift => SnippetLanguage::Swift,
        CliSnippetLang::Kotlin => SnippetLanguage::Kotlin,
    };
    let snippet = generate_snippet(&spec, target, !include_secrets).map_err(|e| e.to_string())?;
    println!("{snippet}");
    Ok(())
}

fn run_lint(spec_file: &Path) -> Result<(), String> {
    let text = fs::read_to_string(spec_file).map_err(|e| e.to_string())?;
    let findings = lint_openapi(&text).map_err(|e| e.to_string())?;
    let mut errors = 0usize;
    for f in &findings {
        if f.severity == LintSeverity::Error {
            errors += 1;
        }
        println!("[{:?}] {} ({}): {}", f.severity, f.rule, f.path, f.message);
    }
    if errors > 0 {
        return Err(format!("OpenAPI lint failed with {errors} error(s)"));
    }
    println!("OpenAPI lint passed ({} finding(s))", findings.len());
    Ok(())
}

async fn run_mock(spec_file: &Path, host: &str, port: u16, latency_ms: u64) -> Result<(), String> {
    let text = fs::read_to_string(spec_file).map_err(|e| e.to_string())?;
    let routes = routes_from_openapi(&text).map_err(|e| e.to_string())?;
    let route_count = routes.len();
    let server = spawn_mock_server(MockServerConfig {
        bind_addr: format!("{host}:{port}"),
        artificial_latency_ms: latency_ms,
        routes,
    })
    .await
    .map_err(|e| e.to_string())?;

    println!(
        "Radome mock server listening on http://{} ({route_count} route(s) from {})",
        server.addr(),
        spec_file.display()
    );
    tokio::signal::ctrl_c()
        .await
        .map_err(|e| format!("failed to listen for ctrl-c: {e}"))?;
    server.shutdown();
    Ok(())
}

fn resolve_cli_passphrase(flag: Option<String>) -> Result<SecretString, String> {
    let raw = flag
        .or_else(|| std::env::var("RADOME_VAULT_PASSPHRASE").ok())
        .ok_or_else(|| {
            "passphrase required (pass --passphrase or set RADOME_VAULT_PASSPHRASE)".to_owned()
        })?;
    if raw.trim().is_empty() {
        return Err("passphrase must not be empty".to_owned());
    }
    Ok(SecretString::new(raw))
}

fn run_vault(action: VaultSubcommand) -> Result<(), String> {
    match action {
        VaultSubcommand::Init {
            workspace,
            passphrase,
        } => {
            let pass = resolve_cli_passphrase(passphrase)?;
            let vault_path = workspace.join(WORKSPACE_META_DIR).join(VAULT_FILENAME);
            if vault_path.is_file() {
                return Err(format!("vault already exists at {}", vault_path.display()));
            }
            let vault =
                EncryptedVault::create(&pass, KdfParams::PRODUCTION).map_err(|e| e.to_string())?;
            vault.save(&vault_path).map_err(|e| e.to_string())?;
            println!("Initialized encrypted vault at {}", vault_path.display());
            Ok(())
        }
        VaultSubcommand::Set {
            key,
            value,
            workspace,
            passphrase,
        } => {
            let pass = resolve_cli_passphrase(passphrase)?;
            let vault_path = workspace.join(WORKSPACE_META_DIR).join(VAULT_FILENAME);
            let mut vault = if vault_path.is_file() {
                EncryptedVault::open(&vault_path, &pass).map_err(|e| e.to_string())?
            } else {
                EncryptedVault::create(&pass, KdfParams::PRODUCTION).map_err(|e| e.to_string())?
            };
            let secret_val = SecretString::new(value);
            vault
                .set(key.trim(), &secret_val)
                .map_err(|e| e.to_string())?;
            vault.save(&vault_path).map_err(|e| e.to_string())?;
            println!("Stored secret `{}` in {}", key.trim(), vault_path.display());
            Ok(())
        }
        VaultSubcommand::List {
            workspace,
            passphrase,
        } => {
            let pass = resolve_cli_passphrase(passphrase)?;
            let vault_path = workspace.join(WORKSPACE_META_DIR).join(VAULT_FILENAME);
            let vault = EncryptedVault::open(&vault_path, &pass).map_err(|e| e.to_string())?;
            let keys = vault.keys();
            if keys.is_empty() {
                println!("(vault is empty)");
            } else {
                for key in keys {
                    println!("{key}");
                }
            }
            Ok(())
        }
        VaultSubcommand::Delete {
            key,
            workspace,
            passphrase,
        } => {
            let pass = resolve_cli_passphrase(passphrase)?;
            let vault_path = workspace.join(WORKSPACE_META_DIR).join(VAULT_FILENAME);
            let mut vault = EncryptedVault::open(&vault_path, &pass).map_err(|e| e.to_string())?;
            if vault.remove(key.trim()) {
                vault.save(&vault_path).map_err(|e| e.to_string())?;
                println!("Deleted secret `{}`", key.trim());
            } else {
                println!("Secret `{}` was not present", key.trim());
            }
            Ok(())
        }
        VaultSubcommand::Rotate {
            workspace,
            passphrase,
            new_passphrase,
        } => {
            let old_pass = resolve_cli_passphrase(passphrase)?;
            let new_pass = SecretString::new(new_passphrase);
            if new_pass.trim().is_empty() {
                return Err("new passphrase must not be empty".to_owned());
            }
            let vault_path = workspace.join(WORKSPACE_META_DIR).join(VAULT_FILENAME);
            let old_vault =
                EncryptedVault::open(&vault_path, &old_pass).map_err(|e| e.to_string())?;
            let mut new_vault = EncryptedVault::create(&new_pass, KdfParams::PRODUCTION)
                .map_err(|e| e.to_string())?;
            for key in old_vault.keys() {
                if let Some(val) = old_vault.get(&key).map_err(|e| e.to_string())? {
                    new_vault.set(&key, &val).map_err(|e| e.to_string())?;
                }
            }
            new_vault.save(&vault_path).map_err(|e| e.to_string())?;
            println!(
                "Rotated vault passphrase ({} secret(s) re-encrypted)",
                new_vault.keys().len()
            );
            Ok(())
        }
    }
}

fn collect_bundle_dir(
    base: &Path,
    dir: &Path,
    out: &mut std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let ft = entry.file_type().map_err(|e| e.to_string())?;
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            collect_bundle_dir(base, &path, out)?;
        } else if ft.is_file()
            && let Ok(text) = fs::read_to_string(&path)
        {
            let rel = path.strip_prefix(base).map_err(|e| e.to_string())?;
            let posix = normalize_posix_rel_path(rel).map_err(|e| e.to_string())?;
            out.insert(posix, text);
        }
    }
    Ok(())
}

#[allow(clippy::too_many_lines)]
fn run_bundle(action: BundleSubcommand) -> Result<(), String> {
    match action {
        BundleSubcommand::Export {
            workspace,
            out,
            include_encrypted_vault,
        } => {
            let ws_file = workspace.join(WORKSPACE_META_DIR).join("workspace.yaml");
            let ws_cfg: WorkspaceConfig = if ws_file.is_file() {
                read_yaml(&ws_file).map_err(|e| e.to_string())?
            } else {
                WorkspaceConfig::new("Radome Workspace")
            };
            let policy_path = workspace
                .join(WORKSPACE_META_DIR)
                .join(TEAM_POLICY_FILENAME);
            let team_policy: Option<TeamPolicy> = if policy_path.is_file() {
                Some(read_yaml(&policy_path).map_err(|e| e.to_string())?)
            } else {
                None
            };

            let mut environments = std::collections::BTreeMap::new();
            let envs_dir = workspace.join("environments");
            if envs_dir.is_dir() {
                for entry in fs::read_dir(&envs_dir).map_err(|e| e.to_string())? {
                    let entry = entry.map_err(|e| e.to_string())?;
                    let path = entry.path();
                    if entry.file_type().is_ok_and(|ft| ft.is_file())
                        && path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                            e.eq_ignore_ascii_case("yaml") || e.eq_ignore_ascii_case("yml")
                        })
                    {
                        let mut env_file: EnvironmentFile =
                            read_yaml(&path).map_err(|e| e.to_string())?;
                        for (k, v) in &mut env_file.variables {
                            let safe = v.trim().is_empty()
                                || v.trim().starts_with("$secret:")
                                || (v.contains("{{") && v.contains("}}"));
                            if !safe && looks_like_secret_key(k) {
                                *v = format!("$secret:{}", k.to_ascii_uppercase());
                            }
                        }
                        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                            environments.insert(name.to_owned(), env_file);
                        }
                    }
                }
            }

            let mut collections = std::collections::BTreeMap::new();
            collect_bundle_dir(
                &workspace.join("collections"),
                &workspace.join("collections"),
                &mut collections,
            )?;
            let mut specs = std::collections::BTreeMap::new();
            collect_bundle_dir(
                &workspace.join("specs"),
                &workspace.join("specs"),
                &mut specs,
            )?;

            let encrypted_vault_json = if include_encrypted_vault {
                let vp = workspace.join(WORKSPACE_META_DIR).join(VAULT_FILENAME);
                if vp.is_file() {
                    Some(fs::read_to_string(&vp).map_err(|e| e.to_string())?)
                } else {
                    None
                }
            } else {
                None
            };

            let payload = serde_json::json!({
                "bundleVersion": 1,
                "exportedAt": "cli-export",
                "workspaceName": ws_cfg.name,
                "aiPolicy": ws_cfg.ai_policy,
                "teamPolicy": team_policy,
                "environments": environments,
                "collections": collections,
                "specs": specs,
                "encryptedVaultJson": encrypted_vault_json,
            });
            let pretty = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
            fs::write(&out, format!("{pretty}\n")).map_err(|e| e.to_string())?;
            println!(
                "Exported team bundle ({} collection file(s), {} environment(s)) to {}",
                collections.len(),
                environments.len(),
                out.display()
            );
            Ok(())
        }
        BundleSubcommand::Import {
            bundle_file,
            workspace,
            overwrite,
        } => {
            let raw = fs::read_to_string(&bundle_file).map_err(|e| e.to_string())?;
            let val: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
            if val.get("bundleVersion").and_then(serde_json::Value::as_u64) != Some(1) {
                return Err("unsupported bundleVersion".to_owned());
            }
            if !workspace
                .join(WORKSPACE_META_DIR)
                .join("workspace.yaml")
                .is_file()
            {
                let name = val
                    .get("workspaceName")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("Imported Workspace");
                init_workspace_dir(&workspace, name).map_err(|e| e.to_string())?;
            }
            let mut imported = 0usize;
            if let Some(policy_val) = val.get("teamPolicy").filter(|v| !v.is_null()) {
                let policy: TeamPolicy =
                    serde_json::from_value(policy_val.clone()).map_err(|e| e.to_string())?;
                let p = workspace
                    .join(WORKSPACE_META_DIR)
                    .join(TEAM_POLICY_FILENAME);
                if overwrite || !p.exists() {
                    write_yaml_lf(&p, &policy).map_err(|e| e.to_string())?;
                }
            }
            if let Some(envs) = val
                .get("environments")
                .and_then(serde_json::Value::as_object)
            {
                for (name, ev) in envs {
                    let safe =
                        normalize_posix_rel_path(Path::new(name)).map_err(|e| e.to_string())?;
                    let target =
                        resolve_workspace_rel_path(&workspace, &format!("environments/{safe}"))
                            .map_err(|e| e.to_string())?;
                    if overwrite || !target.exists() {
                        let env_file: EnvironmentFile =
                            serde_json::from_value(ev.clone()).map_err(|e| e.to_string())?;
                        write_yaml_lf(&target, &env_file).map_err(|e| e.to_string())?;
                        imported += 1;
                    }
                }
            }
            for (section, dir_prefix) in [("collections", "collections"), ("specs", "specs")] {
                if let Some(map) = val.get(section).and_then(serde_json::Value::as_object) {
                    for (rel, content) in map {
                        let Some(text) = content.as_str() else {
                            continue;
                        };
                        let safe =
                            normalize_posix_rel_path(Path::new(rel)).map_err(|e| e.to_string())?;
                        let target =
                            resolve_workspace_rel_path(&workspace, &format!("{dir_prefix}/{safe}"))
                                .map_err(|e| e.to_string())?;
                        if overwrite || !target.exists() {
                            if let Some(parent) = target.parent() {
                                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                            }
                            fs::write(&target, text).map_err(|e| e.to_string())?;
                            imported += 1;
                        }
                    }
                }
            }
            if let Some(vault_json) = val
                .get("encryptedVaultJson")
                .and_then(serde_json::Value::as_str)
            {
                let vp = workspace.join(WORKSPACE_META_DIR).join(VAULT_FILENAME);
                if overwrite || !vp.exists() {
                    fs::write(&vp, vault_json).map_err(|e| e.to_string())?;
                }
            }
            println!(
                "Imported team bundle ({imported} file(s)) into {}",
                workspace.display()
            );
            Ok(())
        }
    }
}

fn slugify_cli_segment(raw: &str) -> String {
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
        if out.len() >= 40 {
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

fn run_migrate(
    file: &Path,
    workspace: &Path,
    format: CliImportFormat,
    target_folder: Option<&str>,
    dry_run: bool,
) -> Result<(), String> {
    let raw = fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let compat_fmt = match format {
        CliImportFormat::Auto => ImportFormat::Auto,
        CliImportFormat::Curl => ImportFormat::Curl,
        CliImportFormat::Insomnia => ImportFormat::InsomniaV4,
        CliImportFormat::InsomniaV5 => ImportFormat::InsomniaV5,
        CliImportFormat::Postman => ImportFormat::PostmanV21,
        CliImportFormat::PostmanEnv => ImportFormat::PostmanEnvironment,
        CliImportFormat::Bruno => ImportFormat::Bruno,
        CliImportFormat::Openapi => ImportFormat::OpenApi3,
        CliImportFormat::Har => ImportFormat::Har12,
    };
    let bundle = parse_migration_bundle(compat_fmt, &raw).map_err(|e| e.to_string())?;

    println!(
        "Detected format: {:?} ({} request(s), {} environment(s), {} detected secret(s))",
        bundle.detected_format,
        bundle.requests.len(),
        bundle.environments.len(),
        bundle.detected_secrets.len()
    );
    if !bundle.detected_secrets.is_empty() {
        let names: Vec<&str> = bundle
            .detected_secrets
            .iter()
            .map(|s| s.key.as_str())
            .collect();
        println!(
            "Detected secret keys (replaced with placeholders): {}",
            names.join(", ")
        );
    }
    if dry_run {
        println!("Dry-run complete (no files written).");
        return Ok(());
    }

    if !workspace
        .join(WORKSPACE_META_DIR)
        .join("workspace.yaml")
        .is_file()
    {
        init_workspace_dir(
            workspace,
            bundle
                .source_name
                .as_deref()
                .unwrap_or("Migrated Workspace"),
        )
        .map_err(|e| e.to_string())?;
    }

    for (idx, migrated) in bundle.requests.iter().enumerate() {
        let mut parts = vec!["collections".to_owned()];
        if let Some(tf) = target_folder.map(str::trim).filter(|s| !s.is_empty()) {
            let clean = normalize_posix_rel_path(Path::new(tf)).map_err(|e| e.to_string())?;
            for seg in clean.split('/').filter(|s| !s.is_empty()) {
                parts.push(slugify_cli_segment(seg));
            }
        }
        for folder in &migrated.folder_path {
            parts.push(slugify_cli_segment(folder));
        }
        parts.push(format!(
            "{:02}_{}.req.yaml",
            idx + 1,
            slugify_cli_segment(&migrated.spec.name)
        ));
        let rel = parts.join("/");
        let target = resolve_workspace_rel_path(workspace, &rel).map_err(|e| e.to_string())?;
        write_yaml_lf(&target, &migrated.spec).map_err(|e| e.to_string())?;
    }

    for env in &bundle.environments {
        let rel = format!("environments/{}.yaml", slugify_cli_segment(&env.name));
        let target = resolve_workspace_rel_path(workspace, &rel).map_err(|e| e.to_string())?;
        write_yaml_lf(&target, env).map_err(|e| e.to_string())?;
    }

    println!(
        "Migrated {} request(s) and {} environment(s) into {}",
        bundle.requests.len(),
        bundle.environments.len(),
        workspace.display()
    );
    Ok(())
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        // XML 1.0 forbids most C0 control characters as well as U+FFFE/U+FFFF;
        // tab, LF and CR remain valid and are preserved.
        if matches!(
            ch,
            '\u{0}'..='\u{8}'
                | '\u{B}'
                | '\u{C}'
                | '\u{E}'..='\u{1F}'
                | '\u{FFFE}'
                | '\u{FFFF}'
        ) {
            out.push('\u{FFFD}');
            continue;
        }
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spill_dir_is_unique_unpredictable_and_cleaned_up_on_drop() {
        let dir_a = SpillTempDir::create().unwrap();
        let dir_b = SpillTempDir::create().unwrap();
        let path_a = dir_a.path().to_path_buf();
        let path_b = dir_b.path().to_path_buf();

        assert_ne!(path_a, path_b);
        assert!(path_a.starts_with(std::env::temp_dir()));
        assert!(path_a.is_dir());
        assert_ne!(
            path_a.file_name().and_then(|n| n.to_str()),
            Some(format!("radome-cli-spill-{}", std::process::id()).as_str())
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(&path_a).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }

        drop(dir_a);
        drop(dir_b);
        assert!(!path_a.exists());
        assert!(!path_b.exists());
    }

    #[test]
    fn junit_xml_filters_xml_1_0_invalid_control_characters() {
        let escaped = xml_escape("ok\t\n\r &<>\" \u{0000}\u{0001}\u{001F}\u{FFFE}\u{FFFF} tail");
        assert!(escaped.contains("ok\t\n\r &amp;&lt;&gt;&quot;"));
        for invalid in ['\u{0000}', '\u{0001}', '\u{001F}', '\u{FFFE}', '\u{FFFF}'] {
            assert!(
                !escaped.contains(invalid),
                "raw invalid XML char leaked: {invalid:?}"
            );
        }
        assert_eq!(escaped.matches('\u{FFFD}').count(), 5);
        assert!(escaped.ends_with(" tail"));

        let cases = vec![
            CaseReport {
                name: "bad\u{0001}name".to_owned(),
                file: "01_bad.req.yaml".to_owned(),
                passed: true,
                status: Some(200),
                duration_ms: 12.0,
                failures: Vec::new(),
            },
            CaseReport {
                name: "nul\u{0000}fail".to_owned(),
                file: "02_fail.req.yaml".to_owned(),
                passed: false,
                status: None,
                duration_ms: 0.0,
                failures: vec!["boom\u{0001}\u{0000}".to_owned()],
            },
        ];
        let xml = render_junit_xml(&cases, 1);
        assert!(!xml.contains('\u{0000}'));
        assert!(!xml.contains('\u{0001}'));
        assert!(xml.contains('\u{FFFD}'));
        assert!(xml.contains("tests=\"2\" failures=\"1\""));
        assert!(xml.contains("bad\u{FFFD}name"));
    }
}
