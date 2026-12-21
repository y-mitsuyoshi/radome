use std::collections::BTreeMap;
use std::fs;
use std::process::Command;

use radome_mock::{MockRoute, MockServerConfig, spawn_mock_server};

fn radome_cmd() -> Command {
    Command::new(env!("CARGO_BIN_EXE_radome"))
}

#[test]
fn init_creates_workspace_files_with_lf() {
    let dir = tempfile::tempdir().unwrap();
    let output = radome_cmd()
        .arg("init")
        .arg(dir.path())
        .arg("--name")
        .arg("Demo")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "init failed: {}\nstdout: {}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let workspace_path = dir.path().join(".radome").join("workspace.yaml");
    let env_path = dir.path().join("environments").join("base.yaml");
    let workspace = fs::read_to_string(&workspace_path).unwrap();
    let base_env = fs::read_to_string(&env_path).unwrap();

    assert!(
        workspace.contains("name: Demo"),
        "workspace.yaml missing name: {workspace}"
    );
    assert!(workspace.contains("schema_version: 1"));
    assert!(
        !workspace.contains('\r'),
        "workspace.yaml must use LF line endings"
    );
    assert!(workspace.ends_with('\n'));
    assert!(
        !base_env.contains('\r'),
        "base.yaml must use LF line endings"
    );
    assert!(base_env.ends_with('\n'));
    assert!(dir.path().join("collections").is_dir());
    assert!(dir.path().join("specs").is_dir());
}

#[test]
fn lint_invalid_openapi_exits_failure() {
    let dir = tempfile::tempdir().unwrap();
    let invalid_path = dir.path().join("invalid.yaml");
    fs::write(
        &invalid_path,
        "openapi: 2.0\ninfo:\n  title: Broken\npaths: {}\n",
    )
    .unwrap();

    let output = radome_cmd()
        .arg("lint")
        .arg(&invalid_path)
        .output()
        .unwrap();
    assert!(!output.status.success(), "invalid spec should fail lint");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("OpenAPI lint failed"),
        "unexpected stderr: {stderr}"
    );
}

#[test]
fn lint_valid_openapi_succeeds() {
    let dir = tempfile::tempdir().unwrap();
    let valid_path = dir.path().join("valid.yaml");
    fs::write(
        &valid_path,
        concat!(
            "openapi: 3.1.0\n",
            "info:\n",
            "  title: Demo API\n",
            "paths:\n",
            "  /health:\n",
            "    get:\n",
            "      operationId: getHealth\n",
            "      responses:\n",
            "        '200':\n",
            "          description: ok\n"
        ),
    )
    .unwrap();

    let output = radome_cmd().arg("lint").arg(&valid_path).output().unwrap();
    assert!(
        output.status.success(),
        "valid spec failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("OpenAPI lint passed"),
        "unexpected stdout: {stdout}"
    );
}

