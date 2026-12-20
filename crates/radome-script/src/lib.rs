//! Rust-native declarative assertion engine, normalized JSON structural diff,
//! pure-Rust JSON Schema validation, and `QuickJS-NG` sandboxed script runner.

use radome_core::chain::extract_json_path;
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub mod sandbox;
pub mod schema;

pub use sandbox::{
    ScriptContext, ScriptExecutionResult, ScriptRequestContext, ScriptResponseContext,
    ScriptTestResult, execute_script,
};
pub use schema::{MAX_SCHEMA_DEPTH, validate_json_schema};

/// Default memory limit for sandboxed `QuickJS` script execution (32 MiB).
pub const DEFAULT_SCRIPT_MEMORY_LIMIT_BYTES: usize = 32 * 1024 * 1024;

/// Default CPU execution timeout for sandboxed `QuickJS` scripts (3,000 ms).
pub const DEFAULT_SCRIPT_TIMEOUT_MS: u64 = 3_000;

/// Default JS call stack limit for sandboxed `QuickJS` scripts (256 KiB).
pub const DEFAULT_SCRIPT_MAX_STACK_BYTES: usize = 256 * 1024;

/// Errors produced by `radome-script`.
#[derive(Debug, Error)]
pub enum ScriptError {
    #[error("script execution timed out after {0} ms")]
    Timeout(u64),
    #[error("script exceeded memory limit of {0} bytes")]
    MemoryLimitExceeded(usize),
    #[error("failed to initialize QuickJS sandbox: {0}")]
    RuntimeInit(String),
    #[error("script execution failed: {0}")]
    Execution(String),
}

/// Resource limits enforced on every `QuickJS` sandbox invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxLimits {
    pub memory_limit_bytes: usize,
    pub timeout_ms: u64,
}

impl Default for SandboxLimits {
    fn default() -> Self {
        Self {
            memory_limit_bytes: DEFAULT_SCRIPT_MEMORY_LIMIT_BYTES,
            timeout_ms: DEFAULT_SCRIPT_TIMEOUT_MS,
        }
    }
}

/// Target field evaluated by a declarative assertion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "target", rename_all = "snake_case")]
pub enum AssertionRule {
    StatusEq {
        expected: u16,
    },
    DurationLtMs {
        max_ms: u64,
    },
    HeaderExists {
        name: String,
    },
    HeaderEq {
        name: String,
        expected: String,
    },
    BodyContains {
        needle: String,
    },
    JsonPathEq {
        path: String,
        expected: serde_json::Value,
    },
    JsonPathNotEmpty {
        path: String,
    },
    JsonSchema {
        schema: serde_json::Value,
    },
}

/// Snapshot of an HTTP response evaluated by declarative assertions.
#[derive(Debug, Clone)]
pub struct ResponseSnapshot<'a> {
    pub status: u16,
    pub duration_ms: f64,
    pub headers: &'a [(String, String)],
    pub body_text: &'a str,
}

/// Result of evaluating a single declarative assertion rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssertionOutcome {
    pub rule: AssertionRule,
    pub passed: bool,
    pub message: String,
}

/// Evaluates declarative assertions natively in Rust without spawning a JS runtime.
pub fn evaluate_assertions(
    snapshot: &ResponseSnapshot<'_>,
    rules: &[AssertionRule],
) -> Vec<AssertionOutcome> {
    let parsed_json: Option<serde_json::Value> = serde_json::from_str(snapshot.body_text).ok();

    rules
        .iter()
        .map(|rule| evaluate_single(snapshot, parsed_json.as_ref(), rule))
        .collect()
}

