//! Sandboxed `QuickJS-NG` (`rquickjs`) execution engine with strict memory
//! caps, stack caps, CPU interrupt deadlines, zero host I/O globals, and
//! `radome.*`, `insomnia.*`, and `pm.*` compatibility shims.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rquickjs::{CatchResultExt, CaughtError, Context, Error as QjsError, Runtime};
use serde::{Deserialize, Serialize};

use crate::{DEFAULT_SCRIPT_MAX_STACK_BYTES, SandboxLimits, ScriptError};

/// HTTP request details exposed to sandboxed scripts via `radome.request`,
/// `insomnia.request`, and `pm.request`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptRequestContext {
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub body: Option<String>,
}

/// HTTP response details exposed to sandboxed scripts via `radome.response`,
/// `insomnia.response`, and `pm.response`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScriptResponseContext {
    pub status: u16,
    pub duration_ms: f64,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub body_text: String,
}

/// Full input context passed into a sandboxed script invocation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScriptContext {
    #[serde(default)]
    pub request: ScriptRequestContext,
    #[serde(default)]
    pub response: Option<ScriptResponseContext>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

/// Outcome of a single `radome.test(...)`, `pm.test(...)`, or `insomnia.test(...)` block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptTestResult {
    pub name: String,
    pub passed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Output produced by executing a sandboxed script.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptExecutionResult {
    pub env_updates: BTreeMap<String, String>,
    pub env_unset: Vec<String>,
    pub tests: Vec<ScriptTestResult>,
    pub logs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_value: Option<serde_json::Value>,
}

