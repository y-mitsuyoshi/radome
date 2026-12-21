import { describe, expect, it } from "vitest";
import {
  applyQueryParamsToUrl,
  buildPayloadProtocolUrl,
  buildQuickJsScriptContextJson,
  classifyImageContentType,
  combineSseLlmChunks,
  computeStructuralDiff,
  computeWaterfallSegments,
  detectMimeFromFileName,
  evaluateAssertions,
  evaluateJsonPath,
  extractPathParams,
  formatHexDump,
  generateMaskedSnippet,
  getPayloadTransferBadgeLabel,
  getPayloadTransferMode,
  isLoopbackEndpointUrl,
  isProductionEnvName,
  isTlsBypassActiveForUrl,
  parseCurlCommand,
  previewResolvedUrlLocally,
  shouldDownloadViaPayloadProtocol,
  syncQueryParamsFromUrl,
  toSchemaOnlyJsonText,
  tryPrettyXml,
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

  it("accepts only strict loopback hosts and rejects lookalike, trailing-dot, and userinfo URLs", () => {
    expect(isLoopbackEndpointUrl("http://127.0.0.1/")).toBe(true);
    expect(isLoopbackEndpointUrl("http://127.0.0.2:8080/health")).toBe(true);
    // WHATWG URL normalization turns shorthand loopback forms into 127.0.0.1.
    expect(isLoopbackEndpointUrl("http://127.1/")).toBe(true);
    expect(isLoopbackEndpointUrl("https://[::1]:8443/")).toBe(true);

    expect(isLoopbackEndpointUrl("http://127.evil.example/")).toBe(false);
    expect(isLoopbackEndpointUrl("http://127.0.0.1.evil.example/")).toBe(false);
    expect(isLoopbackEndpointUrl("http://localhost.evil.example/")).toBe(false);
    expect(isLoopbackEndpointUrl("http://localhost./")).toBe(false);
    expect(isLoopbackEndpointUrl("http://evil.example@127.0.0.1/")).toBe(false);
    expect(isLoopbackEndpointUrl("http://127.0.0.1@evil.example/")).toBe(false);
    expect(isLoopbackEndpointUrl("http://127.0.0.1:80@evil.example/")).toBe(false);
    expect(isLoopbackEndpointUrl("http://192.168.1.10/")).toBe(false);
    expect(isLoopbackEndpointUrl("http://0.0.0.0/")).toBe(false);
    expect(isLoopbackEndpointUrl("http://[::2]/")).toBe(false);
    expect(isLoopbackEndpointUrl("not a url")).toBe(false);
  });

  it("generates unique query param ids across repeated URL syncs", () => {
    const first = syncQueryParamsFromUrl("https://api.example.invalid/items?page=1&sort=asc");
    const second = syncQueryParamsFromUrl("https://api.example.invalid/items?page=2&sort=desc");
    const ids = [...first, ...second].map((row) => row.id);
    expect(ids).toHaveLength(4);
    expect(new Set(ids).size).toBe(4);
    expect(ids.every((id) => id.length > 0)).toBe(true);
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

  it("does not resolve inherited prototype properties in JSONPath", () => {
    expect(evaluateJsonPath("{}", "$.toString")).toEqual({ ok: true, matches: [] });
    expect(evaluateJsonPath("{}", "$.constructor")).toEqual({ ok: true, matches: [] });
    expect(evaluateJsonPath("{}", "$['__proto__']")).toEqual({ ok: true, matches: [] });
    expect(evaluateJsonPath("{}", "$.__proto__")).toEqual({ ok: true, matches: [] });
    expect(evaluateJsonPath('{"toString":"own"}', "$.toString")).toEqual({
      ok: true,
      matches: ["own"],
    });
  });

  it("fails JSONPath comparisons when the path is invalid or missing", () => {
    const makeRule = (
      id: string,
      expression: string,
      operator: AssertionRule["operator"],
      expected: string,
    ): AssertionRule => ({
      id,
      target: "jsonpath",
      expression,
      operator,
      expected,
      enabled: true,
    });

    const invalidJsonRules: AssertionRule[] = [
      makeRule("a", "$.ok", "neq", "x"),
      makeRule("b", "$.ok", "lt", "10"),
      makeRule("c", "$.ok", "gt", "-10"),
      makeRule("d", "$.ok", "eq", ""),
      makeRule("e", "$.ok", "exists", ""),
    ];
    expect(
      evaluateAssertions(invalidJsonRules, makeSummary(), "not-json").map((r) => r.passed),
    ).toEqual([false, false, false, false, false]);

    const missingPathRules: AssertionRule[] = [
      makeRule("m1", "$.missing", "neq", "x"),
      makeRule("m2", "$.missing", "lt", "10"),
      makeRule("m3", "$.missing", "gt", "-10"),
      makeRule("m4", "$.missing", "eq", ""),
      makeRule("m5", "$.missing", "exists", ""),
    ];
    expect(
      evaluateAssertions(missingPathRules, makeSummary(), '{"ok":true}').map((r) => r.passed),
    ).toEqual([false, false, false, false, false]);

    expect(
      evaluateAssertions(
        [makeRule("ok", "$.ok", "eq", "true")],
        makeSummary(),
        '{"ok":true}',
      )[0]?.passed,
    ).toBe(true);
  });

  it("requires existing headers for empty contains and compares full bodies for body_contains eq", () => {
    const longBody = `${"a".repeat(150)}-END`;
    const rules: AssertionRule[] = [
      {
        id: "h-empty-missing",
        target: "header",
        expression: "x-missing",
        operator: "contains",
        expected: "",
        enabled: true,
      },
      {
        id: "h-empty-present",
        target: "header",
        expression: "x-request-id",
        operator: "contains",
        expected: "",
        enabled: true,
      },
      {
        id: "h-missing",
        target: "header",
        expression: "x-missing",
        operator: "contains",
        expected: "req-",
        enabled: true,
      },
      {
        id: "body-eq-full",
        target: "body_contains",
        expression: "",
        operator: "eq",
        expected: longBody,
        enabled: true,
      },
      {
        id: "body-neq-full",
        target: "body_contains",
        expression: "",
        operator: "neq",
        expected: longBody,
        enabled: true,
      },
      {
        id: "body-contains",
        target: "body_contains",
        expression: "",
        operator: "contains",
        expected: "-END",
        enabled: true,
      },
    ];
    expect(evaluateAssertions(rules, makeSummary(), longBody).map((r) => r.passed)).toEqual([
      false,
      true,
      false,
      true,
      false,
      true,
    ]);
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

    for (const lang of ["rust", "go", "typescript", "python", "swift", "kotlin"] as const) {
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

  it("preserves raw whitespace in non-JSON SSE LLM chunks", () => {
    const combined = combineSseLlmChunks([
      { data: "  leading " },
      { data: ' {"choices":[{"delta":{"content":"json"}}]} ' },
      { data: "\n\ttabbed\n" },
      { data: " [DONE] " },
      { data: "   " },
    ]);
    expect(combined).toBe("  leading json\n\ttabbed\n");
  });

  it("treats HTTP methods case-insensitively when deciding snippet body inclusion", () => {
    const getSnippet = generateMaskedSnippet("curl", {
      method: "get",
      url: "https://api.example.invalid/v1/items",
      headers: [],
      body: '{"x":1}',
    });
    expect(getSnippet).not.toContain("-d ");

    const headSnippet = generateMaskedSnippet("typescript", {
      method: " head ",
      url: "https://api.example.invalid/v1/items",
      headers: [],
      body: '{"x":1}',
    });
    expect(headSnippet).not.toContain("body:");

    const postSnippet = generateMaskedSnippet("curl", {
      method: "post",
      url: "https://api.example.invalid/v1/items",
      headers: [],
      body: '{"x":1}',
    });
    expect(postSnippet).toContain("-d ");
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

  it("detects image/file MIME types, classifies image viewers, formats XML, parses cURL, and previews resolved URLs", () => {
    expect(detectMimeFromFileName("avatar.webp")).toBe("image/webp");
    expect(detectMimeFromFileName("photo.heic")).toBe("image/heic");
    expect(detectMimeFromFileName("vector.svg")).toBe("image/svg+xml");
    expect(detectMimeFromFileName("scan.tiff")).toBe("image/tiff");
    expect(detectMimeFromFileName("doc.pdf")).toBe("application/pdf");
    expect(detectMimeFromFileName("unknown")).toBe("application/octet-stream");

    expect(classifyImageContentType("image/png")).toBe("raster");
    expect(classifyImageContentType("image/avif; charset=binary")).toBe("raster");
    expect(classifyImageContentType("image/svg+xml")).toBe("svg");
    expect(classifyImageContentType("image/heic")).toBe("unsupported_raster");
    expect(classifyImageContentType("image/tiff")).toBe("unsupported_raster");
    expect(classifyImageContentType("application/json")).toBe("none");

    const prettyXml = tryPrettyXml("<root><item><name>Radome</name></item></root>");
    expect(prettyXml).toContain("  <item>\n    <name>Radome</name>");

    const parsedCurl = parseCurlCommand(
      `curl -X POST 'https://api.example.invalid/v1/orders' -H 'Content-Type: application/json' -H 'X-Platform: ios' -d '{"qty":2}'`,
    );
    expect(parsedCurl).toEqual({
      method: "POST",
      url: "https://api.example.invalid/v1/orders",
      headers: [
        ["Content-Type", "application/json"],
        ["X-Platform", "ios"],
      ],
      body: '{"qty":2}',
      bodyMode: "json",
    });

    const preview = previewResolvedUrlLocally(
      "{{ env.BASE_URL }}/v1/{{ env.MISSING }}?key={{ secret.API_TOKEN }}",
      { BASE_URL: "https://api.example.invalid" },
      new Set(["API_TOKEN"]),
    );
    expect(preview.maskedUrl).toBe("https://api.example.invalid/v1/{{ env.MISSING }}?key=••••••••");
    expect(preview.unresolvedVars).toEqual(["env.MISSING"]);

    expect(isProductionEnvName("production")).toBe(true);
    expect(isProductionEnvName("prod")).toBe(true);
    expect(isProductionEnvName("sandbox")).toBe(false);

    expect(shouldDownloadViaPayloadProtocol({ previewText: "PNG\uFFFD" }, "image/png")).toBe(true);
    expect(shouldDownloadViaPayloadProtocol({ previewText: "RAW" }, "application/pdf")).toBe(true);
    expect(
      shouldDownloadViaPayloadProtocol({ previewText: "RAW" }, "application/octet-stream"),
    ).toBe(true);
    expect(shouldDownloadViaPayloadProtocol({ previewText: "RAW" }, "audio/mpeg")).toBe(true);
    expect(shouldDownloadViaPayloadProtocol({ previewText: "RAW" }, "video/mp4")).toBe(true);
    expect(shouldDownloadViaPayloadProtocol({ previewText: null }, "application/json")).toBe(true);
    expect(shouldDownloadViaPayloadProtocol({ previewText: '{"ok":true}' }, "application/json")).toBe(
      false,
    );
  });
});
