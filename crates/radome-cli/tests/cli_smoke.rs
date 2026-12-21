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

#[test]
#[allow(clippy::too_many_lines)]
fn cli_vault_bundle_migrate_and_swift_kotlin_snippets_work() {
    let ws = tempfile::tempdir().unwrap();
    let init = radome_cmd()
        .args(["init", "--name", "CliParity"])
        .arg(ws.path())
        .output()
        .unwrap();
    assert!(init.status.success());

    // 1. Vault init -> set -> list -> rotate -> delete
    let v_init = radome_cmd()
        .args(["vault", "init", "--workspace"])
        .arg(ws.path())
        .args(["--passphrase", "pass-one"])
        .output()
        .unwrap();
    assert!(
        v_init.status.success(),
        "vault init failed: {}",
        String::from_utf8_lossy(&v_init.stderr)
    );

    let v_set = radome_cmd()
        .args([
            "vault",
            "set",
            "API_TOKEN",
            "cli_secret_value_888",
            "--workspace",
        ])
        .arg(ws.path())
        .args(["--passphrase", "pass-one"])
        .output()
        .unwrap();
    assert!(v_set.status.success());

    let v_list = radome_cmd()
        .args(["vault", "list", "--workspace"])
        .arg(ws.path())
        .args(["--passphrase", "pass-one"])
        .output()
        .unwrap();
    assert!(v_list.status.success());
    let list_stdout = String::from_utf8_lossy(&v_list.stdout);
    assert!(list_stdout.contains("API_TOKEN"));
    assert!(!list_stdout.contains("cli_secret_value_888"));

    let v_rot = radome_cmd()
        .args(["vault", "rotate", "--workspace"])
        .arg(ws.path())
        .args(["--passphrase", "pass-one", "--new-passphrase", "pass-two"])
        .output()
        .unwrap();
    assert!(v_rot.status.success());

    // 2. Migrate Postman JSON (dry-run + live apply)
    let pm_file = ws.path().join("pm.json");
    fs::write(
        &pm_file,
        r#"{
          "info": { "name": "Mobile", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
          "variable": [
            { "key": "baseUrl", "value": "https://api.mobile.test" },
            { "key": "apiKey", "value": "pm_raw_secret_777", "type": "secret" }
          ],
          "item": [
            {
              "name": "Users",
              "item": [
                {
                  "name": "Get Me",
                  "request": {
                    "method": "GET",
                    "url": "{{baseUrl}}/me",
                    "header": [{ "key": "Authorization", "value": "Bearer {{apiKey}}" }]
                  }
                }
              ]
            }
          ]
        }"#,
    )
    .unwrap();

    let mig_dry = radome_cmd()
        .arg("migrate")
        .arg(&pm_file)
        .arg("--workspace")
        .arg(ws.path())
        .arg("--dry-run")
        .output()
        .unwrap();
    assert!(mig_dry.status.success());

    let mig_apply = radome_cmd()
        .arg("migrate")
        .arg(&pm_file)
        .arg("--workspace")
        .arg(ws.path())
        .output()
        .unwrap();
    assert!(
        mig_apply.status.success(),
        "migrate failed: {}",
        String::from_utf8_lossy(&mig_apply.stderr)
    );

    // 3. Bundle export -> verify zero plaintext secrets -> import into second workspace
    let bundle_path = ws.path().join("team-bundle.json");
    let b_exp = radome_cmd()
        .args(["bundle", "export", "--workspace"])
        .arg(ws.path())
        .arg("--out")
        .arg(&bundle_path)
        .arg("--include-encrypted-vault")
        .output()
        .unwrap();
    assert!(b_exp.status.success());
    let bundle_text = fs::read_to_string(&bundle_path).unwrap();
    assert!(!bundle_text.contains("cli_secret_value_888"));
    assert!(!bundle_text.contains("pm_raw_secret_777"));

    let ws2 = tempfile::tempdir().unwrap();
    let b_imp = radome_cmd()
        .args(["bundle", "import"])
        .arg(&bundle_path)
        .arg("--workspace")
        .arg(ws2.path())
        .arg("--overwrite")
        .output()
        .unwrap();
    assert!(b_imp.status.success());
    assert!(
        ws2.path()
            .join(".radome")
            .join("secrets.vault.enc")
            .is_file()
    );

    // 4. Swift & Kotlin snippets with secret masking
    let req_file = ws
        .path()
        .join("collections")
        .join("users")
        .join("01_get_me.req.yaml");
    let swift = radome_cmd()
        .args(["snippet", "swift"])
        .arg(&req_file)
        .output()
        .unwrap();
    assert!(swift.status.success());
    let swift_out = String::from_utf8_lossy(&swift.stdout);
    assert!(swift_out.contains("URLSession"));
    assert!(swift_out.contains("<REDACTED:AUTHORIZATION>"));

    let kotlin = radome_cmd()
        .args(["snippet", "kotlin"])
        .arg(&req_file)
        .output()
        .unwrap();
    assert!(kotlin.status.success());
    let kotlin_out = String::from_utf8_lossy(&kotlin.stdout);
    assert!(kotlin_out.contains("OkHttpClient"));
    assert!(kotlin_out.contains("<REDACTED:AUTHORIZATION>"));
}
