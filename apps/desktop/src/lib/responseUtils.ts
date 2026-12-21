import type {
  AssertionResult,
  AssertionRule,
  CollectionFolderItem,
  CollectionNode,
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

function isStrictLoopbackHost(host: string): boolean {
  if (host === "localhost" || host === "::1" || host === "[::1]") {
    return true;
  }
  const parts = host.split(".");
  if (parts.length !== 4) {
    return false;
  }
  const octets: number[] = [];
  for (const part of parts) {
    if (!/^\d{1,3}$/.test(part)) {
      return false;
    }
    const value = Number(part);
    if (!Number.isInteger(value) || value < 0 || value > 255) {
      return false;
    }
    octets.push(value);
  }
  return octets[0] === 127;
}

export function isLoopbackEndpointUrl(rawUrl: string): boolean {
  try {
    const parsed = new URL(rawUrl.trim());
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return false;
    }
    if (parsed.username !== "" || parsed.password !== "") {
      return false;
    }
    return isStrictLoopbackHost(parsed.hostname.toLowerCase());
  } catch {
    return false;
  }
}

let queryParamIdCounter = 0;

export function createQueryParamId(): string {
  queryParamIdCounter += 1;
  return `qp-${queryParamIdCounter}`;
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
  return pairs.map((pair) => {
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
      id: createQueryParamId(),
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

export function formatHexDumpBytes(bytes: Uint8Array, maxBytes = 65536): string {
  const capped = bytes.subarray(0, maxBytes);
  if (capped.length === 0) {
    return "(empty payload)";
  }
  const lines: string[] = [];
  for (let offset = 0; offset < capped.length; offset += 16) {
    const chunk = capped.subarray(offset, offset + 16);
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
    lines.push(
      `... truncated at ${maxBytes.toLocaleString()} bytes of ${bytes.length.toLocaleString()} total`,
    );
  }
  return lines.join("\n");
}

export function formatHexDump(text: string, maxBytes = 4096): string {
  const bytes = new TextEncoder().encode(text);
  return formatHexDumpBytes(bytes, maxBytes);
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
          if (Object.hasOwn(rec, key)) {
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
            if (Object.hasOwn(rec, unquoted)) {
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
      let comparisonActual = "";
      let exists = false;
      let invalidTarget = false;
      if (rule.target === "status") {
        actual = String(summary.status);
        comparisonActual = actual;
        exists = true;
      } else if (rule.target === "latency_ms") {
        actual = summary.timing.total_ms.toFixed(1);
        comparisonActual = actual;
        exists = true;
      } else if (rule.target === "header") {
        const needle = rule.expression.trim().toLowerCase();
        const found = summary.headers.find(([k]) => k.toLowerCase() === needle);
        actual = found ? found[1] : "";
        comparisonActual = actual;
        exists = found !== undefined;
      } else if (rule.target === "body_contains") {
        actual = bodyText.slice(0, 120);
        comparisonActual = bodyText;
        exists = bodyText.includes(rule.expected);
      } else if (rule.target === "jsonpath") {
        const res = evaluateJsonPath(bodyText, rule.expression);
        exists = res.ok && res.matches.length > 0;
        const first = res.matches[0];
        actual = first === undefined ? "" : typeof first === "string" ? first : JSON.stringify(first);
        comparisonActual = actual;
        invalidTarget = !res.ok || res.matches.length === 0;
      }

      let passed = false;
      switch (rule.operator) {
        case "eq":
          passed = !invalidTarget && comparisonActual === rule.expected;
          break;
        case "neq":
          passed = !invalidTarget && comparisonActual !== rule.expected;
          break;
        case "contains":
          if (rule.target === "body_contains") {
            passed = exists;
          } else if (rule.target === "header") {
            passed = exists && actual.includes(rule.expected);
          } else {
            passed = !invalidTarget && actual.includes(rule.expected);
          }
          break;
        case "lt":
          passed = !invalidTarget && Number(comparisonActual) < Number(rule.expected);
          break;
        case "gt":
          passed = !invalidTarget && Number(comparisonActual) > Number(rule.expected);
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
  const normalizedMethod = safeMethod.toUpperCase();
  const maskedHeaders = req.headers.map(([k, v]) => [k, maskHeaderForSnippet(k, v)] as const);
  const hasBody = req.body !== null && normalizedMethod !== "GET" && normalizedMethod !== "HEAD";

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
    case "swift": {
      const lines = [
        "import Foundation",
        "",
        `var request = URLRequest(url: URL(string: ${JSON.stringify(safeUrl)})!)`,
        `request.httpMethod = ${JSON.stringify(safeMethod)}`,
      ];
      for (const [k, v] of maskedHeaders) {
        lines.push(`request.setValue(${JSON.stringify(v)}, forHTTPHeaderField: ${JSON.stringify(k)})`);
      }
      if (hasBody && req.body) {
        lines.push(`request.httpBody = ${JSON.stringify(req.body)}.data(using: .utf8)`);
      }
      lines.push("let (data, response) = try await URLSession.shared.data(for: request)");
      return lines.join("\n");
    }
    case "kotlin": {
      const lines = [
        "import okhttp3.OkHttpClient",
        "import okhttp3.Request",
        ...(hasBody ? ["import okhttp3.RequestBody.Companion.toRequestBody"] : []),
        "",
        "val client = OkHttpClient()",
        "val request = Request.Builder()",
        `    .url(${JSON.stringify(safeUrl)})`,
      ];
      if (hasBody && req.body) {
        lines.push(`    .method(${JSON.stringify(safeMethod)}, ${JSON.stringify(req.body)}.toRequestBody())`);
      } else {
        lines.push(`    .method(${JSON.stringify(safeMethod)}, null)`);
      }
      for (const [k, v] of maskedHeaders) {
        lines.push(`    .addHeader(${JSON.stringify(k)}, ${JSON.stringify(v)})`);
      }
      lines.push("    .build()");
      lines.push("client.newCall(request).execute().use { response -> println(response.code) }");
      return lines.join("\n");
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
    const rawData = ev.data;
    const trimmed = rawData.trim();
    if (!trimmed || trimmed === "[DONE]") {
      continue;
    }
    try {
      const parsed = JSON.parse(trimmed) as {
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
      tokens.push(rawData);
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

export function isMacPlatform(
  nav: { platform?: string; userAgent?: string } | null = typeof navigator !== "undefined"
    ? navigator
    : null,
): boolean {
  if (!nav) return false;
  const sig = `${nav.platform ?? ""} ${nav.userAgent ?? ""}`;
  return /mac|iphone|ipad|ipod/i.test(sig);
}

export function formatShortcut(
  key: string,
  nav: { platform?: string; userAgent?: string } | null = typeof navigator !== "undefined"
    ? navigator
    : null,
): string {
  return `${isMacPlatform(nav) ? "Cmd" : "Ctrl"}+${key}`;
}

export interface FlattenedFolderOption {
  id: string;
  name: string;
  relativePath: string;
  depth: number;
  label: string;
  folder: CollectionFolderItem;
}

export function flattenFolders(
  nodes: readonly CollectionNode[],
  depth = 0,
  prefix = "",
): FlattenedFolderOption[] {
  const out: FlattenedFolderOption[] = [];
  for (const node of nodes) {
    if (node.kind === "folder") {
      const rel =
        node.relativePath ??
        (prefix ? `${prefix}/${node.name}` : node.name).replace(/^\/+|\/+$/g, "");
      const indent = depth > 0 ? `${"  ".repeat(depth)}└ ` : "";
      out.push({
        id: node.id,
        name: node.name,
        relativePath: rel,
        depth,
        label: `${indent}${node.name}`,
        folder: node,
      });
      out.push(...flattenFolders(node.children, depth + 1, rel));
    }
  }
  return out;
}

export function folderPathFromRequestPath(relativePath: string | null | undefined): string {
  if (!relativePath) return "";
  const normalized = relativePath.replace(/\\/g, "/").replace(/^\/+|\/+$/g, "");
  const lastSlash = normalized.lastIndexOf("/");
  if (lastSlash <= 0) return "";
  return normalized.slice(0, lastSlash);
}

export function triggerTextDownload(filename: string, content: string, mime = "text/plain"): void {
  const blob = new Blob([content], { type: mime });
  const objectUrl = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = objectUrl;
  a.download = filename;
  a.click();
  setTimeout(() => URL.revokeObjectURL(objectUrl), 1000);
}

type TauriConvertWindow = Window & {
  __TAURI_INTERNALS__?: {
    convertFileSrc?: (filePath: string, protocol?: string) => string;
  };
};

/**
 * Builds a platform-appropriate `radome-payload` URL:
 * - When `window.__TAURI_INTERNALS__.convertFileSrc` is available (Docker/browser bridge or Tauri v2),
 *   delegates to `convertFileSrc(executionId, "radome-payload")` (yielding `/__radome_payload/<id>?raw=1`
 *   in `radome-server` and `radome-payload://` / `http://radome-payload.localhost` in Tauri).
 * - Falls back cleanly in unit tests / environments without `convertFileSrc`.
 */
export function buildPayloadProtocolUrl(
  executionId: string,
  options: { isWindows?: boolean; raw?: boolean } = {},
): string | null {
  if (!isValidPayloadExecutionId(executionId)) {
    return null;
  }
  const wantRaw = options.raw !== false;
  if (typeof window !== "undefined") {
    const internals = (window as unknown as TauriConvertWindow).__TAURI_INTERNALS__;
    if (internals && typeof internals.convertFileSrc === "function") {
      const converted = internals.convertFileSrc(executionId, "radome-payload");
      if (typeof converted === "string" && converted.length > 0) {
        if (wantRaw) {
          if (converted.includes("raw=")) {
            return converted;
          }
          return `${converted}${converted.includes("?") ? "&" : "?"}raw=1`;
        }
        return converted.replace(/([?&])raw=1(&|$)/, (_m, sep: string, tail: string) =>
          tail ? sep : "",
        );
      }
    }
  }
  const win = options.isWindows ?? isWindowsPlatform();
  const origin = win ? "http://radome-payload.localhost" : "radome-payload://localhost";
  const query = wantRaw ? "?raw=1" : "";
  return `${origin}/${executionId}${query}`;
}

export type ImageViewerKind = "raster" | "svg" | "unsupported_raster" | "none";

export function classifyImageContentType(contentType: string): ImageViewerKind {
  const mime = contentType.split(";")[0]?.trim().toLowerCase() ?? "";
  if (!mime.startsWith("image/")) {
    return "none";
  }
  if (mime === "image/svg+xml" || mime === "image/svg") {
    return "svg";
  }
  if (mime === "image/tiff" || mime === "image/heic" || mime === "image/heif") {
    return "unsupported_raster";
  }
  if (
    mime === "image/png" ||
    mime === "image/jpeg" ||
    mime === "image/jpg" ||
    mime === "image/webp" ||
    mime === "image/gif" ||
    mime === "image/avif" ||
    mime === "image/bmp" ||
    mime === "image/x-icon" ||
    mime === "image/vnd.microsoft.icon"
  ) {
    return "raster";
  }
  return "unsupported_raster";
}

export function shouldDownloadViaPayloadProtocol(
  summary: Pick<ExecutionSummary, "previewText">,
  contentType: string,
): boolean {
  if (summary.previewText === null) {
    return true;
  }
  if (classifyImageContentType(contentType) !== "none") {
    return true;
  }
  return /^(application\/(octet-stream|pdf)|audio\/|video\/)/i.test(contentType.trim());
}

const MIME_BY_EXTENSION: Record<string, string> = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  webp: "image/webp",
  gif: "image/gif",
  avif: "image/avif",
  bmp: "image/bmp",
  ico: "image/x-icon",
  tif: "image/tiff",
  tiff: "image/tiff",
  heic: "image/heic",
  heif: "image/heif",
  svg: "image/svg+xml",
  pdf: "application/pdf",
  xml: "application/xml",
  json: "application/json",
  txt: "text/plain",
  csv: "text/csv",
  html: "text/html",
};

export function detectMimeFromFileName(fileName: string): string {
  const clean = fileName.trim().toLowerCase();
  const dot = clean.lastIndexOf(".");
  if (dot === -1 || dot === clean.length - 1) {
    return "application/octet-stream";
  }
  const ext = clean.slice(dot + 1);
  return MIME_BY_EXTENSION[ext] ?? "application/octet-stream";
}

export function tryPrettyXml(text: string): string {
  const trimmed = text.trim();
  if (!trimmed.startsWith("<")) {
    return text;
  }
  const normalized = trimmed.replace(/>\s+</g, "><");
  const tokens = normalized.replace(/(>)(<)(\/*)/g, "$1\n$2$3").split("\n");
  let indent = 0;
  const out: string[] = [];
  for (const rawToken of tokens) {
    const token = rawToken.trim();
    if (!token) continue;
    const isClosing = /^<\/[^>]+>$/.test(token);
    const isSelfClosing = /\/>$/.test(token) || /^<\?/.test(token) || /^<!/.test(token);
    const isSingleLinePair = /^<[^/!?][^>]*>.*<\/[^>]+>$/.test(token);
    if (isClosing) {
      indent = Math.max(0, indent - 1);
    }
    out.push(`${"  ".repeat(indent)}${token}`);
    if (!isClosing && !isSelfClosing && !isSingleLinePair && /^<[^/!?]/.test(token)) {
      indent += 1;
    }
  }
  return out.join("\n");
}

export function tryPrettyResponseBody(text: string, contentType: string): string {
  const lowerCt = contentType.toLowerCase();
  if (lowerCt.includes("xml") || text.trim().startsWith("<?xml") || text.trim().startsWith("<")) {
    if (!lowerCt.includes("json")) {
      return tryPrettyXml(text);
    }
  }
  return tryPrettyJson(text);
}

export interface XPathResultSummary {
  ok: boolean;
  matches: string[];
  error?: string;
}

/**
 * Evaluates simple & standard XPath expressions against XML text safely via DOMParser.
 * Supports `//tag`, `/root/child`, `//tag/@attr`, `//tag/text()`, and `[n]` (1-based index).
 */
export function evaluateXPath(xmlText: string, xpathExpr: string): XPathResultSummary {
  const expr = xpathExpr.trim();
  if (!expr) {
    return { ok: true, matches: [] };
  }
  if (!expr.startsWith("/")) {
    return { ok: false, matches: [], error: "XPath must start with / or //" };
  }
  if (typeof DOMParser === "undefined") {
    return { ok: false, matches: [], error: "XML parser unavailable in this environment" };
  }
  const parser = new DOMParser();
  const doc = parser.parseFromString(xmlText, "application/xml");
  if (doc.getElementsByTagName("parsererror").length > 0 || !doc.documentElement) {
    return { ok: false, matches: [], error: "Invalid XML document" };
  }

  // Try native XPathEvaluator first when supported in real browsers/WebView
  if (typeof doc.evaluate === "function" && typeof XPathResult !== "undefined") {
    try {
      const iter = doc.evaluate(expr, doc, null, XPathResult.ANY_TYPE, null);
      const matches: string[] = [];
      if (iter.resultType === XPathResult.STRING_TYPE) {
        matches.push(iter.stringValue);
      } else if (iter.resultType === XPathResult.NUMBER_TYPE) {
        matches.push(String(iter.numberValue));
      } else if (iter.resultType === XPathResult.BOOLEAN_TYPE) {
        matches.push(String(iter.booleanValue));
      } else {
        let node = iter.iterateNext();
        while (node) {
          if (node.nodeType === 2) {
            matches.push(node.nodeValue ?? "");
          } else {
            matches.push((node.textContent ?? "").trim());
          }
          node = iter.iterateNext();
        }
      }
      return { ok: true, matches };
    } catch {
      // Fall through to lightweight safe DOM traversal fallback below.
    }
  }

  // Lightweight deterministic fallback for jsdom / restricted runtimes
  const steps: Array<{ recursive: boolean; token: string }> = [];
  let cursor = expr;
  while (cursor.length > 0) {
    let recursive = false;
    if (cursor.startsWith("//")) {
      recursive = true;
      cursor = cursor.slice(2);
    } else if (cursor.startsWith("/")) {
      cursor = cursor.slice(1);
    }
    const nextSlash = cursor.indexOf("/");
    const token = nextSlash === -1 ? cursor : cursor.slice(0, nextSlash);
    cursor = nextSlash === -1 ? "" : cursor.slice(nextSlash);
    if (token) {
      steps.push({ recursive, token });
    }
  }

  let nodes: Element[] = [doc.documentElement];
  let isDocRoot = true;
  const values: string[] = [];

  for (const step of steps) {
    if (step.token === "text()") {
      for (const el of nodes) {
        values.push((el.textContent ?? "").trim());
      }
      return { ok: true, matches: values };
    }
    if (step.token.startsWith("@")) {
      const attr = step.token.slice(1);
      for (const el of nodes) {
        const val = el.getAttribute(attr);
        if (val !== null) {
          values.push(val);
        }
      }
      return { ok: true, matches: values };
    }
    const idxMatch = /^([A-Za-z0-9_:*.-]+)(?:\[(\d+)\])?$/.exec(step.token);
    if (!idxMatch || !idxMatch[1]) {
      return { ok: false, matches: [], error: `Unsupported XPath step "${step.token}"` };
    }
    const tag = idxMatch[1];
    const oneBased = idxMatch[2] ? Number.parseInt(idxMatch[2], 10) : null;

    let next: Element[] = [];
    if (step.recursive) {
      const roots = isDocRoot ? [doc.documentElement] : nodes;
      for (const r of roots) {
        if (isDocRoot && (tag === "*" || r.tagName === tag || r.localName === tag)) {
          next.push(r);
        }
        const desc = Array.from(r.getElementsByTagName(tag));
        next.push(...desc);
      }
    } else if (isDocRoot) {
      if (tag === "*" || doc.documentElement.tagName === tag || doc.documentElement.localName === tag) {
        next = [doc.documentElement];
      }
    } else {
      for (const parent of nodes) {
        for (const child of Array.from(parent.children)) {
          if (tag === "*" || child.tagName === tag || child.localName === tag) {
            next.push(child);
          }
        }
      }
    }
    isDocRoot = false;
    if (oneBased !== null) {
      const picked = next[oneBased - 1];
      next = picked ? [picked] : [];
    }
    nodes = next;
  }

  return {
    ok: true,
    matches: nodes.map((el) => (el.textContent ?? "").trim()),
  };
}

export interface ParsedCurlRequest {
  method: string;
  url: string;
  headers: Array<[string, string]>;
  body: string | null;
  bodyMode?: "json" | "xml" | "raw" | "form";
}

function tokenizeShellCommand(input: string): string[] {
  const cleaned = input.replace(/\\\r?\n/g, " ").trim();
  const tokens: string[] = [];
  let current = "";
  let quote: "'" | '"' | null = null;
  for (let i = 0; i < cleaned.length; i += 1) {
    const ch = cleaned[i] ?? "";
    if (quote) {
      if (ch === "\\" && quote === '"' && i + 1 < cleaned.length) {
        current += cleaned[i + 1] ?? "";
        i += 1;
      } else if (ch === quote) {
        quote = null;
      } else {
        current += ch;
      }
    } else if (ch === "'" || ch === '"') {
      quote = ch;
    } else if (/\s/.test(ch)) {
      if (current.length > 0) {
        tokens.push(current);
        current = "";
      }
    } else if (ch === "\\" && i + 1 < cleaned.length) {
      current += cleaned[i + 1] ?? "";
      i += 1;
    } else {
      current += ch;
    }
  }
  if (current.length > 0) {
    tokens.push(current);
  }
  return tokens;
}

export function parseCurlCommand(raw: string): ParsedCurlRequest | null {
  const trimmed = raw.trim();
  if (!/^curl\s+/i.test(trimmed)) {
    return null;
  }
  const tokens = tokenizeShellCommand(trimmed);
  if (tokens.length < 2 || tokens[0]?.toLowerCase() !== "curl") {
    return null;
  }

  let method = "";
  let url = "";
  const headers: Array<[string, string]> = [];
  const dataParts: string[] = [];
  let isFormUrlEncoded = false;

  for (let i = 1; i < tokens.length; i += 1) {
    const tok = tokens[i] ?? "";
    if ((tok === "-X" || tok === "--request") && i + 1 < tokens.length) {
      method = (tokens[++i] ?? "GET").toUpperCase();
    } else if ((tok === "-H" || tok === "--header") && i + 1 < tokens.length) {
      const hdr = tokens[++i] ?? "";
      const colon = hdr.indexOf(":");
      if (colon > 0) {
        headers.push([hdr.slice(0, colon).trim(), hdr.slice(colon + 1).trim()]);
      }
    } else if (
      (tok === "-d" ||
        tok === "--data" ||
        tok === "--data-raw" ||
        tok === "--data-binary" ||
        tok === "--data-urlencode") &&
      i + 1 < tokens.length
    ) {
      if (tok === "--data-urlencode") {
        isFormUrlEncoded = true;
      }
      dataParts.push(tokens[++i] ?? "");
    } else if (tok === "--url" && i + 1 < tokens.length) {
      url = tokens[++i] ?? "";
    } else if (!tok.startsWith("-") && !url && /^https?:\/\//i.test(tok)) {
      url = tok;
    } else if (!tok.startsWith("-") && !url && tok.includes("{{")) {
      url = tok;
    }
  }

  if (!url) {
    return null;
  }
  const body = dataParts.length > 0 ? dataParts.join("&") : null;
  const resolvedMethod = method || (body !== null ? "POST" : "GET");
  const ct = headers.find(([k]) => k.toLowerCase() === "content-type")?.[1]?.toLowerCase() ?? "";
  let bodyMode: ParsedCurlRequest["bodyMode"] = undefined;
  if (body !== null) {
    if (isFormUrlEncoded || ct.includes("application/x-www-form-urlencoded")) {
      bodyMode = "form";
    } else if (ct.includes("xml") || body.trim().startsWith("<")) {
      bodyMode = "xml";
    } else if (ct.includes("json") || body.trim().startsWith("{") || body.trim().startsWith("[")) {
      bodyMode = "json";
    } else {
      bodyMode = "raw";
    }
  }
  return { method: resolvedMethod, url, headers, body, bodyMode };
}

export interface LocalUrlPreview {
  maskedUrl: string;
  unresolvedVars: string[];
  hasTemplates: boolean;
}

export function previewResolvedUrlLocally(
  rawUrl: string,
  envVars: Record<string, string>,
  secretNames: ReadonlySet<string> = new Set(),
): LocalUrlPreview {
  if (!rawUrl.includes("{{")) {
    return { maskedUrl: rawUrl, unresolvedVars: [], hasTemplates: false };
  }
  const unresolved: string[] = [];
  const maskedUrl = rawUrl.replace(/\{\{\s*([^}]+?)\s*\}\}/g, (full, expr: string) => {
    const clean = expr.trim();
    if (clean.startsWith("secret.")) {
      const key = clean.slice("secret.".length).trim();
      if (secretNames.size > 0 && !secretNames.has(key)) {
        unresolved.push(clean);
        return full;
      }
      return "••••••••";
    }
    if (clean.startsWith("env.")) {
      const key = clean.slice("env.".length).trim();
      if (Object.hasOwn(envVars, key)) {
        return envVars[key] ?? "";
      }
      unresolved.push(clean);
      return full;
    }
    if (clean.startsWith("chain(") || clean.endsWith(")")) {
      return `<${clean}>`;
    }
    if (Object.hasOwn(envVars, clean)) {
      return envVars[clean] ?? "";
    }
    unresolved.push(clean);
    return full;
  });
  return {
    maskedUrl,
    unresolvedVars: Array.from(new Set(unresolved)),
    hasTemplates: true,
  };
}

export function isProductionEnvName(
  envName: string,
  productionEnvNames: readonly string[] = ["prod", "production"],
): boolean {
  const lower = envName.trim().toLowerCase();
  if (lower === "prod" || lower === "production" || lower.startsWith("prod-") || lower.endsWith("-prod")) {
    return true;
  }
  return productionEnvNames.some((n) => n.trim().toLowerCase() === lower);
}

export interface NativeAppHeaderPreset {
  id: string;
  label: string;
  headers: Array<[string, string]>;
}

export const NATIVE_APP_HEADER_PRESETS: NativeAppHeaderPreset[] = [
  {
    id: "ios",
    label: "iOS App (URLSession)",
    headers: [
      ["User-Agent", "RadomeMobile/2.4.0 (iPhone; iOS 18.2; Scale/3.00) CFNetwork/1568 Darwin/24.2"],
      ["Accept", "application/json"],
      ["X-Platform", "ios"],
      ["X-App-Version", "2.4.0"],
    ],
  },
  {
    id: "android",
    label: "Android App (OkHttp)",
    headers: [
      ["User-Agent", "RadomeMobile/2.4.0 (Android 15; Pixel 9 Pro) okhttp/4.12.0"],
      ["Accept", "application/json"],
      ["X-Platform", "android"],
      ["X-App-Version", "2.4.0"],
    ],
  },
  {
    id: "desktop",
    label: "Desktop App",
    headers: [
      ["User-Agent", "RadomeDesktop/0.1.0 (Native; Tauri/2.2)"],
      ["Accept", "application/json"],
      ["X-Platform", "desktop"],
      ["X-App-Version", "0.1.0"],
    ],
  },
  {
    id: "web",
    label: "Browser / Web",
    headers: [
      ["User-Agent", "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_7) AppleWebKit/537.36 Chrome/131.0 Safari/537.36"],
      ["Accept", "application/json, text/plain, */*"],
      ["X-Platform", "web"],
      ["X-App-Version", "web-latest"],
    ],
  },
];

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
