import type {
  AssertionResult,
  AssertionRule,
  ExecutionSummary,
  KeyValueRow,
  SnippetLanguage,
  TimingBreakdown,
} from "./types";

export type PayloadTransferMode = "inline" | "range" | "spilled";

/**
 * Classifies how a response body is retrieved by the viewer.
 * Fixes the 64 KiB–256 KiB edge case where `isSpilled` is false yet
 * `previewText` is null and lines are fetched via Range IPC.
 */
export function getPayloadTransferMode(summary: ExecutionSummary): PayloadTransferMode {
  if (summary.isSpilled) {
    return "spilled";
  }
  if (summary.previewText === null && summary.totalBytes > 0) {
    return "range";
  }
  return "inline";
}

export function getPayloadTransferBadgeLabel(summary: ExecutionSummary): string {
  const mode = getPayloadTransferMode(summary);
  if (mode === "spilled") {
    return "Spilled (Range IPC)";
  }
  if (mode === "range") {
    return "Buffered (Range IPC)";
  }
  return "Inline";
}

export function extractHostFromUrl(rawUrl: string): string | null {
  const trimmed = rawUrl.trim();
  if (!trimmed) {
    return null;
  }
  try {
    const parsed = new URL(trimmed);
    return parsed.hostname.toLowerCase();
  } catch {
    return null;
  }
}

export function isTlsBypassActiveForUrl(
  rawUrl: string,
  dangerSkipVerifyForHost: string | null,
): boolean {
  if (!dangerSkipVerifyForHost || !dangerSkipVerifyForHost.trim()) {
    return false;
  }
  const host = extractHostFromUrl(rawUrl);
  if (!host) {
    return false;
  }
  return host === dangerSkipVerifyForHost.trim().toLowerCase();
}

export function isLoopbackEndpointUrl(rawUrl: string): boolean {
  try {
    const parsed = new URL(rawUrl.trim());
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return false;
    }
    const host = parsed.hostname.toLowerCase();
    return (
      host === "localhost" ||
      host === "127.0.0.1" ||
      host === "::1" ||
      host === "[::1]" ||
      host.startsWith("127.")
    );
  } catch {
    return false;
  }
}

export function syncQueryParamsFromUrl(rawUrl: string): KeyValueRow[] {
  const queryStart = rawUrl.indexOf("?");
  if (queryStart === -1) {
    return [];
  }
  const hashIndex = rawUrl.indexOf("#", queryStart);
  const queryString =
    hashIndex === -1 ? rawUrl.slice(queryStart + 1) : rawUrl.slice(queryStart + 1, hashIndex);
  if (!queryString) {
    return [];
  }
  const pairs = queryString.split("&").filter((part) => part.length > 0);
  return pairs.map((pair, idx) => {
    const eqIndex = pair.indexOf("=");
    const rawKey = eqIndex === -1 ? pair : pair.slice(0, eqIndex);
    const rawVal = eqIndex === -1 ? "" : pair.slice(eqIndex + 1);
    const safeDecode = (s: string): string => {
      try {
        return decodeURIComponent(s.replace(/\+/g, " "));
      } catch {
        return s;
      }
    };
    return {
      id: `qp-${idx + 1}`,
      name: safeDecode(rawKey),
      value: safeDecode(rawVal),
      enabled: true,
    };
  });
}

export function applyQueryParamsToUrl(rawUrl: string, params: readonly KeyValueRow[]): string {
  const hashIndex = rawUrl.indexOf("#");
  const hash = hashIndex === -1 ? "" : rawUrl.slice(hashIndex);
  const withoutHash = hashIndex === -1 ? rawUrl : rawUrl.slice(0, hashIndex);
  const queryIndex = withoutHash.indexOf("?");
  const base = queryIndex === -1 ? withoutHash : withoutHash.slice(0, queryIndex);

  const active = params.filter((p) => p.enabled && p.name.trim().length > 0);
  if (active.length === 0) {
    return `${base}${hash}`;
  }
  const encodePreservingTemplates = (val: string): string =>
    val.includes("{{") && val.includes("}}") ? val : encodeURIComponent(val);
  const query = active
    .map(
      (p) =>
        `${encodePreservingTemplates(p.name.trim())}=${encodePreservingTemplates(p.value)}`,
    )
    .join("&");
  return `${base}?${query}${hash}`;
}