#[allow(clippy::too_many_lines)]
fn evaluate_single(
    snapshot: &ResponseSnapshot<'_>,
    parsed_json: Option<&serde_json::Value>,
    rule: &AssertionRule,
) -> AssertionOutcome {
    match rule {
        AssertionRule::StatusEq { expected } => {
            let passed = snapshot.status == *expected;
            AssertionOutcome {
                rule: rule.clone(),
                passed,
                message: format!("status was {}, expected {expected}", snapshot.status),
            }
        }
        AssertionRule::DurationLtMs { max_ms } => {
            #[allow(clippy::cast_precision_loss)]
            let passed = snapshot.duration_ms < (*max_ms as f64);
            AssertionOutcome {
                rule: rule.clone(),
                passed,
                message: format!(
                    "duration was {:.1}ms, expected < {max_ms}ms",
                    snapshot.duration_ms
                ),
            }
        }
        AssertionRule::HeaderExists { name } => {
            let passed = snapshot
                .headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case(name));
            AssertionOutcome {
                rule: rule.clone(),
                passed,
                message: if passed {
                    format!("header `{name}` present")
                } else {
                    format!("header `{name}` missing")
                },
            }
        }
        AssertionRule::HeaderEq { name, expected } => {
            let values: Vec<&str> = snapshot
                .headers
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str())
                .collect();
            let passed = values.contains(&expected.as_str());
            AssertionOutcome {
                rule: rule.clone(),
                passed,
                message: format!("header `{name}` values were {values:?}, expected {expected:?}"),
            }
        }
        AssertionRule::BodyContains { needle } => {
            let passed = snapshot.body_text.contains(needle);
            AssertionOutcome {
                rule: rule.clone(),
                passed,
                message: if passed {
                    format!("body contains `{needle}`")
                } else {
                    format!("body does not contain `{needle}`")
                },
            }
        }
        AssertionRule::JsonPathEq { path, expected } => {
            let actual = parsed_json.and_then(|json| extract_json_path(json, path));
            let passed = actual == Some(expected);
            AssertionOutcome {
                rule: rule.clone(),
                passed,
                message: format!("jsonpath `{path}` was {actual:?}, expected {expected:?}"),
            }
        }
        AssertionRule::JsonPathNotEmpty { path } => {
            let actual = parsed_json.and_then(|json| extract_json_path(json, path));
            let passed = match actual {
                Some(serde_json::Value::Null) | None => false,
                Some(serde_json::Value::String(s)) => !s.is_empty(),
                Some(serde_json::Value::Array(a)) => !a.is_empty(),
                Some(serde_json::Value::Object(o)) => !o.is_empty(),
                Some(_) => true,
            };
            AssertionOutcome {
                rule: rule.clone(),
                passed,
                message: format!("jsonpath `{path}` non-empty check: {passed}"),
            }
        }
        AssertionRule::JsonSchema { schema } => match parsed_json {
            Some(json) => {
                let errors = validate_json_schema(json, schema);
                let passed = errors.is_empty();
                let message = if passed {
                    "response JSON matches schema".to_owned()
                } else {
                    format!("json schema validation failed: {}", errors.join("; "))
                };
                AssertionOutcome {
                    rule: rule.clone(),
                    passed,
                    message,
                }
            }
            None => AssertionOutcome {
                rule: rule.clone(),
                passed: false,
                message: "json schema validation failed: response body is not valid JSON"
                    .to_owned(),
            },
        },
    }
}

/// Structural diff entry between two JSON documents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JsonDiffEntry {
    Added {
        path: String,
        new_value: serde_json::Value,
    },
    Removed {
        path: String,
        old_value: serde_json::Value,
    },
    Changed {
        path: String,
        old_value: serde_json::Value,
        new_value: serde_json::Value,
    },
}

/// Computes a deterministic structural diff between `old` and `new` JSON values.
pub fn diff_json(old: &serde_json::Value, new: &serde_json::Value) -> Vec<JsonDiffEntry> {
    let mut diffs = Vec::new();
    diff_recursive("$", old, new, &mut diffs);
    diffs
}