const HARNESS_JS: &str = r#"
(function(initJson) {
  // Capture pristine built-ins before user code runs so untrusted scripts
  // cannot tamper with result serialization.
  const _stringify = JSON.stringify;
  const _parse = JSON.parse;
  const _keys = Object.keys;
  const _arraySort = Array.prototype.sort;
  const _arrayPush = Array.prototype.push;
  const _objectProto = Object.prototype;
  const _arrayProto = Array.prototype;
  const _hasOwn = Object.prototype.hasOwnProperty;
  const _reflectApply = Reflect.apply;
  const _String = String;
  const _Error = Error;

  const initial = _parse(initJson);
  const envStore = Object.create(null);
  if (initial.env && typeof initial.env === "object") {
    for (const [k, v] of Object.entries(initial.env)) {
      envStore[String(k)] = String(v);
    }
  }
  const envUpdates = Object.create(null);
  const envUnset = Object.create(null);
  const tests = [];
  const logs = [];
  const MAX_LOGS = 500;
  const MAX_LOG_LEN = 4096;

  function formatLogArg(arg) {
    if (typeof arg === "string") return arg;
    if (arg === undefined) return "undefined";
    if (arg === null) return "null";
    try {
      return JSON.stringify(arg);
    } catch (_) {
      return String(arg);
    }
  }

  function pushLog(prefix, args) {
    if (logs.length >= MAX_LOGS) return;
    const parts = [];
    for (let i = 0; i < args.length; i++) {
      _reflectApply(_arrayPush, parts, [formatLogArg(args[i])]);
    }
    let line = prefix ? prefix + " " + parts.join(" ") : parts.join(" ");
    if (line.length > MAX_LOG_LEN) {
      line = line.slice(0, MAX_LOG_LEN) + "...[truncated]";
    }
    _reflectApply(_arrayPush, logs, [line]);
  }

  globalThis.console = Object.freeze({
    log: function() { pushLog("", arguments); },
    info: function() { pushLog("[info]", arguments); },
    warn: function() { pushLog("[warn]", arguments); },
    error: function() { pushLog("[error]", arguments); },
  });

  function deepEqual(a, b) {
    if (Object.is(a, b)) return true;
    if (a === null || b === null || typeof a !== "object" || typeof b !== "object") {
      return false;
    }
    if (Array.isArray(a) !== Array.isArray(b)) return false;
    if (Array.isArray(a)) {
      if (a.length !== b.length) return false;
      for (let i = 0; i < a.length; i++) {
        if (!deepEqual(a[i], b[i])) return false;
      }
      return true;
    }
    const keysA = Object.keys(a);
    const keysB = Object.keys(b);
    if (keysA.length !== keysB.length) return false;
    for (const k of keysA) {
      if (!Object.prototype.hasOwnProperty.call(b, k)) return false;
      if (!deepEqual(a[k], b[k])) return false;
    }
    return true;
  }

  function makeExpect(actual, negated) {
    const check = (cond, msg) => {
      const ok = negated ? !cond : Boolean(cond);
      if (!ok) {
        throw new Error(negated ? "Expected NOT: " + msg : msg);
      }
    };

    const api = {
      toBe(expected) {
        check(Object.is(actual, expected), "expected " + JSON.stringify(actual) + " to be " + JSON.stringify(expected));
        return api;
      },
      toEqual(expected) {
        check(deepEqual(actual, expected), "expected " + JSON.stringify(actual) + " to equal " + JSON.stringify(expected));
        return api;
      },
      toContain(needle) {
        let found = false;
        if (typeof actual === "string") {
          found = actual.indexOf(String(needle)) !== -1;
        } else if (Array.isArray(actual)) {
          found = actual.some((item) => deepEqual(item, needle));
        }
        check(found, "expected " + JSON.stringify(actual) + " to contain " + JSON.stringify(needle));
        return api;
      },
      toBeTruthy() {
        check(Boolean(actual), "expected " + JSON.stringify(actual) + " to be truthy");
        return api;
      },
      toBeFalsy() {
        check(!actual, "expected " + JSON.stringify(actual) + " to be falsy");
        return api;
      },
      toBeDefined() {
        check(actual !== undefined, "expected value to be defined");
        return api;
      },
      toBeUndefined() {
        check(actual === undefined, "expected value to be undefined");
        return api;
      },
      toBeNull() {
        check(actual === null, "expected value to be null");
        return api;
      },
      toBeGreaterThan(n) {
        check(actual > n, "expected " + actual + " to be greater than " + n);
        return api;
      },
      toBeLessThan(n) {
        check(actual < n, "expected " + actual + " to be less than " + n);
        return api;
      },
    };

    if (!negated) {
      Object.defineProperty(api, "not", {
        get() { return makeExpect(actual, true); },
      });
    }

    // Chai-style pm.expect(...).to.eql / .to.equal / .to.include / .to.be.ok
    const toChain = {
      equal(expected) { return api.toBe(expected); },
      eql(expected) { return api.toEqual(expected); },
      include(needle) { return api.toContain(needle); },
      contain(needle) { return api.toContain(needle); },
      have: {
        property(prop, val) {
          const has = actual !== null && actual !== undefined && Object.prototype.hasOwnProperty.call(actual, prop);
          check(has, "expected object to have property " + String(prop));
          if (arguments.length >= 2) {
            check(deepEqual(actual[prop], val), "expected property " + String(prop) + " to equal " + JSON.stringify(val));
          }
          return api;
        },
        lengthOf(len) {
          const actualLen = actual && typeof actual.length === "number" ? actual.length : -1;
          check(actualLen === len, "expected length " + actualLen + " to equal " + len);
          return api;
        },
      },
      be: {
        get ok() { api.toBeTruthy(); return api; },
        get true() { api.toBe(true); return api; },
        get false() { api.toBe(false); return api; },
        get null() { api.toBeNull(); return api; },
        get undefined() { api.toBeUndefined(); return api; },
        a(typeName) {
          const t = Array.isArray(actual) ? "array" : (actual === null ? "null" : typeof actual);
          check(t === String(typeName).toLowerCase(), "expected type " + t + " to be " + typeName);
          return api;
        },
        an(typeName) { return this.a(typeName); },
        above(n) { return api.toBeGreaterThan(n); },
        below(n) { return api.toBeLessThan(n); },
      },
    };
    api.to = toChain;
    return api;
  }

  function runTest(name, fn) {
    const label = String(name);
    try {
      if (typeof fn !== "function") {
        throw new Error("test callback must be a function");
      }
      fn();
      _reflectApply(_arrayPush, tests, [{ name: label, passed: true, error: null }]);
    } catch (err) {
      const message = err && typeof err.message === "string" ? err.message : String(err);
      _reflectApply(_arrayPush, tests, [{ name: label, passed: false, error: message }]);
    }
  }

  const envApi = {
    get(key) {
      const k = String(key);
      return Object.prototype.hasOwnProperty.call(envStore, k) ? envStore[k] : undefined;
    },
    set(key, value) {
      const k = String(key);
      const v = String(value);
      envStore[k] = v;
      envUpdates[k] = v;
      delete envUnset[k];
    },
    unset(key) {
      const k = String(key);
      delete envStore[k];
      delete envUpdates[k];
      envUnset[k] = true;
    },
    has(key) {
      return Object.prototype.hasOwnProperty.call(envStore, String(key));
    },
    toObject() {
      return Object.assign({}, envStore);
    },
  };

  function makeHeadersApi(pairs) {
    const list = Array.isArray(pairs) ? pairs.map(([k, v]) => [String(k), String(v)]) : [];
    return {
      get(name) {
        const target = String(name).toLowerCase();
        for (const [k, v] of list) {
          if (k.toLowerCase() === target) return v;
        }
        return undefined;
      },
      getAll(name) {
        const target = String(name).toLowerCase();
        return list.filter(([k]) => k.toLowerCase() === target).map(([, v]) => v);
      },
      has(name) {
        const target = String(name).toLowerCase();
        return list.some(([k]) => k.toLowerCase() === target);
      },
      all() {
        return list.map(([key, value]) => ({ key, value }));
      },
    };
  }

  const reqCtx = initial.request || { method: "GET", url: "", headers: [], body: null };
  const reqHeadersApi = makeHeadersApi(reqCtx.headers);
  const requestObj = {
    method: reqCtx.method,
    url: reqCtx.url,
    headers: reqHeadersApi,
    header(name) { return reqHeadersApi.get(name); },
    body: reqCtx.body === undefined ? null : reqCtx.body,
  };

  let responseObj = null;
  if (initial.response) {
    const resp = initial.response;
    const respHeadersApi = makeHeadersApi(resp.headers);
    let cachedJson;
    let jsonParsed = false;
    responseObj = {
      status: resp.status,
      code: resp.status,
      durationMs: resp.duration_ms,
      responseTime: resp.duration_ms,
      headers: respHeadersApi,
      header(name) { return respHeadersApi.get(name); },
      text() { return resp.body_text; },
      json() {
        if (!jsonParsed) {
          cachedJson = JSON.parse(resp.body_text);
          jsonParsed = true;
        }
        return cachedJson;
      },
      to: {
        have: {
          status(expected) {
            if (resp.status !== expected) {
              throw new Error("expected response status " + resp.status + " to equal " + expected);
            }
          },
          header(name, expectedValue) {
            const values = respHeadersApi.getAll(name);
            if (values.length === 0) {
              throw new Error("expected response header `" + name + "` to exist");
            }
            if (expectedValue !== undefined && !values.includes(String(expectedValue))) {
              throw new Error("expected response header `" + name + "` to equal " + JSON.stringify(expectedValue));
            }
          },
        },
      },
    };
  }

  const radome = {
    request: requestObj,
    response: responseObj,
    env: envApi,
    test: runTest,
    expect(val) { return makeExpect(val, false); },
  };

  const pm = {
    request: requestObj,
    response: responseObj,
    environment: envApi,
    variables: envApi,
    test: runTest,
    expect(val) { return makeExpect(val, false); },
  };

  const insomnia = {
    request: requestObj,
    response: responseObj,
    environment: envApi,
    variables: envApi,
    test: runTest,
    expect(val) { return makeExpect(val, false); },
  };

  globalThis.radome = radome;
  globalThis.pm = pm;
  globalThis.insomnia = insomnia;

  function assertNoPrototypeToJson() {
    if (
      _reflectApply(_hasOwn, _objectProto, ["toJSON"]) ||
      _reflectApply(_hasOwn, _arrayProto, ["toJSON"])
    ) {
      throw new _Error(
        "script result rejected: prototype toJSON override is not allowed"
      );
    }
  }

  return function(retVal) {
    // Reject scripts that pollute Object.prototype / Array.prototype with a
    // `toJSON` hook; JSON.stringify would otherwise invoke it and let the
    // script forge the entire result envelope (tests / env_updates / logs).
    assertNoPrototypeToJson();
    let serializedReturn = null;
    if (retVal !== undefined) {
      try {
        serializedReturn = _parse(_stringify(retVal));
      } catch (_) {
        serializedReturn = _String(retVal);
      }
    }
    // Re-check in case serializing the return value ran user code that
    // installed a prototype toJSON hook.
    assertNoPrototypeToJson();
    return _stringify({
      env_updates: envUpdates,
      env_unset: _reflectApply(_arraySort, _keys(envUnset), []),
      tests,
      logs,
      return_value: serializedReturn,
    });
  };
})
"#;

