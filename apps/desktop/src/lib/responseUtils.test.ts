import { describe, expect, it } from "vitest";
import {
  applyQueryParamsToUrl,
  buildPayloadProtocolUrl,
  buildQuickJsScriptContextJson,
  combineSseLlmChunks,
  computeStructuralDiff,
  computeWaterfallSegments,
  evaluateAssertions,
  evaluateJsonPath,
  extractPathParams,
  formatHexDump,
  generateMaskedSnippet,
  getPayloadTransferBadgeLabel,
  getPayloadTransferMode,
  isLoopbackEndpointUrl,
  isTlsBypassActiveForUrl,
  syncQueryParamsFromUrl,
  toSchemaOnlyJsonText,
} from "./responseUtils";
import type { AssertionRule, ExecutionSummary } from "./types";

function makeSummary(overrides: Partial<ExecutionSummary> = {}): ExecutionSummary {
  return {
    executionId: "exec_01",
    status: 200,
    finalUrl: "https://api.example.invalid/v1/users",
    headers: [
      ["content-type", "application/json"],
      ["x-request-id", "req-99"],
    ],
    totalBytes: 32,
    totalLines: 1,
    sha256Hex: "a".repeat(64),
    timing: { ttfb_ms: 14, download_ms: 4, total_ms: 18, redirects_followed: 0 },
    isSpilled: false,
    previewText: '{"ok":true,"items":[{"name":"alpha"},{"name":"beta"}]}',
    ...overrides,
  };
}