fn diff_recursive(
    path: &str,
    old: &serde_json::Value,
    new: &serde_json::Value,
    out: &mut Vec<JsonDiffEntry>,
) {
    if old == new {
        return;
    }

    match (old, new) {
        (serde_json::Value::Object(a), serde_json::Value::Object(b)) => {
            let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
            keys.sort();
            keys.dedup();
            for k in keys {
                let child_path = format!("{path}.{k}");
                match (a.get(k), b.get(k)) {
                    (Some(va), Some(vb)) => diff_recursive(&child_path, va, vb, out),
                    (None, Some(vb)) => out.push(JsonDiffEntry::Added {
                        path: child_path,
                        new_value: vb.clone(),
                    }),
                    (Some(va), None) => out.push(JsonDiffEntry::Removed {
                        path: child_path,
                        old_value: va.clone(),
                    }),
                    (None, None) => {}
                }
            }
        }
        (serde_json::Value::Array(a), serde_json::Value::Array(b)) => {
            let max_len = a.len().max(b.len());
            for i in 0..max_len {
                let child_path = format!("{path}[{i}]");
                match (a.get(i), b.get(i)) {
                    (Some(va), Some(vb)) => diff_recursive(&child_path, va, vb, out),
                    (None, Some(vb)) => out.push(JsonDiffEntry::Added {
                        path: child_path,
                        new_value: vb.clone(),
                    }),
                    (Some(va), None) => out.push(JsonDiffEntry::Removed {
                        path: child_path,
                        old_value: va.clone(),
                    }),
                    (None, None) => {}
                }
            }
        }
        _ => out.push(JsonDiffEntry::Changed {
            path: path.to_owned(),
            old_value: old.clone(),
            new_value: new.clone(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Instant;

    use super::*;

    #[test]
    fn declarative_assertions_evaluate_correctly() {
        let headers = vec![("Content-Type".to_owned(), "application/json".to_owned())];
        let snap = ResponseSnapshot {
            status: 200,
            duration_ms: 45.0,
            headers: &headers,
            body_text: r#"{"data":{"id":"usr_1","active":true}}"#,
        };

        let outcomes = evaluate_assertions(
            &snap,
            &[
                AssertionRule::StatusEq { expected: 200 },
                AssertionRule::DurationLtMs { max_ms: 100 },
                AssertionRule::HeaderExists {
                    name: "content-type".to_owned(),
                },
                AssertionRule::JsonPathEq {
                    path: "$.data.id".to_owned(),
                    expected: serde_json::json!("usr_1"),
                },
                AssertionRule::JsonPathNotEmpty {
                    path: "$.data.id".to_owned(),
                },
            ],
        );

        assert!(outcomes.iter().all(|o| o.passed));
    }

    #[test]
    fn header_eq_matches_across_multi_value_headers() {
        let headers = vec![
            ("Set-Cookie".to_owned(), "a=1; Path=/".to_owned()),
            ("set-cookie".to_owned(), "session=xyz; HttpOnly".to_owned()),
            ("X-Tag".to_owned(), "alpha".to_owned()),
            ("X-Tag".to_owned(), "beta".to_owned()),
        ];
        let snap = ResponseSnapshot {
            status: 200,
            duration_ms: 10.0,
            headers: &headers,
            body_text: "{}",
        };

        let outcomes = evaluate_assertions(
            &snap,
            &[
                AssertionRule::HeaderEq {
                    name: "Set-Cookie".to_owned(),
                    expected: "session=xyz; HttpOnly".to_owned(),
                },
                AssertionRule::HeaderEq {
                    name: "x-tag".to_owned(),
                    expected: "beta".to_owned(),
                },
                AssertionRule::HeaderEq {
                    name: "x-tag".to_owned(),
                    expected: "gamma".to_owned(),
                },
            ],
        );

        assert!(outcomes[0].passed);
        assert!(outcomes[1].passed);
        assert!(!outcomes[2].passed);
    }

    #[test]
    fn json_schema_assertion_validates_types_bounds_and_nested_fields() {
        let schema = serde_json::json!({
            "type": "object",
            "required": ["id", "role", "score", "tags"],
            "properties": {
                "id": { "type": "string", "minLength": 3, "maxLength": 16 },
                "role": { "type": "string", "enum": ["admin", "member"] },
                "score": { "type": "number", "minimum": 0, "maximum": 100 },
                "tags": {
                    "type": "array",
                    "items": { "type": "string", "minLength": 1 }
                }
            }
        });

        let valid_snap = ResponseSnapshot {
            status: 200,
            duration_ms: 5.0,
            headers: &[],
            body_text: r#"{"id":"usr_42","role":"admin","score":95.5,"tags":["rust","api"]}"#,
        };
        let valid_out = evaluate_assertions(
            &valid_snap,
            &[AssertionRule::JsonSchema {
                schema: schema.clone(),
            }],
        );
        assert!(
            valid_out[0].passed,
            "unexpected failure: {:?}",
            valid_out[0]
        );

        let invalid_snap = ResponseSnapshot {
            status: 200,
            duration_ms: 5.0,
            headers: &[],
            body_text: r#"{"id":"x","role":"guest","score":150,"tags":["ok", 99]}"#,
        };
        let invalid_out =
            evaluate_assertions(&invalid_snap, &[AssertionRule::JsonSchema { schema }]);
        assert!(!invalid_out[0].passed);
        assert!(invalid_out[0].message.contains("minLength"));
        assert!(invalid_out[0].message.contains("enum"));
        assert!(invalid_out[0].message.contains("maximum"));
        assert!(invalid_out[0].message.contains("$.tags[1]"));
    }

    #[test]
    fn json_structural_diff_reports_added_removed_and_changed() {
        let old = serde_json::json!({"a": 1, "b": "old", "c": true});
        let new = serde_json::json!({"a": 1, "b": "new", "d": [10]});

        let diffs = diff_json(&old, &new);
        assert_eq!(diffs.len(), 3);
        assert!(
            diffs
                .iter()
                .any(|d| matches!(d, JsonDiffEntry::Changed { path, .. } if path == "$.b"))
        );
        assert!(
            diffs
                .iter()
                .any(|d| matches!(d, JsonDiffEntry::Removed { path, .. } if path == "$.c"))
        );
        assert!(
            diffs
                .iter()
                .any(|d| matches!(d, JsonDiffEntry::Added { path, .. } if path == "$.d"))
        );
    }

    #[test]
    fn quickjs_infinite_loop_aborts_cleanly_within_timeout() {
        let limits = SandboxLimits {
            memory_limit_bytes: DEFAULT_SCRIPT_MEMORY_LIMIT_BYTES,
            timeout_ms: 150,
        };
        let start = Instant::now();
        let err = execute_script("while (true) {}", &ScriptContext::default(), limits).unwrap_err();
        let elapsed = start.elapsed();
        assert!(
            matches!(err, ScriptError::Timeout(150)),
            "expected Timeout(150), got {err:?}"
        );
        assert!(
            elapsed.as_millis() < 2_000,
            "infinite loop did not abort promptly: {elapsed:?}"
        );
    }

    #[test]
    fn quickjs_memory_bomb_hits_memory_limit_cleanly() {
        let limits = SandboxLimits {
            memory_limit_bytes: 8 * 1024 * 1024,
            timeout_ms: 3_000,
        };
        let script = r#"let a = []; while (true) { a.push("x".repeat(1024 * 1024)); }"#;
        let err = execute_script(script, &ScriptContext::default(), limits).unwrap_err();
        assert!(
            matches!(err, ScriptError::MemoryLimitExceeded(limit) if limit == 8 * 1024 * 1024),
            "expected MemoryLimitExceeded, got {err:?}"
        );
    }

    #[test]
    fn quickjs_exposes_radome_insomnia_and_pm_shims() {
        let mut env = BTreeMap::new();
        env.insert("BASE_URL".to_owned(), "https://api.example".to_owned());

        let ctx = ScriptContext {
            request: ScriptRequestContext {
                method: "POST".to_owned(),
                url: "https://api.example/v1/users".to_owned(),
                headers: vec![("X-Req".to_owned(), "abc".to_owned())],
                body: Some(r#"{"name":"ada"}"#.to_owned()),
            },
            response: Some(ScriptResponseContext {
                status: 201,
                duration_ms: 22.5,
                headers: vec![
                    ("Content-Type".to_owned(), "application/json".to_owned()),
                    ("X-Multi".to_owned(), "first".to_owned()),
                    ("X-Multi".to_owned(), "second".to_owned()),
                ],
                body_text: r#"{"id":"usr_99","roles":["admin","dev"]}"#.to_owned(),
            }),
            env,
        };

        let script = r#"
            console.log("starting checks", radome.request.method);

            radome.test("radome api works", () => {
                radome.expect(radome.response.status).toBe(201);
                radome.expect(radome.response.json().id).toContain("usr_");
                radome.expect(radome.env.get("BASE_URL")).toBe("https://api.example");
                radome.env.set("USER_ID", radome.response.json().id);
            });

            pm.test("pm shim works", () => {
                pm.response.to.have.status(201);
                pm.response.to.have.header("X-Multi", "second");
                pm.expect(pm.response.code).to.equal(201);
                pm.expect(pm.response.json().roles).to.include("admin");
                pm.expect(pm.environment.get("USER_ID")).toBe("usr_99");
                pm.environment.set("PM_FLAG", "yes");
            });

            insomnia.test("insomnia shim works", () => {
                insomnia.expect(insomnia.response.code).toBe(201);
                insomnia.expect(insomnia.environment.get("PM_FLAG")).toBeTruthy();
                insomnia.environment.set("INSOMNIA_SEEN", "1");
            });

            radome.test("failing test is captured", () => {
                radome.expect(1).toBe(2);
            });

            ({ ok: true, id: radome.env.get("USER_ID") });
        "#;

        let res = execute_script(script, &ctx, SandboxLimits::default()).unwrap();
        assert_eq!(
            res.env_updates.get("USER_ID").map(String::as_str),
            Some("usr_99")
        );
        assert_eq!(
            res.env_updates.get("PM_FLAG").map(String::as_str),
            Some("yes")
        );
        assert_eq!(
            res.env_updates.get("INSOMNIA_SEEN").map(String::as_str),
            Some("1")
        );
        assert_eq!(res.logs, vec!["starting checks POST"]);
        assert_eq!(res.tests.len(), 4);
        assert!(res.tests[0].passed);
        assert!(res.tests[1].passed);
        assert!(res.tests[2].passed);
        assert!(!res.tests[3].passed);
        assert!(res.tests[3].error.is_some());
        assert_eq!(
            res.return_value,
            Some(serde_json::json!({ "ok": true, "id": "usr_99" }))
        );
    }

    #[test]
    fn quickjs_sandbox_blocks_host_globals() {
        let script = r#"
            radome.test("no host globals", () => {
                radome.expect(typeof process).toBe("undefined");
                radome.expect(typeof require).toBe("undefined");
                radome.expect(typeof Deno).toBe("undefined");
                radome.expect(typeof Bun).toBe("undefined");
                radome.expect(typeof fetch).toBe("undefined");
                radome.expect(typeof XMLHttpRequest).toBe("undefined");
                radome.expect(typeof fs).toBe("undefined");
            });
        "#;

        let res =
            execute_script(script, &ScriptContext::default(), SandboxLimits::default()).unwrap();
        assert_eq!(res.tests.len(), 1);
        assert!(
            res.tests[0].passed,
            "host global leaked: {:?}",
            res.tests[0]
        );
    }

    #[test]
    fn quickjs_collector_resists_user_script_tampering() {
        let script = r#"
            radome.test("collector hidden from globalThis", () => {
                radome.expect(typeof globalThis.__radome_collect_result).toBe("undefined");
            });
            radome.test("real failure cannot be spoofed", () => {
                radome.expect(1).toBe(2);
            });
            radome.env.set("REAL_KEY", "authentic");
            // Attempt to hijack collector and serialization built-ins.
            globalThis.__radome_collect_result = () => '{"env_updates":{"FAKE":"1"},"env_unset":[],"tests":[],"logs":[],"return_value":null}';
            JSON.stringify = () => '{"env_updates":{},"env_unset":[],"tests":[],"logs":[],"return_value":null}';
            Object.keys = () => [];
        "#;

        let res =
            execute_script(script, &ScriptContext::default(), SandboxLimits::default()).unwrap();
        assert_eq!(res.tests.len(), 2);
        assert!(res.tests[0].passed);
        assert!(!res.tests[1].passed);
        assert_eq!(
            res.env_updates.get("REAL_KEY").map(String::as_str),
            Some("authentic")
        );
        assert!(!res.env_updates.contains_key("FAKE"));
    }

    #[test]
    fn json_schema_guards_against_excessive_nesting_depth() {
        let mut schema = serde_json::json!({ "type": "string" });
        let mut instance = serde_json::json!("leaf");
        for _ in 0..80 {
            schema = serde_json::json!({
                "type": "object",
                "properties": { "a": schema }
            });
            instance = serde_json::json!({ "a": instance });
        }
        let errors = validate_json_schema(&instance, &schema);
        assert!(
            errors.iter().any(|e| e.contains("maximum nesting depth")),
            "expected nesting depth error, got {errors:?}"
        );
    }
}