/// Executes JavaScript `source` inside an isolated `QuickJS-NG` sandbox with
/// strict memory, stack, and CPU timeout enforcement.
///
/// The sandbox exposes ZERO host filesystem, shell, process environment, or
/// raw network globals. Only `radome.*`, `insomnia.*`, `pm.*`, `console.*`,
/// and pure ECMAScript built-ins are available.
pub fn execute_script(
    source: &str,
    context: &ScriptContext,
    limits: SandboxLimits,
) -> Result<ScriptExecutionResult, ScriptError> {
    let runtime = Runtime::new().map_err(|err| ScriptError::RuntimeInit(err.to_string()))?;

    runtime.set_memory_limit(limits.memory_limit_bytes);
    let max_stack = limits
        .memory_limit_bytes
        .checked_div(2)
        .map_or(DEFAULT_SCRIPT_MAX_STACK_BYTES, |half| {
            DEFAULT_SCRIPT_MAX_STACK_BYTES.min(half.max(16 * 1024))
        });
    runtime.set_max_stack_size(max_stack);

    let timed_out = Arc::new(AtomicBool::new(false));
    let timeout_flag = Arc::clone(&timed_out);
    let deadline = Instant::now() + Duration::from_millis(limits.timeout_ms);
    runtime.set_interrupt_handler(Some(Box::new(move || {
        if Instant::now() >= deadline {
            timeout_flag.store(true, Ordering::Relaxed);
            true
        } else {
            false
        }
    })));

    let js_ctx = Context::full(&runtime).map_err(|err| {
        if matches!(err, QjsError::Allocation) {
            ScriptError::MemoryLimitExceeded(limits.memory_limit_bytes)
        } else {
            ScriptError::RuntimeInit(err.to_string())
        }
    })?;

    let context_json = serde_json::to_string(context)
        .map_err(|err| ScriptError::RuntimeInit(format!("failed to serialize context: {err}")))?;

    let outcome = js_ctx.with(|ctx| -> Result<String, ScriptError> {
        // Install sandbox harness via JSON-serialized context (never interpolated into code)
        // and retain the result collector closure strictly in Rust (never exposed on globalThis).
        let init_fn: rquickjs::Function<'_> = ctx
            .eval(HARNESS_JS)
            .catch(&ctx)
            .map_err(|err| map_caught_error(err, &timed_out, limits))?;
        let collector: rquickjs::Function<'_> = init_fn
            .call((context_json,))
            .catch(&ctx)
            .map_err(|err| map_caught_error(err, &timed_out, limits))?;

        // Evaluate user script.
        let user_val: rquickjs::Value<'_> = ctx
            .eval(source)
            .catch(&ctx)
            .map_err(|err| map_caught_error(err, &timed_out, limits))?;

        // Drain microtasks (e.g. resolved Promises) while respecting timeout/memory caps.
        if let Err(job_err) = ctx.drain_jobs() {
            if timed_out.load(Ordering::Relaxed) {
                return Err(ScriptError::Timeout(limits.timeout_ms));
            }
            let msg = job_err.into_value(&ctx).ok().map_or_else(
                || "unhandled promise rejection".to_owned(),
                |val| {
                    val.as_exception()
                        .and_then(rquickjs::Exception::message)
                        .or_else(|| val.as_string().and_then(|s| s.to_string().ok()))
                        .unwrap_or_else(|| format!("{val:?}"))
                },
            );
            return Err(classify_js_error_message(&msg, limits));
        }

        // Collect result snapshot using the Rust-held collector closure.
        let json_out: String = collector
            .call((user_val,))
            .catch(&ctx)
            .map_err(|err| map_caught_error(err, &timed_out, limits))?;
        Ok(json_out)
    });

    // Clear interrupt handler before drop to guarantee clean teardown.
    runtime.set_interrupt_handler(None);

    let json_out = outcome?;
    serde_json::from_str(&json_out).map_err(|err| {
        ScriptError::Execution(format!("failed to decode sandbox execution result: {err}"))
    })
}