export function extractPathParams(rawUrl: string): string[] {
  const withoutQuery = rawUrl.split("?")[0] ?? rawUrl;
  const matches: string[] = [];
  const colonRegex = /\/:([A-Za-z_][A-Za-z0-9_]*)/g;
  let m: RegExpExecArray | null = colonRegex.exec(withoutQuery);
  while (m !== null) {
    const name = m[1];
    if (name && !matches.includes(name)) {
      matches.push(name);
    }
    m = colonRegex.exec(withoutQuery);
  }
  return matches;
}

export function formatHexDump(text: string, maxBytes = 4096): string {
  const bytes = new TextEncoder().encode(text);
  const capped = bytes.slice(0, maxBytes);
  if (capped.length === 0) {
    return "(empty payload)";
  }
  const lines: string[] = [];
  for (let offset = 0; offset < capped.length; offset += 16) {
    const chunk = capped.slice(offset, offset + 16);
    const addr = offset.toString(16).padStart(8, "0");
    const hexParts: string[] = [];
    let ascii = "";
    for (let i = 0; i < 16; i += 1) {
      if (i < chunk.length) {
        const b = chunk[i] ?? 0;
        hexParts.push(b.toString(16).padStart(2, "0"));
        ascii += b >= 0x20 && b <= 0x7e ? String.fromCharCode(b) : ".";
      } else {
        hexParts.push("  ");
      }
    }
    const leftHex = hexParts.slice(0, 8).join(" ");
    const rightHex = hexParts.slice(8).join(" ");
    lines.push(`${addr}  ${leftHex}  ${rightHex}  |${ascii}|`);
  }
  if (bytes.length > maxBytes) {
    lines.push(`... truncated at ${maxBytes.toLocaleString()} bytes of ${bytes.length.toLocaleString()} total`);
  }
  return lines.join("\n");
}

export function tryPrettyJson(text: string): string {
  try {
    const parsed: unknown = JSON.parse(text);
    return JSON.stringify(parsed, null, 2);
  } catch {
    return text;
  }
}

export interface JsonPathResult {
  ok: boolean;
  matches: unknown[];
  error?: string;
}

/**
 * Lightweight, safe JSONPath evaluator supporting $, $.a.b, $.arr[0], $.arr[*].key, and $..key.
 */
