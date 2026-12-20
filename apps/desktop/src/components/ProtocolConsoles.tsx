import { useEffect, useState } from "react";
import {
  executeGraphQlRequest,
  executeGrpcRequest,
  introspectGraphQlSchema,
  mcpApproveCommand,
  mcpCallTool,
  mcpCheckTrust,
  mcpListTools,
  reflectGrpcServices,
  sseConnect,
  wsConnect,
  wsSend,
} from "../lib/tauri";
import { combineSseLlmChunks } from "../lib/responseUtils";
import { useRadomeStore } from "../store/useRadomeStore";
import type {
  GraphQlSchemaSummary,
  GrpcExecutionResult,
  McpServerConfig,
  McpToolCallResult,
  McpToolInfo,
  McpTransport,
  McpTrustStatus,
  SseEventItem,
  WsMessageItem,
} from "../lib/types";

export function GraphQlConsole() {
  const { url, setUrl, setResponseFromProtocol } = useRadomeStore();
  const [query, setQuery] = useState("query Viewer {\n  viewer {\n    id\n    login\n  }\n}");
  const [variables, setVariables] = useState('{\n  "limit": 10\n}');
  const [schema, setSchema] = useState<GraphQlSchemaSummary | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const endpoint = url.trim() || "https://api.example.invalid/graphql";

  const handleRun = async () => {
    setBusy(true);
    setError(null);
    try {
      const summary = await executeGraphQlRequest({
        endpoint,
        query,
        variablesJson: variables,
        headers: [["Content-Type", "application/json"]],
      });
      setResponseFromProtocol(summary, "graphql", "GQL");
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleIntrospect = async () => {
    setBusy(true);
    setError(null);
    try {
      const next = await introspectGraphQlSchema(endpoint);
      setSchema(next);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2">
      <div className="flex items-center gap-2">
        <span className="rounded bg-pink-950/70 px-2 py-1 font-mono text-[11px] font-semibold text-pink-300">
          GraphQL
        </span>
        <input
          type="text"
          aria-label="GraphQL Endpoint"
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          placeholder="https://api.example.invalid/graphql"
          className="min-w-0 flex-1 rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 text-xs text-zinc-100"
        />
        <button
          type="button"
          disabled={busy}
          onClick={() => void handleIntrospect()}
          className="shrink-0 rounded border border-zinc-700 px-2.5 py-1.5 text-xs text-zinc-200 hover:bg-zinc-800 disabled:opacity-50"
        >
          Introspect
        </button>
        <button
          type="button"
          disabled={busy}
          onClick={() => void handleRun()}
          className="shrink-0 rounded bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-50"
        >
          {busy ? "Running..." : "Execute"}
        </button>
      </div>

      {error && (
        <div role="alert" className="rounded border border-rose-900 bg-rose-950/60 px-2.5 py-1.5 text-xs text-rose-200">
          {error}
        </div>
      )}

      <div className="grid min-h-0 flex-1 grid-cols-1 gap-2 md:grid-cols-2">
        <div className="flex min-h-0 flex-col">
          <label className="mb-1 text-[11px] font-medium text-zinc-400">Query / Mutation</label>
          <textarea
            aria-label="GraphQL Query"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            className="min-h-36 flex-1 resize-none rounded border border-zinc-800 bg-zinc-950 p-2 font-mono text-xs text-zinc-100"
          />
        </div>
        <div className="flex min-h-0 flex-col gap-2">
          <div className="flex min-h-0 flex-1 flex-col">
            <label className="mb-1 text-[11px] font-medium text-zinc-400">Variables (JSON)</label>
            <textarea
              aria-label="GraphQL Variables"
              value={variables}
              onChange={(e) => setVariables(e.target.value)}
              className="min-h-24 flex-1 resize-none rounded border border-zinc-800 bg-zinc-950 p-2 font-mono text-xs text-zinc-100"
            />
          </div>
          {schema && (
            <div className="rounded border border-zinc-800 bg-zinc-900/60 p-2 text-[11px]">
              <div className="font-semibold text-pink-300">
                Introspected Schema ({schema.typeCount} types)
              </div>
              <div className="mt-1 text-zinc-300">
                Queries: <span className="font-mono text-zinc-400">{schema.queryFields.join(", ")}</span>
              </div>
              <div className="text-zinc-300">
                Mutations:{" "}
                <span className="font-mono text-zinc-400">{schema.mutationFields.join(", ")}</span>
              </div>
              <div className="text-zinc-300">
                Subscriptions:{" "}
                <span className="font-mono text-zinc-400">
                  {schema.subscriptionFields.join(", ")}
                </span>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

export function GrpcConsole() {
  const { url, setUrl } = useRadomeStore();
  const [protoPath, setProtoPath] = useState("specs/echo.proto");
  const [services, setServices] = useState<Array<{ service: string; methods: string[] }>>([
    { service: "grpc.health.v1.Health", methods: ["Check", "Watch"] },
  ]);
  const [service, setService] = useState("grpc.health.v1.Health");
  const [method, setMethod] = useState("Check");
  const [streamMode, setStreamMode] = useState<
    "unary" | "server_streaming" | "client_streaming" | "bidi_streaming"
  >("unary");
  const [metadataKey, setMetadataKey] = useState("x-trace-id");
  const [metadataVal, setMetadataVal] = useState("grpc-dev-01");
  const [payloadJson, setPayloadJson] = useState('{\n  "service": ""\n}');
  const [result, setResult] = useState<GrpcExecutionResult | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const endpoint = url.trim() || "https://grpc.example.invalid:443";

  const handleReflect = async () => {
    setBusy(true);
    setError(null);
    try {
      const reflected = await reflectGrpcServices(endpoint);
      setServices(reflected);
      const first = reflected[0];
      if (first) {
        setService(first.service);
        setMethod(first.methods[0] ?? "");
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleInvoke = async () => {
    setBusy(true);
    setError(null);
    try {
      const res = await executeGrpcRequest({
        endpoint,
        protoPath,
        service,
        method,
        streamMode,
        metadata: metadataKey.trim() ? [[metadataKey.trim(), metadataVal]] : [],
        payloadJson,
      });
      setResult(res);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const currentMethods = services.find((s) => s.service === service)?.methods ?? [method];

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2 text-xs">
      <div className="flex items-center gap-2">
        <span className="rounded bg-cyan-950/70 px-2 py-1 font-mono text-[11px] font-semibold text-cyan-300">
          gRPC
        </span>
        <input
          type="text"
          aria-label="gRPC Endpoint"
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          placeholder="https://grpc.example.invalid:443"
          className="min-w-0 flex-1 rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100"
        />
        <button
          type="button"
          disabled={busy}
          onClick={() => void handleReflect()}
          className="shrink-0 rounded border border-zinc-700 px-2.5 py-1.5 text-zinc-200 hover:bg-zinc-800"
        >
          Reflect
        </button>
        <button
          type="button"
          disabled={busy}
          onClick={() => void handleInvoke()}
          className="shrink-0 rounded bg-indigo-600 px-3 py-1.5 font-medium text-white hover:bg-indigo-500"
        >
          Invoke
        </button>
      </div>

      <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
        <input
          type="text"
          aria-label="Proto File Path"
          value={protoPath}
          onChange={(e) => setProtoPath(e.target.value)}
          placeholder="specs/service.proto"
          className="rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono text-xs"
        />
        <select
          aria-label="gRPC Service"
          value={service}
          onChange={(e) => {
            const nextSvc = e.target.value;
            setService(nextSvc);
            const firstMethod = services.find((s) => s.service === nextSvc)?.methods[0] ?? "";
            setMethod(firstMethod);
          }}
          className="rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono text-xs"
        >
          {services.map((s) => (
            <option key={s.service} value={s.service}>
              {s.service}
            </option>
          ))}
        </select>
        <div className="flex gap-1">
          <select
            aria-label="gRPC Method"
            value={method}
            onChange={(e) => setMethod(e.target.value)}
            className="min-w-0 flex-1 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono text-xs"
          >
            {currentMethods.map((m) => (
              <option key={m} value={m}>
                {m}
              </option>
            ))}
          </select>
          <select
            aria-label="gRPC Stream Mode"
            value={streamMode}
            onChange={(e) =>
              setStreamMode(
                e.target.value as
                  | "unary"
                  | "server_streaming"
                  | "client_streaming"
                  | "bidi_streaming",
              )
            }
            className="rounded border border-zinc-800 bg-zinc-900 px-2 py-1 text-[11px]"
          >
            <option value="unary">Unary</option>
            <option value="server_streaming">Server Stream</option>
            <option value="client_streaming">Client Stream</option>
            <option value="bidi_streaming">Bidi Stream</option>
          </select>
        </div>
      </div>

      <div className="flex items-center gap-2">
        <span className="text-[11px] text-zinc-400">Metadata:</span>
        <input
          type="text"
          aria-label="gRPC Metadata Key"
          value={metadataKey}
          onChange={(e) => setMetadataKey(e.target.value)}
          className="w-1/3 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono text-xs"
        />
        <input
          type="text"
          aria-label="gRPC Metadata Value"
          value={metadataVal}
          onChange={(e) => setMetadataVal(e.target.value)}
          className="flex-1 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono text-xs"
        />
      </div>

      {error && (
        <div role="alert" className="rounded border border-rose-900 bg-rose-950/60 p-2 text-rose-200">
          {error}
        </div>
      )}

      <textarea
        aria-label="gRPC JSON Payload"
        value={payloadJson}
        onChange={(e) => setPayloadJson(e.target.value)}
        className="min-h-28 flex-1 resize-none rounded border border-zinc-800 bg-zinc-950 p-2 font-mono text-xs"
      />

      {result && (
        <div className="rounded border border-zinc-800 bg-zinc-900/60 p-2 font-mono text-[11px]">
          <div className="mb-1 flex items-center justify-between text-emerald-400">
            <span>
              gRPC {result.statusCode} ({result.statusName})
            </span>
            <span className="text-zinc-400">{result.durationMs.toFixed(1)} ms</span>
          </div>
          <pre className="max-h-32 overflow-auto text-zinc-200">{result.responseJson}</pre>
        </div>
      )}
    </div>
  );
}

export function WebSocketConsole() {
  const { url, setUrl } = useRadomeStore();
  const [connected, setConnected] = useState(false);
  const [format, setFormat] = useState<"text" | "binary">("text");
  const [draft, setDraft] = useState('{"type":"ping"}');
  const [messages, setMessages] = useState<WsMessageItem[]>([]);
  const [error, setError] = useState<string | null>(null);

  const wsUrl = url.trim() || "wss://ws.example.invalid/v1/events";

  const handleToggleConnect = async () => {
    setError(null);
    if (connected) {
      setConnected(false);
      setMessages((prev) => [
        ...prev,
        {
          id: `ws-close-${Date.now()}`,
          direction: "system",
          timestamp: new Date().toISOString(),
          payload: "Disconnected",
          format: "text",
        },
      ]);
      return;
    }
    try {
      const msg = await wsConnect(wsUrl);
      setConnected(true);
      setMessages((prev) => [...prev, msg]);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleSend = async () => {
    if (!connected || !draft.trim()) return;
    setError(null);
    try {
      const nextMsgs = await wsSend(draft, format);
      setMessages((prev) => [...prev, ...nextMsgs]);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2 text-xs">
      <div className="flex items-center gap-2">
        <span className="rounded bg-amber-950/70 px-2 py-1 font-mono text-[11px] font-semibold text-amber-300">
          WS
        </span>
        <input
          type="text"
          aria-label="WebSocket URL"
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          placeholder="wss://ws.example.invalid/v1/events"
          className="min-w-0 flex-1 rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs"
        />
        <button
          type="button"
          onClick={() => void handleToggleConnect()}
          className={`shrink-0 rounded px-3 py-1.5 font-medium text-white ${
            connected ? "bg-rose-600 hover:bg-rose-500" : "bg-emerald-600 hover:bg-emerald-500"
          }`}
        >
          {connected ? "Disconnect" : "Connect"}
        </button>
      </div>

      {error && (
        <div role="alert" className="rounded border border-rose-900 bg-rose-950/60 p-2 text-rose-200">
          {error}
        </div>
      )}

      <div className="flex items-center gap-2">
        <select
          aria-label="WebSocket frame format"
          value={format}
          onChange={(e) => setFormat(e.target.value as "text" | "binary")}
          className="rounded border border-zinc-800 bg-zinc-900 px-2 py-1.5 text-xs"
        >
          <option value="text">Text / JSON</option>
          <option value="binary">Binary (Base64)</option>
        </select>
        <input
          type="text"
          aria-label="WebSocket message"
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          placeholder="Message payload..."
          className="min-w-0 flex-1 rounded border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs"
        />
        <button
          type="button"
          disabled={!connected}
          onClick={() => void handleSend()}
          className="shrink-0 rounded bg-indigo-600 px-3 py-1.5 font-medium text-white hover:bg-indigo-500 disabled:opacity-40"
        >
          Send Frame
        </button>
      </div>

      <div className="min-h-0 flex-1 overflow-auto rounded border border-zinc-800 bg-zinc-950 p-2 font-mono text-[11px]">
        {messages.length === 0 ? (
          <div className="py-6 text-center text-zinc-500">
            Connect to start streaming WebSocket frames.
          </div>
        ) : (
          <div className="space-y-1">
            {messages.map((m) => (
              <div key={m.id} className="flex gap-2 border-b border-zinc-900 pb-1">
                <span
                  className={`w-12 shrink-0 font-semibold ${
                    m.direction === "out"
                      ? "text-indigo-400"
                      : m.direction === "in"
                        ? "text-emerald-400"
                        : "text-zinc-500"
                  }`}
                >
                  {m.direction.toUpperCase()}
                </span>
                <span className="break-all text-zinc-200">{m.payload}</span>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

export function SseConsole() {
  const { url, setUrl } = useRadomeStore();
  const [events, setEvents] = useState<SseEventItem[]>([]);
  const [combineLlm, setCombineLlm] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const sseUrl = url.trim() || "https://api.example.invalid/v1/chat/stream";

  const handleConnect = async () => {
    setBusy(true);
    setError(null);
    try {
      const next = await sseConnect(sseUrl);
      setEvents(next);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const combinedText = combineSseLlmChunks(events);

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2 text-xs">
      <div className="flex items-center gap-2">
        <span className="rounded bg-emerald-950/70 px-2 py-1 font-mono text-[11px] font-semibold text-emerald-300">
          SSE
        </span>
        <input
          type="text"
          aria-label="SSE Stream URL"
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          placeholder="https://api.example.invalid/v1/events"
          className="min-w-0 flex-1 rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs"
        />
        <label className="flex shrink-0 items-center gap-1.5 text-[11px] text-zinc-300">
          <input
            type="checkbox"
            checked={combineLlm}
            onChange={(e) => setCombineLlm(e.target.checked)}
            className="accent-indigo-500"
          />
          LLM Chunk Combiner
        </label>
        <button
          type="button"
          disabled={busy}
          onClick={() => void handleConnect()}
          className="shrink-0 rounded bg-indigo-600 px-3 py-1.5 font-medium text-white hover:bg-indigo-500 disabled:opacity-50"
        >
          {busy ? "Streaming..." : "Subscribe"}
        </button>
      </div>

      {error && (
        <div role="alert" className="rounded border border-rose-900 bg-rose-950/60 p-2 text-rose-200">
          {error}
        </div>
      )}

      {combineLlm && events.length > 0 && (
        <div className="rounded border border-emerald-900/50 bg-emerald-950/20 p-2.5 text-xs text-emerald-100">
          <div className="mb-1 text-[10px] font-semibold uppercase tracking-wide text-emerald-400">
            Combined LLM Stream Output
          </div>
          <div className="whitespace-pre-wrap font-mono">{combinedText}</div>
        </div>
      )}

      <div className="min-h-0 flex-1 overflow-auto rounded border border-zinc-800 bg-zinc-950 p-2 font-mono text-[11px]">
        {events.length === 0 ? (
          <div className="py-6 text-center text-zinc-500">
            Subscribe to inspect live Server-Sent Events.
          </div>
        ) : (
          events.map((ev) => (
            <div key={ev.id} className="flex gap-2 border-b border-zinc-900 py-1">
              <span className="w-16 shrink-0 text-emerald-400">{ev.eventType}</span>
              <span className="break-all text-zinc-200">{ev.data}</span>
            </div>
          ))
        )}
      </div>
    </div>
  );
}

export function McpConsole() {
  const [transport, setTransport] = useState<McpTransport>("stdio");
  const [endpoint, setEndpoint] = useState("http://127.0.0.1:8787/mcp");
  const [command, setCommand] = useState("npx");
  const [argsText, setArgsText] = useState("-y @modelcontextprotocol/server-filesystem .");
  const [trustStatus, setTrustStatus] = useState<McpTrustStatus | null>(null);
  const [showTrustModal, setShowTrustModal] = useState(false);
  const [tools, setTools] = useState<McpToolInfo[]>([]);
  const [selectedTool, setSelectedTool] = useState("");
  const [toolArgsJson, setToolArgsJson] = useState('{"query":"users"}');
  const [callResult, setCallResult] = useState<McpToolCallResult | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!showTrustModal) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setShowTrustModal(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [showTrustModal]);

  const buildConfig = (): McpServerConfig => ({
    transport,
    endpoint,
    command: command.trim(),
    args: argsText
      .split(/\s+/)
      .map((s) => s.trim())
      .filter(Boolean),
  });

  const handleDiscoverTools = async () => {
    setError(null);
    const cfg = buildConfig();
    try {
      const trust = await mcpCheckTrust(cfg);
      setTrustStatus(trust);
      if (trust.requiresApproval) {
        setShowTrustModal(true);
        return;
      }
      const list = await mcpListTools(cfg);
      setTools(list);
      if (list[0] && !selectedTool) {
        setSelectedTool(list[0].name);
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleApproveStdio = async () => {
    if (!trustStatus?.commandSha256) return;
    setError(null);
    try {
      const approved = await mcpApproveCommand(trustStatus.commandSha256);
      setTrustStatus(approved);
      setShowTrustModal(false);
      const list = await mcpListTools(buildConfig());
      setTools(list);
      if (list[0]) {
        setSelectedTool(list[0].name);
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleCallTool = async () => {
    if (!selectedTool) return;
    setError(null);
    try {
      const res = await mcpCallTool(buildConfig(), selectedTool, toolArgsJson);
      setCallResult(res);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2 text-xs">
      <div className="flex flex-wrap items-center gap-2">
        <span className="rounded bg-violet-950/70 px-2 py-1 font-mono text-[11px] font-semibold text-violet-300">
          MCP
        </span>
        <select
          aria-label="MCP Transport"
          value={transport}
          onChange={(e) => {
            setTransport(e.target.value as McpTransport);
            setTrustStatus(null);
            setTools([]);
          }}
          className="rounded border border-zinc-700 bg-zinc-900 px-2 py-1.5 text-xs"
        >
          <option value="http">Streamable HTTP</option>
          <option value="sse">SSE</option>
          <option value="stdio">stdio (Requires Trust Hash)</option>
        </select>

        {transport === "stdio" ? (
          <>
            <input
              type="text"
              aria-label="MCP stdio command"
              value={command}
              onChange={(e) => {
                setCommand(e.target.value);
                setTrustStatus(null);
              }}
              placeholder="command"
              className="w-28 rounded border border-zinc-700 bg-zinc-950 px-2 py-1.5 font-mono text-xs"
            />
            <input
              type="text"
              aria-label="MCP stdio arguments"
              value={argsText}
              onChange={(e) => {
                setArgsText(e.target.value);
                setTrustStatus(null);
              }}
              placeholder="args..."
              className="min-w-0 flex-1 rounded border border-zinc-700 bg-zinc-950 px-2 py-1.5 font-mono text-xs"
            />
          </>
        ) : (
          <input
            type="text"
            aria-label="MCP Endpoint URL"
            value={endpoint}
            onChange={(e) => setEndpoint(e.target.value)}
            placeholder="http://127.0.0.1:8787/mcp"
            className="min-w-0 flex-1 rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs"
          />
        )}

        <button
          type="button"
          onClick={() => void handleDiscoverTools()}
          className="shrink-0 rounded bg-indigo-600 px-3 py-1.5 font-medium text-white hover:bg-indigo-500"
        >
          Connect & List Tools
        </button>
      </div>

      {transport === "stdio" && (
        <div className="flex items-center justify-between rounded border border-amber-900/60 bg-amber-950/30 px-2.5 py-1.5 text-[11px] text-amber-200">
          <span>
            Local `stdio` servers never auto-start on workspace open. Execution is gated by command SHA-256 trust approval.
          </span>
          {trustStatus?.trusted && (
            <span className="shrink-0 rounded bg-emerald-900/70 px-1.5 py-0.5 font-mono text-[10px] text-emerald-200">
              Trusted ({trustStatus.commandSha256?.slice(0, 10)})
            </span>
          )}
        </div>
      )}

      {error && (
        <div role="alert" className="rounded border border-rose-900 bg-rose-950/60 p-2 text-rose-200">
          {error}
        </div>
      )}

      <div className="grid min-h-0 flex-1 grid-cols-1 gap-2 md:grid-cols-2">
        <div className="flex min-h-0 flex-col rounded border border-zinc-800 bg-zinc-950 p-2">
          <div className="mb-1.5 text-[11px] font-semibold text-zinc-400">
            Discovered Tools ({tools.length})
          </div>
          <div className="min-h-0 flex-1 space-y-1 overflow-auto">
            {tools.map((t) => (
              <button
                key={t.name}
                type="button"
                onClick={() => setSelectedTool(t.name)}
                className={`w-full rounded border p-2 text-left ${
                  selectedTool === t.name
                    ? "border-indigo-500 bg-indigo-950/40"
                    : "border-zinc-800 bg-zinc-900/50 hover:bg-zinc-900"
                }`}
              >
                <div className="font-mono font-semibold text-zinc-100">{t.name}</div>
                <div className="text-[11px] text-zinc-400">{t.description}</div>
              </button>
            ))}
          </div>
        </div>

        <div className="flex min-h-0 flex-col gap-2">
          <label className="text-[11px] font-semibold text-zinc-400">
            Tool Arguments JSON ({selectedTool || "select tool"})
          </label>
          <textarea
            aria-label="MCP Tool Arguments"
            value={toolArgsJson}
            onChange={(e) => setToolArgsJson(e.target.value)}
            className="min-h-24 flex-1 resize-none rounded border border-zinc-800 bg-zinc-950 p-2 font-mono text-xs"
          />
          <button
            type="button"
            disabled={!selectedTool}
            onClick={() => void handleCallTool()}
            className="self-end rounded bg-violet-600 px-3 py-1.5 font-medium text-white hover:bg-violet-500 disabled:opacity-40"
          >
            Invoke MCP Tool
          </button>
          {callResult && (
            <pre className="max-h-28 overflow-auto rounded border border-zinc-800 bg-zinc-900 p-2 font-mono text-[11px] text-emerald-200">
              {callResult.contentText}
            </pre>
          )}
        </div>
      </div>

      {showTrustModal && trustStatus && (
        <div
          role="dialog"
          aria-modal="true"
          aria-label="MCP stdio Trust Approval"
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4"
        >
          <div className="w-full max-w-lg rounded-lg border border-amber-700/70 bg-zinc-900 p-4 shadow-2xl">
            <h3 className="text-sm font-semibold text-amber-300">
              Approve Local MCP stdio Command Execution
            </h3>
            <p className="mt-1.5 text-xs text-zinc-300">
              Radome blocks untrusted local OS child processes until you explicitly approve the exact command SHA-256 hash.
            </p>
            <div className="mt-3 space-y-1.5 rounded border border-zinc-800 bg-zinc-950 p-2.5 font-mono text-[11px]">
              <div>
                <span className="text-zinc-500">Command: </span>
                <span className="text-zinc-100">{trustStatus.commandPreview}</span>
              </div>
              <div>
                <span className="text-zinc-500">SHA-256: </span>
                <span className="break-all text-amber-300">{trustStatus.commandSha256}</span>
              </div>
            </div>
            <div className="mt-4 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setShowTrustModal(false)}
                className="rounded border border-zinc-700 px-3 py-1.5 text-xs text-zinc-300 hover:bg-zinc-800"
              >
                Deny
              </button>
              <button
                type="button"
                onClick={() => void handleApproveStdio()}
                className="rounded bg-amber-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-amber-500"
              >
                Trust Command Hash & Start
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