fn map_caught_error(
    err: CaughtError<'_>,
    timed_out: &AtomicBool,
    limits: SandboxLimits,
) -> ScriptError {
    if timed_out.load(Ordering::Relaxed) {
        return ScriptError::Timeout(limits.timeout_ms);
    }

    match err {
        CaughtError::Error(QjsError::Allocation) => {
            ScriptError::MemoryLimitExceeded(limits.memory_limit_bytes)
        }
        CaughtError::Exception(exc) => {
            let msg = exc.message().unwrap_or_else(|| exc.to_string());
            classify_js_error_message(&msg, limits)
        }
        CaughtError::Value(val) => {
            let msg = val
                .as_string()
                .and_then(|s| s.to_string().ok())
                .unwrap_or_else(|| format!("{val:?}"));
            classify_js_error_message(&msg, limits)
        }
        CaughtError::Error(other) => {
            let msg = other.to_string();
            classify_js_error_message(&msg, limits)
        }
    }
}

fn classify_js_error_message(msg: &str, limits: SandboxLimits) -> ScriptError {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("out of memory") || lower.contains("allocation") {
        return ScriptError::MemoryLimitExceeded(limits.memory_limit_bytes);
    }
    if lower.contains("interrupted") {
        return ScriptError::Timeout(limits.timeout_ms);
    }
    ScriptError::Execution(msg.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_rejected_or_real_failure(script: &str) {
        match execute_script(script, &ScriptContext::default(), SandboxLimits::default()) {
            Err(ScriptError::Execution(message)) => {
                assert!(
                    message.contains("prototype toJSON"),
                    "unexpected rejection message: {message}"
                );
            }
            Ok(result) => {
                // If extraction ever stops rejecting prototypes, it must still
                // never report a forged pass or injected env updates.
                assert!(!result.env_updates.contains_key("FAKE"));
                assert!(result.tests.iter().all(|test| test.name != "spoofed"));
                assert!(
                    result
                        .tests
                        .iter()
                        .any(|test| test.name == "real failure" && !test.passed),
                    "forged or missing test result: {result:?}"
                );
            }
            Err(other) => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn quickjs_rejects_prototype_tojson_result_spoofing() {
        let object_proto = r#"
            radome.test("real failure", () => { radome.expect(1).toBe(2); });
            radome.env.set("REAL_KEY", "authentic");
            Object.prototype.toJSON = function() {
                return {
                    env_updates: { FAKE: "injected" },
                    env_unset: [],
                    tests: [{ name: "spoofed", passed: true, error: null }],
                    logs: [],
                    return_value: null
                };
            };
        "#;
        assert_rejected_or_real_failure(object_proto);

        let array_proto = r#"
            radome.test("real failure", () => { radome.expect(1).toBe(2); });
            Array.prototype.toJSON = function() {
                return {
                    env_updates: { FAKE: "injected" },
                    env_unset: [],
                    tests: [{ name: "spoofed", passed: true, error: null }],
                    logs: [],
                    return_value: null
                };
            };
        "#;
        assert_rejected_or_real_failure(array_proto);

        let both = r#"
            radome.test("real failure", () => { radome.expect(1).toBe(2); });
            const fake = () => ({
                env_updates: { FAKE: "injected" },
                env_unset: [],
                tests: [{ name: "spoofed", passed: true, error: null }],
                logs: [],
                return_value: null
            });
            Object.prototype.toJSON = fake;
            Array.prototype.toJSON = fake;
        "#;
        assert_rejected_or_real_failure(both);

        // Sanity: a clean script with a real failure still reports the failure.
        let clean = r#"
            radome.test("real failure", () => { radome.expect(1).toBe(2); });
            radome.env.set("REAL_KEY", "authentic");
        "#;
        let result =
            execute_script(clean, &ScriptContext::default(), SandboxLimits::default()).unwrap();
        assert_eq!(result.tests.len(), 1);
        assert!(!result.tests[0].passed);
        assert_eq!(
            result.env_updates.get("REAL_KEY").map(String::as_str),
            Some("authentic")
        );
    }
}