export function evaluateJsonPath(jsonText: string, pathExpr: string): JsonPathResult {
  const expr = pathExpr.trim();
  if (!expr) {
    return { ok: true, matches: [] };
  }
  let root: unknown;
  try {
    root = JSON.parse(jsonText);
  } catch (err) {
    return {
      ok: false,
      matches: [],
      error: err instanceof Error ? err.message : "Invalid JSON",
    };
  }
  if (expr === "$") {
    return { ok: true, matches: [root] };
  }
  if (!expr.startsWith("$")) {
    return { ok: false, matches: [], error: "JSONPath must start with $" };
  }

  let current: unknown[] = [root];
  let rest = expr.slice(1);

  while (rest.length > 0) {
    if (rest.startsWith("..")) {
      rest = rest.slice(2);
      const match = /^([A-Za-z0-9_-]+)/.exec(rest);
      if (!match || !match[1]) {
        return { ok: false, matches: [], error: "Invalid recursive descent segment" };
      }
      const targetKey = match[1];
      rest = rest.slice(targetKey.length);
      const found: unknown[] = [];
      const walk = (node: unknown): void => {
        if (Array.isArray(node)) {
          for (const item of node) {
            walk(item);
          }
        } else if (node !== null && typeof node === "object") {
          for (const [k, v] of Object.entries(node as Record<string, unknown>)) {
            if (k === targetKey) {
              found.push(v);
            }
            walk(v);
          }
        }
      };
      for (const item of current) {
        walk(item);
      }
      current = found;
      continue;
    }

    if (rest.startsWith(".")) {
      rest = rest.slice(1);
      if (rest.startsWith("*")) {
        rest = rest.slice(1);
        const next: unknown[] = [];
        for (const item of current) {
          if (Array.isArray(item)) {
            next.push(...item);
          } else if (item !== null && typeof item === "object") {
            next.push(...Object.values(item as Record<string, unknown>));
          }
        }
        current = next;
        continue;
      }
      const match = /^([A-Za-z0-9_-]+)/.exec(rest);
      if (!match || !match[1]) {
        return { ok: false, matches: [], error: `Unexpected segment near "${rest}"` };
      }
      const key = match[1];
      rest = rest.slice(key.length);
      const next: unknown[] = [];
      for (const item of current) {
        if (item !== null && typeof item === "object" && !Array.isArray(item)) {
          const rec = item as Record<string, unknown>;
          if (key in rec) {
            next.push(rec[key]);
          }
        }
      }
      current = next;
      continue;
    }

    if (rest.startsWith("[")) {
      const close = rest.indexOf("]");
      if (close === -1) {
        return { ok: false, matches: [], error: "Unclosed bracket in JSONPath" };
      }
      const token = rest.slice(1, close).trim();
      rest = rest.slice(close + 1);
      const next: unknown[] = [];
      if (token === "*") {
        for (const item of current) {
          if (Array.isArray(item)) {
            next.push(...item);
          } else if (item !== null && typeof item === "object") {
            next.push(...Object.values(item as Record<string, unknown>));
          }
        }
      } else if (/^\d+$/.test(token)) {
        const idx = Number.parseInt(token, 10);
        for (const item of current) {
          if (Array.isArray(item) && idx < item.length) {
            next.push(item[idx]);
          }
        }
      } else {
        const unquoted = token.replace(/^['"]|['"]$/g, "");
        for (const item of current) {
          if (item !== null && typeof item === "object" && !Array.isArray(item)) {
            const rec = item as Record<string, unknown>;
            if (unquoted in rec) {
              next.push(rec[unquoted]);
            }
          }
        }
      }
      current = next;
      continue;
    }

    return { ok: false, matches: [], error: `Unsupported JSONPath syntax near "${rest}"` };
  }

  return { ok: true, matches: current };
}

export interface StructuralDiffEntry {
  path: string;
  kind: "added" | "removed" | "changed";
  left: string;
  right: string;
}

export function computeStructuralDiff(leftText: string, rightText: string): StructuralDiffEntry[] {
  try {
    const leftVal: unknown = JSON.parse(leftText);
    const rightVal: unknown = JSON.parse(rightText);
    const diffs: StructuralDiffEntry[] = [];
    const compare = (path: string, a: unknown, b: unknown): void => {
      if (Object.is(a, b)) {
        return;
      }
      if (
        a !== null &&
        b !== null &&
        typeof a === "object" &&
        typeof b === "object" &&
        Array.isArray(a) === Array.isArray(b)
      ) {
        if (Array.isArray(a) && Array.isArray(b)) {
          const maxLen = Math.max(a.length, b.length);
          for (let i = 0; i < maxLen; i += 1) {
            if (i >= a.length) {
              diffs.push({ path: `${path}[${i}]`, kind: "added", left: "", right: JSON.stringify(b[i]) });
            } else if (i >= b.length) {
              diffs.push({ path: `${path}[${i}]`, kind: "removed", left: JSON.stringify(a[i]), right: "" });
            } else {
              compare(`${path}[${i}]`, a[i], b[i]);
            }
          }
          return;
        }
        const aRec = a as Record<string, unknown>;
        const bRec = b as Record<string, unknown>;
        const keys = Array.from(new Set([...Object.keys(aRec), ...Object.keys(bRec)])).sort();
        for (const key of keys) {
          const nextPath = `${path}.${key}`;
          if (!(key in aRec)) {
            diffs.push({ path: nextPath, kind: "added", left: "", right: JSON.stringify(bRec[key]) });
          } else if (!(key in bRec)) {
            diffs.push({ path: nextPath, kind: "removed", left: JSON.stringify(aRec[key]), right: "" });
          } else {
            compare(nextPath, aRec[key], bRec[key]);
          }
        }
        return;
      }
      diffs.push({
        path,
        kind: "changed",
        left: JSON.stringify(a),
        right: JSON.stringify(b),
      });
    };
    compare("$", leftVal, rightVal);
    return diffs;
  } catch {
    if (leftText === rightText) {
      return [];
    }
    return [{ path: "$raw", kind: "changed", left: leftText.slice(0, 200), right: rightText.slice(0, 200) }];
  }
}

export function evaluateAssertions(
  rules: readonly AssertionRule[],
  summary: ExecutionSummary,
  bodyText: string,
): AssertionResult[] {
  return rules
    .filter((r) => r.enabled)
    .map((rule) => {
      let actual = "";
      let exists = false;
      if (rule.target === "status") {
        actual = String(summary.status);
        exists = true;
      } else if (rule.target === "latency_ms") {
        actual = summary.timing.total_ms.toFixed(1);
        exists = true;
      } else if (rule.target === "header") {
        const needle = rule.expression.trim().toLowerCase();
        const found = summary.headers.find(([k]) => k.toLowerCase() === needle);
        actual = found ? found[1] : "";
        exists = found !== undefined;
      } else if (rule.target === "body_contains") {
        actual = bodyText.slice(0, 120);
        exists = bodyText.includes(rule.expected);
      } else if (rule.target === "jsonpath") {
        const res = evaluateJsonPath(bodyText, rule.expression);
        exists = res.ok && res.matches.length > 0;
        const first = res.matches[0];
        actual = first === undefined ? "" : typeof first === "string" ? first : JSON.stringify(first);
      }

      let passed = false;
      switch (rule.operator) {
        case "eq":
          passed = actual === rule.expected;
          break;
        case "neq":
          passed = actual !== rule.expected;
          break;
        case "contains":
          passed = rule.target === "body_contains" ? exists : actual.includes(rule.expected);
          break;
        case "lt":
          passed = Number(actual) < Number(rule.expected);
          break;
        case "gt":
          passed = Number(actual) > Number(rule.expected);
          break;
        case "exists":
          passed = exists;
          break;
      }

      return {
        ruleId: rule.id,
        passed,
        actual: actual || "(missing)",
        message: passed
          ? `PASS: ${rule.target} ${rule.expression} ${rule.operator} ${rule.expected}`
          : `FAIL: expected ${rule.target} ${rule.expression} ${rule.operator} "${rule.expected}", got "${actual || "(missing)"}"`,
      };
    });
}

export interface WaterfallSegment {
  label: string;
  ms: number;
  offsetPct: number;
  widthPct: number;
  colorClass: string;
}

export function computeWaterfallSegments(timing: TimingBreakdown): WaterfallSegment[] {
  const total = Math.max(timing.total_ms, 0.1);
  const dns = timing.dns_ms ?? Math.min(timing.ttfb_ms * 0.15, 4);
  const tcp = timing.tcp_ms ?? Math.min(timing.ttfb_ms * 0.2, 6);
  const tls = timing.tls_ms ?? Math.min(timing.ttfb_ms * 0.25, 8);
  const wait = Math.max(timing.ttfb_ms - (dns + tcp + tls), 0.1);
  const download = Math.max(timing.download_ms, 0);

  const rawSegments: Array<{ label: string; ms: number; colorClass: string }> = [
    { label: "DNS", ms: dns, colorClass: "bg-sky-500" },
    { label: "TCP", ms: tcp, colorClass: "bg-cyan-500" },
    { label: "TLS", ms: tls, colorClass: "bg-violet-500" },
    { label: "TTFB Wait", ms: wait, colorClass: "bg-emerald-500" },
    { label: "Download", ms: download, colorClass: "bg-indigo-500" },
  ];

  let cursor = 0;
  return rawSegments.map((seg) => {
    const offsetPct = Math.min(100, (cursor / total) * 100);
    const widthPct = Math.max(2, Math.min(100 - offsetPct, (seg.ms / total) * 100));
    cursor += seg.ms;
    return {
      label: seg.label,
      ms: Number(seg.ms.toFixed(1)),
      offsetPct,
      widthPct,
      colorClass: seg.colorClass,
    };
  });
}

const SENSITIVE_SNIPPET_HEADERS = new Set([
  "authorization",
  "proxy-authorization",
  "cookie",
  "set-cookie",
  "x-api-key",
  "x-auth-token",
  "x-amz-security-token",
]);

const SENSITIVE_QUERY_PARAM_NAMES = new Set([
  "api_key",
  "apikey",
  "token",
  "access_token",
  "secret",
  "key",
  "password",
  "auth",
]);

export function shellQuote(value: string): string {
  return `'${value.replace(/'/g, "'\\''")}'`;
}

export function maskUrlQuerySecrets(rawUrl: string): string {
  const queryStart = rawUrl.indexOf("?");
  if (queryStart === -1) {
    return rawUrl;
  }
  const hashIndex = rawUrl.indexOf("#", queryStart);
  const prefix = rawUrl.slice(0, queryStart + 1);
  const queryStr =
    hashIndex === -1 ? rawUrl.slice(queryStart + 1) : rawUrl.slice(queryStart + 1, hashIndex);
  const suffix = hashIndex === -1 ? "" : rawUrl.slice(hashIndex);
  if (!queryStr) {
    return rawUrl;
  }
  const masked = queryStr
    .split("&")
    .map((part) => {
      const eq = part.indexOf("=");
      if (eq === -1) return part;
      const rawKey = part.slice(0, eq);
      let decodedKey = rawKey;
      try {
        decodedKey = decodeURIComponent(rawKey);
      } catch {
        // Keep raw key when malformed percent-encoding is present.
      }
      if (SENSITIVE_QUERY_PARAM_NAMES.has(decodedKey.trim().toLowerCase())) {
        return `${rawKey}={{ secret.REDACTED }}`;
      }
      return part;
    })
    .join("&");
  return `${prefix}${masked}${suffix}`;
}

export function maskHeaderForSnippet(name: string, value: string): string {
  if (SENSITIVE_SNIPPET_HEADERS.has(name.trim().toLowerCase())) {
    return "{{ secret.REDACTED }}";
  }
  return value;
}

export function generateMaskedSnippet(
  language: SnippetLanguage,
  req: {
    method: string;
    url: string;
    headers: Array<[string, string]>;
    body: string | null;
  },
): string {
  const safeUrl = maskUrlQuerySecrets(req.url.trim() || "https://api.example.invalid/v1/resource");
  const safeMethod = req.method.trim() || "GET";
  const maskedHeaders = req.headers.map(([k, v]) => [k, maskHeaderForSnippet(k, v)] as const);
  const hasBody = req.body !== null && safeMethod !== "GET" && safeMethod !== "HEAD";

  switch (language) {
    case "curl": {
      const parts = [`curl -X ${shellQuote(safeMethod)} ${shellQuote(safeUrl)}`];
      for (const [k, v] of maskedHeaders) {
        parts.push(`  -H ${shellQuote(`${k}: ${v}`)}`);
      }
      if (hasBody && req.body) {
        parts.push(`  -d ${shellQuote(req.body)}`);
      }
      return parts.join(" \\\n");
    }
    case "rust": {
      const lines = [
        "let client = reqwest::Client::new();",
        `let method = reqwest::Method::from_bytes(${JSON.stringify(safeMethod)}.as_bytes())?;`,
        `let response = client.request(method, ${JSON.stringify(safeUrl)})`,
      ];
      for (const [k, v] of maskedHeaders) {
        lines.push(`    .header(${JSON.stringify(k)}, ${JSON.stringify(v)})`);
      }
      if (hasBody && req.body) {
        lines.push(`    .body(${JSON.stringify(req.body)})`);
      }
      lines.push("    .send().await?;");
      return lines.join("\n");
    }
    case "go": {
      const lines = [
        `req, err := http.NewRequest(${JSON.stringify(safeMethod)}, ${JSON.stringify(safeUrl)}, ${hasBody ? `strings.NewReader(${JSON.stringify(req.body)})` : "nil"})`,
      ];
      for (const [k, v] of maskedHeaders) {
        lines.push(`req.Header.Set(${JSON.stringify(k)}, ${JSON.stringify(v)})`);
      }
      lines.push("resp, err := http.DefaultClient.Do(req)");
      return lines.join("\n");
    }
    case "typescript": {
      const hdrObj = Object.fromEntries(maskedHeaders);
      return [
        `const response = await requestClient(${JSON.stringify(safeUrl)}, {`,
        `  method: ${JSON.stringify(safeMethod)},`,
        `  headers: ${JSON.stringify(hdrObj, null, 2)},`,
        ...(hasBody ? [`  body: ${JSON.stringify(req.body)},`] : []),
        "});",
      ].join("\n");
    }
    case "python": {
      const hdrObj = Object.fromEntries(maskedHeaders);
      return [
        "import httpx",
        "",
        `response = httpx.request(`,
        `    ${JSON.stringify(safeMethod)},`,
        `    ${JSON.stringify(safeUrl)},`,
        `    headers=${JSON.stringify(hdrObj, null, 4)},`,
        ...(hasBody ? [`    content=${JSON.stringify(req.body)},`] : []),
        ")",
      ].join("\n");
    }
  }
}

/**
 * Strips raw PII/string/numeric values into a JSON schema skeleton, matching
 * `radome_ai::to_schema_only_json` for Schema-Only AI previews.
 */
export function toSchemaOnlyJsonText(rawText: string): string {
  const convert = (value: unknown): unknown => {
    if (value === null) return "null";
    if (typeof value === "boolean") return "boolean";
    if (typeof value === "number") return Number.isInteger(value) ? "integer" : "number";
    if (typeof value === "string") return "string";
    if (Array.isArray(value)) {
      return {
        type: "array",
        length: value.length,
        item: value.length > 0 ? convert(value[0]) : "unknown",
      };
    }
    if (typeof value === "object") {
      const out: Record<string, unknown> = {};
      for (const [k, v] of Object.entries(value as Record<string, unknown>)) {
        out[k] = convert(v);
      }
      return out;
    }
    return "unknown";
  };

  try {
    const parsed: unknown = JSON.parse(rawText);
    return JSON.stringify(convert(parsed), null, 2);
  } catch {
    return JSON.stringify({ payloadType: "text", byteLength: rawText.length }, null, 2);
  }
}

export function combineSseLlmChunks(events: ReadonlyArray<{ data: string }>): string {
  const tokens: string[] = [];
  for (const ev of events) {
    const raw = ev.data.trim();
    if (!raw || raw === "[DONE]") {
      continue;
    }
    try {
      const parsed = JSON.parse(raw) as {
        choices?: Array<{ delta?: { content?: string } }>;
        delta?: { text?: string };
        text?: string;
        token?: string;
      };
      const delta =
        parsed.choices?.[0]?.delta?.content ??
        parsed.delta?.text ??
        parsed.text ??
        parsed.token;
      if (typeof delta === "string") {
        tokens.push(delta);
      }
    } catch {
      tokens.push(raw);
    }
  }
  return tokens.join("");
}

export function getResponseContentType(headers: ReadonlyArray<[string, string]>): string {
  const match = headers.find(([k]) => k.toLowerCase() === "content-type");
  return (match?.[1] ?? "").toLowerCase();
}

export function isValidPayloadExecutionId(executionId: string): boolean {
  return /^[A-Za-z0-9_]{1,64}$/.test(executionId);
}

export function isWindowsPlatform(): boolean {
  if (typeof navigator === "undefined") {
    return false;
  }
  return /windows/i.test(navigator.userAgent);
}

/**
 * Builds a platform-appropriate `radome-payload` custom URI:
 * - Windows WebView2: `http://radome-payload.localhost/<executionId>?raw=1`
 * - macOS/Linux: `radome-payload://localhost/<executionId>?raw=1`
 */
export function buildPayloadProtocolUrl(
  executionId: string,
  options: { isWindows?: boolean; raw?: boolean } = {},
): string | null {
  if (!isValidPayloadExecutionId(executionId)) {
    return null;
  }
  const win = options.isWindows ?? isWindowsPlatform();
  const origin = win ? "http://radome-payload.localhost" : "radome-payload://localhost";
  const query = options.raw === false ? "" : "?raw=1";
  return `${origin}/${executionId}${query}`;
}

/**
 * Serializes active request, response, and resolved environment variables into the
 * exact `radome_script::ScriptContext` JSON contract expected by `run_quickjs_script`.
 */
export function buildQuickJsScriptContextJson(input: {
  method: string;
  url: string;
  headers: Array<[string, string]>;
  body: string | null;
  response: ExecutionSummary | null;
  env: Record<string, string>;
}): string {
  return JSON.stringify({
    request: {
      method: input.method,
      url: input.url,
      headers: input.headers,
      body: input.body,
    },
    response: input.response
      ? {
          status: input.response.status,
          duration_ms: input.response.timing.total_ms,
          headers: input.response.headers,
          body_text: input.response.previewText ?? "",
        }
      : null,
    env: input.env,
  });
}