describe("responseUtils", () => {
  it("classifies Inline, Buffered (Range IPC) 64-256 KiB, and Spilled payloads accurately", () => {
    expect(getPayloadTransferMode(makeSummary({ isSpilled: false, previewText: "{}" }))).toBe(
      "inline",
    );
    expect(getPayloadTransferBadgeLabel(makeSummary({ isSpilled: false, previewText: "{}" }))).toBe(
      "Inline",
    );

    const buffered = makeSummary({ isSpilled: false, previewText: null, totalBytes: 120_000 });
    expect(getPayloadTransferMode(buffered)).toBe("range");
    expect(getPayloadTransferBadgeLabel(buffered)).toBe("Buffered (Range IPC)");

    const spilled = makeSummary({ isSpilled: true, previewText: null, totalBytes: 512_000 });
    expect(getPayloadTransferMode(spilled)).toBe("spilled");
    expect(getPayloadTransferBadgeLabel(spilled)).toBe("Spilled (Range IPC)");
  });

  it("syncs query params bidirectionally while preserving template syntax", () => {
    const parsed = syncQueryParamsFromUrl("https://api.example.invalid/items?page=2&token={{ env.TOK }}");
    expect(parsed).toHaveLength(2);
    expect(parsed[0]).toMatchObject({ name: "page", value: "2", enabled: true });
    expect(parsed[1]).toMatchObject({ name: "token", value: "{{ env.TOK }}", enabled: true });

    const rebuilt = applyQueryParamsToUrl("https://api.example.invalid/items?old=1#top", parsed);
    expect(rebuilt).toBe("https://api.example.invalid/items?page=2&token={{ env.TOK }}#top");
    expect(extractPathParams("https://api.example.invalid/orgs/:orgId/users/:userId?a=1")).toEqual([
      "orgId",
      "userId",
    ]);
  });

  it("enforces strict per-host TLS bypass matching and loopback detection", () => {
    expect(isTlsBypassActiveForUrl("https://dev.local:8443/v1", "dev.local")).toBe(true);
    expect(isTlsBypassActiveForUrl("https://prod.example.com/v1", "dev.local")).toBe(false);
    expect(isTlsBypassActiveForUrl("https://dev.local/v1", null)).toBe(false);

    expect(isLoopbackEndpointUrl("http://127.0.0.1:11434/api/chat")).toBe(true);
    expect(isLoopbackEndpointUrl("http://localhost:8000/v1")).toBe(true);
    expect(isLoopbackEndpointUrl("https://api.openai.com/v1/chat/completions")).toBe(false);
    expect(isLoopbackEndpointUrl("file://localhost/etc/passwd")).toBe(false);
    expect(isLoopbackEndpointUrl("ftp://127.0.0.1/file")).toBe(false);
  });

  it("evaluates JSONPath, structural diffs, hex dump, and declarative assertions", () => {
    const json = '{"ok":true,"items":[{"name":"alpha"},{"name":"beta"}]}';
    expect(evaluateJsonPath(json, "$.ok")).toEqual({ ok: true, matches: [true] });
    expect(evaluateJsonPath(json, "$.items[*].name")).toEqual({
      ok: true,
      matches: ["alpha", "beta"],
    });
    expect(evaluateJsonPath(json, "$..name")).toEqual({
      ok: true,
      matches: ["alpha", "beta"],
    });
    expect(evaluateJsonPath(json, "badpath").ok).toBe(false);

    const diffs = computeStructuralDiff(
      '{"a":1,"b":"old","c":true}',
      '{"a":1,"b":"new","d":42}',
    );
    expect(diffs).toEqual([
      { path: "$.b", kind: "changed", left: '"old"', right: '"new"' },
      { path: "$.c", kind: "removed", left: "true", right: "" },
      { path: "$.d", kind: "added", left: "", right: "42" },
    ]);

    expect(formatHexDump("Hi")).toContain("48 69");
    expect(formatHexDump("Hi")).toContain("|Hi|");

    const rules: AssertionRule[] = [
      { id: "r1", target: "status", expression: "", operator: "eq", expected: "200", enabled: true },
      { id: "r2", target: "jsonpath", expression: "$.ok", operator: "eq", expected: "true", enabled: true },
      { id: "r3", target: "header", expression: "x-request-id", operator: "contains", expected: "req-", enabled: true },
      { id: "r4", target: "latency_ms", expression: "", operator: "lt", expected: "10", enabled: true },
    ];
    const results = evaluateAssertions(rules, makeSummary(), json);
    expect(results.map((r) => r.passed)).toEqual([true, true, true, false]);
  });

  it("masks sensitive headers and query params and escapes all languages safely", () => {
    const req = {
      method: "POST",
      url: "https://api.example.invalid/v1/orders?api_key=raw_key&token=tok_1&page=2&q='quoted'",
      headers: [
        ["Authorization", "Bearer super-secret-jwt"],
        ["X-Api-Key", "raw-key-123"],
        ["X-Auth-Token", "auth-tok-xyz"],
        ["X-Amz-Security-Token", "aws-session-secret"],
        ["X-Note", "it's \"quoted\""],
        ["Accept", "application/json"],
      ] as Array<[string, string]>,
      body: '{"qty":2,"note":"a\'b"}',
    };

    const curl = generateMaskedSnippet("curl", req);
    expect(curl).not.toContain("super-secret-jwt");
    expect(curl).not.toContain("raw-key-123");
    expect(curl).not.toContain("auth-tok-xyz");
    expect(curl).not.toContain("aws-session-secret");
    expect(curl).not.toContain("raw_key");
    expect(curl).not.toContain("tok_1");
    expect(curl).toContain("api_key={{ secret.REDACTED }}");
    expect(curl).toContain("token={{ secret.REDACTED }}");
    expect(curl).toContain("page=2");
    expect(curl).toContain("Accept: application/json");
    expect(curl).toContain("'\\''quoted'\\''");
    expect(curl).toContain("it'\\''s");

    for (const lang of ["rust", "go", "typescript", "python"] as const) {
      const code = generateMaskedSnippet(lang, req);
      expect(code).not.toContain("super-secret-jwt");
      expect(code).not.toContain("auth-tok-xyz");
      expect(code).not.toContain("aws-session-secret");
      expect(code).not.toContain("raw_key");
      expect(code).toContain('\\"quoted\\"');
    }

    const schema = toSchemaOnlyJsonText('{"email":"alice@example.invalid","age":31,"roles":["admin"]}');
    expect(schema).not.toContain("alice@example.invalid");
    expect(schema).not.toContain("admin");
    expect(schema).toContain('"email": "string"');
    expect(schema).toContain('"age": "integer"');
  });

  it("combines SSE LLM chunks, builds waterfall segments, and validates payload protocol URIs", () => {
    const combined = combineSseLlmChunks([
      { data: '{"choices":[{"delta":{"content":"Hello "}}]}' },
      { data: '{"choices":[{"delta":{"content":"Radome"}}]}' },
      { data: "[DONE]" },
    ]);
    expect(combined).toBe("Hello Radome");

    const segments = computeWaterfallSegments({
      ttfb_ms: 20,
      download_ms: 10,
      total_ms: 30,
      redirects_followed: 0,
    });
    expect(segments).toHaveLength(5);
    expect(segments.map((s) => s.label)).toEqual(["DNS", "TCP", "TLS", "TTFB Wait", "Download"]);

    expect(buildPayloadProtocolUrl("exec_01ABC", { isWindows: false })).toBe(
      "radome-payload://localhost/exec_01ABC?raw=1",
    );
    expect(buildPayloadProtocolUrl("exec_01ABC", { isWindows: true })).toBe(
      "http://radome-payload.localhost/exec_01ABC?raw=1",
    );
    expect(buildPayloadProtocolUrl("../evil")).toBeNull();
  });

  it("serializes QuickJS ScriptContext JSON matching radome_script::ScriptContext", () => {
    const raw = buildQuickJsScriptContextJson({
      method: "POST",
      url: "https://api.example.invalid/v1/users",
      headers: [["Accept", "application/json"]],
      body: '{"name":"alice"}',
      response: makeSummary({ status: 201 }),
      env: { BASE_URL: "https://api.example.invalid" },
    });
    const parsed = JSON.parse(raw) as {
      request: { method: string; url: string; headers: Array<[string, string]>; body: string | null };
      response: { status: number; duration_ms: number; headers: Array<[string, string]>; body_text: string } | null;
      env: Record<string, string>;
    };
    expect(parsed).toEqual({
      request: {
        method: "POST",
        url: "https://api.example.invalid/v1/users",
        headers: [["Accept", "application/json"]],
        body: '{"name":"alice"}',
      },
      response: {
        status: 201,
        duration_ms: 18,
        headers: [
          ["content-type", "application/json"],
          ["x-request-id", "req-99"],
        ],
        body_text: '{"ok":true,"items":[{"name":"alpha"},{"name":"beta"}]}',
      },
      env: { BASE_URL: "https://api.example.invalid" },
    });

    const withoutResponse = JSON.parse(
      buildQuickJsScriptContextJson({
        method: "GET",
        url: "https://api.example.invalid/v1/health",
        headers: [],
        body: null,
        response: null,
        env: {},
      }),
    ) as { response: unknown };
    expect(withoutResponse.response).toBeNull();
  });
});