#[test]
fn send_rejects_malformed_header_without_network() {
    let output = radome_cmd()
        .arg("send")
        .arg("http://127.0.0.1:9/never")
        .arg("-H")
        .arg("missing-colon")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("invalid header format"),
        "unexpected stderr: {stderr}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn send_supports_data_flag_and_env_expansion() {
    let mut headers = BTreeMap::new();
    headers.insert("content-type".to_owned(), "application/json".to_owned());
    let server = spawn_mock_server(MockServerConfig {
        bind_addr: "127.0.0.1:0".to_owned(),
        artificial_latency_ms: 0,
        routes: vec![MockRoute {
            method: "POST".to_owned(),
            path: "/v1/echo".to_owned(),
            status: 201,
            headers,
            body: r#"{"created":true}"#.to_owned(),
        }],
    })
    .await
    .unwrap();

    let ws = tempfile::tempdir().unwrap();
    fs::create_dir_all(ws.path().join("environments")).unwrap();
    fs::write(
        ws.path().join("environments").join("local.yaml"),
        format!(
            "schema_version: 1\nname: local\nvariables:\n  BASE_URL: http://{}\n  ITEM: radome\n",
            server.addr()
        ),
    )
    .unwrap();

    let output = radome_cmd()
        .arg("send")
        .arg("{{ env.BASE_URL }}/v1/echo")
        .arg("-X")
        .arg("POST")
        .arg("-H")
        .arg("Content-Type: application/json")
        .arg("--data")
        .arg(r#"{"item":"{{ env.ITEM }}"}"#)
        .arg("--env")
        .arg("local")
        .arg("--workspace")
        .arg(ws.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "send failed: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let captured = server.captured_requests().await;
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0].method, "POST");
    assert_eq!(captured[0].body, r#"{"item":"radome"}"#);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[allow(clippy::too_many_lines)]
async fn run_recursively_expands_env_executes_assertions_and_quickjs_scripts() {
    let mut json_headers = BTreeMap::new();
    json_headers.insert("content-type".to_owned(), "application/json".to_owned());

    let server = spawn_mock_server(MockServerConfig {
        bind_addr: "127.0.0.1:0".to_owned(),
        artificial_latency_ms: 0,
        routes: vec![
            MockRoute {
                method: "GET".to_owned(),
                path: "/v1/token".to_owned(),
                status: 200,
                headers: json_headers.clone(),
                body: r#"{"token":"tok_abc123"}"#.to_owned(),
            },
            MockRoute {
                method: "GET".to_owned(),
                path: "/v1/profile".to_owned(),
                status: 200,
                headers: json_headers,
                body: r#"{"user":{"id":"u_1","role":"admin"}}"#.to_owned(),
            },
        ],
    })
    .await
    .unwrap();

    let ws = tempfile::tempdir().unwrap();
    let init = radome_cmd()
        .arg("init")
        .arg(ws.path())
        .arg("--name")
        .arg("RunnerTest")
        .output()
        .unwrap();
    assert!(init.status.success());

    fs::write(
        ws.path().join("environments").join("ci.yaml"),
        format!(
            "schema_version: 1\nname: ci\nvariables:\n  BASE_URL: http://{}\n",
            server.addr()
        ),
    )
    .unwrap();

    let nested = ws.path().join("collections").join("nested");
    fs::create_dir_all(&nested).unwrap();

    // First request (in collections root) runs a QuickJS script that sets `AUTH_TOKEN`
    // in runtime env and validates status.
    fs::write(
        ws.path().join("collections").join("01_login.req.yaml"),
        concat!(
            "schema_version: 1\n",
            "id: req_01\n",
            "name: Fetch Token\n",
            "protocol: http\n",
            "http:\n",
            "  method: GET\n",
            "  url: '{{ env.BASE_URL }}/v1/token'\n",
            "assertions:\n",
            "  - target: status_eq\n",
            "    expected: 200\n",
            "  - target: json_path_not_empty\n",
            "    path: '$.token'\n",
            "post_script: |\n",
            "  radome.test('token extracted', () => {\n",
            "    const tok = radome.response.json().token;\n",
            "    radome.expect(tok).toContain('tok_');\n",
            "    radome.env.set('AUTH_TOKEN', tok);\n",
            "  });\n",
        ),
    )
    .unwrap();

    // Second request (in nested subdirectory) uses `{{ env.AUTH_TOKEN }}` set by script #1.
    fs::write(
        nested.join("02_profile.req.yaml"),
        concat!(
            "schema_version: 1\n",
            "id: req_02\n",
            "name: Get Profile\n",
            "protocol: http\n",
            "http:\n",
            "  method: GET\n",
            "  url: '{{ env.BASE_URL }}/v1/profile'\n",
            "  headers:\n",
            "    - name: X-Token\n",
            "      value: '{{ env.AUTH_TOKEN }}'\n",
            "assertions:\n",
            "  - target: status_eq\n",
            "    expected: 200\n",
            "  - target: json_path_eq\n",
            "    path: '$.user.role'\n",
            "    expected: admin\n",
        ),
    )
    .unwrap();

    // Verify `--format json` + `--junit` on passing collection.
    let junit_path = ws.path().join("report.xml");
    let output = radome_cmd()
        .arg("run")
        .arg(ws.path().join("collections"))
        .arg("--env")
        .arg("ci")
        .arg("--format")
        .arg("json")
        .arg("--junit")
        .arg(&junit_path)
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "run failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["total"], 2);
    assert_eq!(report["passed"], 2);
    assert_eq!(report["failed"], 0);

    let xml = fs::read_to_string(&junit_path).unwrap();
    assert!(xml.contains("tests=\"2\" failures=\"0\""));

    // Add a failing assertion in a nested request and verify non-zero exit code + JUnit output.
    fs::write(
        nested.join("03_fail.req.yaml"),
        concat!(
            "schema_version: 1\n",
            "id: req_03\n",
            "name: Expect Wrong Status\n",
            "protocol: http\n",
            "http:\n",
            "  method: GET\n",
            "  url: '{{ env.BASE_URL }}/v1/profile'\n",
            "assertions:\n",
            "  - target: status_eq\n",
            "    expected: 204\n",
        ),
    )
    .unwrap();

    let fail_output = radome_cmd()
        .arg("run")
        .arg(ws.path().join("collections"))
        .arg("--env")
        .arg("ci")
        .arg("--format")
        .arg("junit")
        .output()
        .unwrap();

    assert!(!fail_output.status.success());
    assert_eq!(fail_output.status.code(), Some(1));
    let fail_stdout = String::from_utf8_lossy(&fail_output.stdout);
    assert!(fail_stdout.contains("tests=\"3\" failures=\"1\""));
    assert!(fail_stdout.contains("assertion failed"));
}

#[test]
fn mock_subcommand_help_exposes_spec_and_port_flags() {
    let output = radome_cmd().arg("mock").arg("--help").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--spec"));
    assert!(stdout.contains("--port"));
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_skips_directory_symlink_loops_without_infinite_recursion() {
    let server = spawn_mock_server(MockServerConfig {
        bind_addr: "127.0.0.1:0".to_owned(),
        artificial_latency_ms: 0,
        routes: vec![MockRoute {
            method: "GET".to_owned(),
            path: "/ok".to_owned(),
            status: 200,
            headers: BTreeMap::new(),
            body: "ok".to_owned(),
        }],
    })
    .await
    .unwrap();

    let dir = tempfile::tempdir().unwrap();
    let collections = dir.path().join("collections");
    fs::create_dir_all(&collections).unwrap();
    fs::write(
        collections.join("01_ok.req.yaml"),
        format!(
            "schema_version: 1\nid: req_ok\nname: Simple Ok\nprotocol: http\nhttp:\n  method: GET\n  url: http://{}/ok\n",
            server.addr()
        ),
    )
    .unwrap();

    // Create a self-referential symlink cycle inside collections/.
    std::os::unix::fs::symlink(&collections, collections.join("cycle")).unwrap();

    let output = radome_cmd()
        .arg("run")
        .arg(&collections)
        .arg("--format")
        .arg("json")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "run failed on symlink cycle: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["total"], 1);
    assert_eq!(report["passed"], 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_continues_after_invalid_req_file_and_emits_reports() {
    let server = spawn_mock_server(MockServerConfig {
        bind_addr: "127.0.0.1:0".to_owned(),
        artificial_latency_ms: 0,
        routes: vec![MockRoute {
            method: "GET".to_owned(),
            path: "/ok".to_owned(),
            status: 200,
            headers: BTreeMap::new(),
            body: "ok".to_owned(),
        }],
    })
    .await
    .unwrap();

    let dir = tempfile::tempdir().unwrap();
    let collections = dir.path().join("collections");
    fs::create_dir_all(&collections).unwrap();
    let valid_body = |id: &str, name: &str| {
        format!(
            "schema_version: 1\nid: {id}\nname: {name}\nprotocol: http\nhttp:\n  method: GET\n  url: http://{}/ok\n",
            server.addr()
        )
    };
    fs::write(
        collections.join("01_ok.req.yaml"),
        valid_body("req_01", "First Ok"),
    )
    .unwrap();
    fs::write(
        collections.join("02_bad.req.yaml"),
        "schema_version: 1\nname: [unterminated\nprotocol: http\nhttp: {}\n",
    )
    .unwrap();
    fs::write(
        collections.join("03_after_ok.req.yaml"),
        valid_body("req_03", "Third Ok"),
    )
    .unwrap();

    let junit_path = dir.path().join("report.xml");
    let output = radome_cmd()
        .arg("run")
        .arg(&collections)
        .arg("--format")
        .arg("json")
        .arg("--junit")
        .arg(&junit_path)
        .output()
        .unwrap();

    assert!(!output.status.success(), "invalid file should fail the run");
    assert_eq!(output.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|err| {
        panic!(
            "stdout is not valid JSON: {err}\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    assert_eq!(report["total"], 3);
    assert_eq!(report["passed"], 2);
    assert_eq!(report["failed"], 1);
    let failed_case = report["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["passed"].as_bool() == Some(false))
        .expect("failed case missing from report");
    assert!(
        failed_case["failures"]
            .as_array()
            .unwrap()
            .iter()
            .any(|msg| msg.as_str().is_some_and(|m| !m.is_empty())),
        "failed case should carry an error message"
    );

    let xml = fs::read_to_string(&junit_path).expect("junit report should be written");
    assert!(xml.contains("tests=\"3\" failures=\"1\""));
    assert!(xml.contains("First Ok"));
    assert!(xml.contains("Third Ok"));

    let captured = server.captured_requests().await;
    assert_eq!(captured.len(), 2, "both valid requests should execute");
    assert!(captured.iter().all(|req| req.path == "/ok"));
}

fn write_bundle_fixture_file(path: &std::path::Path, content: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, content)
}

fn b64_zero_bytes(n: usize) -> String {
    let mut out = "A".repeat((n * 4).div_ceil(3));
    while !out.len().is_multiple_of(4) {
        out.push('=');
    }
    out
}

fn sample_vault_json(entries: &str) -> String {
    format!(
        concat!(
            "{{\n",
            "  \"version\": 1,\n",
            "  \"kdf\": {{ \"memory_kib\": 1024, \"iterations\": 1, \"parallelism\": 1 }},\n",
            "  \"salt_b64\": \"{}\",\n",
            "  \"wrapped_dek_nonce_b64\": \"{}\",\n",
            "  \"wrapped_dek_b64\": \"{}\",\n",
            "  \"entries\": {{{}}}\n",
            "}}\n"
        ),
        b64_zero_bytes(16),
        b64_zero_bytes(24),
        b64_zero_bytes(48),
        entries,
    )
}

#[test]
#[allow(clippy::too_many_lines)]
fn export_import_bundle_roundtrip_with_optional_vault() {
    // Help flags are exposed by clap.
    let help = radome_cmd()
        .arg("export-bundle")
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    let help_stdout = String::from_utf8_lossy(&help.stdout);
    for flag in ["--workspace", "--out", "--include-vault"] {
        assert!(
            help_stdout.contains(flag),
            "missing {flag} in export-bundle help: {help_stdout}"
        );
    }
    let help_import = radome_cmd()
        .arg("import-bundle")
        .arg("--help")
        .output()
        .unwrap();
    assert!(help_import.status.success());
    let import_stdout = String::from_utf8_lossy(&help_import.stdout);
    for flag in [
        "--workspace",
        "--input",
        "--include-vault",
        "--overwrite-vault",
    ] {
        assert!(
            import_stdout.contains(flag),
            "missing {flag} in import-bundle help: {import_stdout}"
        );
    }

    let src_dir = tempfile::tempdir().unwrap();
    let init = radome_cmd()
        .arg("init")
        .arg(src_dir.path())
        .arg("--name")
        .arg("TeamShare")
        .output()
        .unwrap();
    assert!(init.status.success());

    write_bundle_fixture_file(
        &src_dir.path().join("environments/dev.yaml"),
        "schema_version: 1\nname: dev\nvariables:\n  BASE_URL: http://localhost:4010\n",
    )
    .unwrap();
    write_bundle_fixture_file(
        &src_dir.path().join("collections/users/01_login.req.yaml"),
        "schema_version: 1\nid: req_01\nname: Login\nprotocol: http\n",
    )
    .unwrap();
    write_bundle_fixture_file(
        &src_dir.path().join("specs/api.proto"),
        "syntax = \"proto3\";\n",
    )
    .unwrap();
    let vault_v1 = sample_vault_json("");
    let vault_path = src_dir.path().join(".radome/secrets.vault.enc");
    write_bundle_fixture_file(&vault_path, &vault_v1).unwrap();

    let out_dir = tempfile::tempdir().unwrap();
    let bundle_no_vault = out_dir.path().join("bundle-novault.json");
    let export_plain = radome_cmd()
        .arg("export-bundle")
        .arg("--workspace")
        .arg(src_dir.path())
        .arg("--out")
        .arg(&bundle_no_vault)
        .output()
        .unwrap();
    assert!(
        export_plain.status.success(),
        "export failed: {}",
        String::from_utf8_lossy(&export_plain.stderr)
    );
    let export_plain_stdout = String::from_utf8_lossy(&export_plain.stdout);
    assert!(
        export_plain_stdout.contains("Exported 5 files"),
        "unexpected stdout: {export_plain_stdout}"
    );
    assert!(export_plain_stdout.contains("vault: excluded"));

    let bundle_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&bundle_no_vault).unwrap()).unwrap();
    assert_eq!(bundle_json["format"], "radome-team-bundle");
    assert_eq!(bundle_json["version"], 1);
    assert_eq!(bundle_json["vault"]["included"], false);
    assert!(bundle_json["vault"].get("content").is_none());

    // Import into a fresh empty directory without vault flags.
    let dst_plain = tempfile::tempdir().unwrap();
    let import_plain = radome_cmd()
        .arg("import-bundle")
        .arg("--workspace")
        .arg(dst_plain.path())
        .arg("--input")
        .arg(&bundle_no_vault)
        .output()
        .unwrap();
    assert!(
        import_plain.status.success(),
        "import failed: {}",
        String::from_utf8_lossy(&import_plain.stderr)
    );
    let import_plain_stdout = String::from_utf8_lossy(&import_plain.stdout);
    assert!(
        import_plain_stdout.contains("Imported 5 files"),
        "unexpected stdout: {import_plain_stdout}"
    );
    for rel in [
        ".radome/workspace.yaml",
        "collections/users/01_login.req.yaml",
        "environments/base.yaml",
        "environments/dev.yaml",
        "specs/api.proto",
    ] {
        assert_eq!(
            fs::read_to_string(dst_plain.path().join(rel)).unwrap(),
            fs::read_to_string(src_dir.path().join(rel)).unwrap(),
            "content mismatch for {rel}"
        );
    }
    assert!(!dst_plain.path().join(".radome/secrets.vault.enc").exists());

    // Export including the encrypted vault.
    let bundle_with_vault = out_dir.path().join("bundle-with-vault.json");
    let export_vault = radome_cmd()
        .arg("export-bundle")
        .arg("--workspace")
        .arg(src_dir.path())
        .arg("--out")
        .arg(&bundle_with_vault)
        .arg("--include-vault")
        .output()
        .unwrap();
    assert!(
        export_vault.status.success(),
        "export with vault failed: {}",
        String::from_utf8_lossy(&export_vault.stderr)
    );
    assert!(
        String::from_utf8_lossy(&export_vault.stdout).contains("vault: included"),
        "unexpected stdout: {}",
        String::from_utf8_lossy(&export_vault.stdout)
    );

    // Import including the vault into a fresh directory.
    let dst_vault = tempfile::tempdir().unwrap();
    let import_vault = radome_cmd()
        .arg("import-bundle")
        .arg("--workspace")
        .arg(dst_vault.path())
        .arg("--input")
        .arg(&bundle_with_vault)
        .arg("--include-vault")
        .output()
        .unwrap();
    assert!(
        import_vault.status.success(),
        "import with vault failed: {}",
        String::from_utf8_lossy(&import_vault.stderr)
    );
    assert!(
        String::from_utf8_lossy(&import_vault.stdout).contains("vault: imported"),
        "unexpected stdout: {}",
        String::from_utf8_lossy(&import_vault.stdout)
    );
    let dst_vault_path = dst_vault.path().join(".radome/secrets.vault.enc");
    assert_eq!(fs::read_to_string(&dst_vault_path).unwrap(), vault_v1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(&dst_vault_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    // New vault content: existing vault is skipped without --overwrite-vault, replaced with it.
    let vault_v2 = sample_vault_json(" ");
    assert_ne!(vault_v1, vault_v2);
    write_bundle_fixture_file(&vault_path, &vault_v2).unwrap();
    let bundle_v2 = out_dir.path().join("bundle-v2.json");
    let export_v2 = radome_cmd()
        .arg("export-bundle")
        .arg("--workspace")
        .arg(src_dir.path())
        .arg("--out")
        .arg(&bundle_v2)
        .arg("--include-vault")
        .output()
        .unwrap();
    assert!(export_v2.status.success());

    let skip = radome_cmd()
        .arg("import-bundle")
        .arg("--workspace")
        .arg(dst_vault.path())
        .arg("--input")
        .arg(&bundle_v2)
        .arg("--include-vault")
        .output()
        .unwrap();
    assert!(
        skip.status.success(),
        "skip import failed: {}",
        String::from_utf8_lossy(&skip.stderr)
    );
    assert!(
        String::from_utf8_lossy(&skip.stdout).contains("vault: skipped (existing)"),
        "unexpected stdout: {}",
        String::from_utf8_lossy(&skip.stdout)
    );
    assert_eq!(fs::read_to_string(&dst_vault_path).unwrap(), vault_v1);

    let overwrite = radome_cmd()
        .arg("import-bundle")
        .arg("--workspace")
        .arg(dst_vault.path())
        .arg("--input")
        .arg(&bundle_v2)
        .arg("--include-vault")
        .arg("--overwrite-vault")
        .output()
        .unwrap();
    assert!(
        overwrite.status.success(),
        "overwrite import failed: {}",
        String::from_utf8_lossy(&overwrite.stderr)
    );
    assert!(String::from_utf8_lossy(&overwrite.stdout).contains("vault: imported"));
    assert_eq!(fs::read_to_string(&dst_vault_path).unwrap(), vault_v2);
}

#[test]
fn bundle_subcommands_report_errors_without_writing_files() {
    let dir = tempfile::tempdir().unwrap();

    // Export from a missing workspace fails.
    let missing_out = dir.path().join("missing.json");
    let missing_ws = dir.path().join("no-such-workspace");
    let export_missing = radome_cmd()
        .arg("export-bundle")
        .arg("--workspace")
        .arg(&missing_ws)
        .arg("--out")
        .arg(&missing_out)
        .output()
        .unwrap();
    assert!(!export_missing.status.success());
    assert_eq!(export_missing.status.code(), Some(1));
    assert!(!missing_out.exists());
    assert!(!String::from_utf8_lossy(&export_missing.stderr).is_empty());

    // Export including vault from a workspace without a vault fails.
    let ws = tempfile::tempdir().unwrap();
    let init = radome_cmd().arg("init").arg(ws.path()).output().unwrap();
    assert!(init.status.success());
    let no_vault_out = dir.path().join("no-vault.json");
    let export_no_vault = radome_cmd()
        .arg("export-bundle")
        .arg("--workspace")
        .arg(ws.path())
        .arg("--out")
        .arg(&no_vault_out)
        .arg("--include-vault")
        .output()
        .unwrap();
    assert!(!export_no_vault.status.success());
    assert_eq!(export_no_vault.status.code(), Some(1));
    assert!(!no_vault_out.exists());

    // Export refuses an existing directory as the output path.
    let export_dir = radome_cmd()
        .arg("export-bundle")
        .arg("--workspace")
        .arg(ws.path())
        .arg("--out")
        .arg(dir.path())
        .output()
        .unwrap();
    assert!(!export_dir.status.success());

    // Import from a missing input file fails.
    let dst = tempfile::tempdir().unwrap();
    let import_missing = radome_cmd()
        .arg("import-bundle")
        .arg("--workspace")
        .arg(dst.path())
        .arg("--input")
        .arg(dir.path().join("does-not-exist.json"))
        .output()
        .unwrap();
    assert!(!import_missing.status.success());
    assert_eq!(import_missing.status.code(), Some(1));

    // Import from malformed JSON fails without writing anything.
    let malformed = dir.path().join("malformed.json");
    fs::write(&malformed, "{ not valid json").unwrap();
    let import_malformed = radome_cmd()
        .arg("import-bundle")
        .arg("--workspace")
        .arg(dst.path())
        .arg("--input")
        .arg(&malformed)
        .output()
        .unwrap();
    assert!(!import_malformed.status.success());
    assert_eq!(fs::read_dir(dst.path()).unwrap().count(), 0);

    // Importing a bundle with a traversal path is rejected before writing.
    let traversal = dir.path().join("traversal.json");
    fs::write(
        &traversal,
        r#"{"format":"radome-team-bundle","version":1,"exported_at":"2026-12-21T00:00:00Z","files":[{"path":"collections/../../evil.yaml","content":"x\n"}],"vault":{"included":false}}"#,
    )
    .unwrap();
    let import_traversal = radome_cmd()
        .arg("import-bundle")
        .arg("--workspace")
        .arg(dst.path())
        .arg("--input")
        .arg(&traversal)
        .output()
        .unwrap();
    assert!(!import_traversal.status.success());
    assert_eq!(import_traversal.status.code(), Some(1));
    assert_eq!(fs::read_dir(dst.path()).unwrap().count(), 0);
    assert!(!dir.path().join("evil.yaml").exists());
}
