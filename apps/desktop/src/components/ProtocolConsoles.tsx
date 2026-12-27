import { useEffect, useRef, useState } from "react";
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
import { useI18n } from "../lib/useI18n";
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
  const { url, setUrl, setResponseFromProtocol, graphqlConfig, setGraphqlConfig } =
    useRadomeStore();
  const { t } = useI18n();
  const query =
    graphqlConfig.query ?? "query Viewer {\n  viewer {\n    id\n    login\n  }\n}";
  const variables = graphqlConfig.variablesJson ?? '{\n  "limit": 10\n}';
  const setQuery = (next: string) => setGraphqlConfig({ query: next });
  const setVariables = (next: string) => setGraphqlConfig({ variablesJson: next });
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
        <span className="rounded bg-[#141E33] px-2 py-1 font-mono text-[13px] font-semibold text-pink-300">
          GraphQL
        </span>
        <input
          type="text"
          aria-label={t("proto.gql.endpointAria")}
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          placeholder="https://api.example.invalid/graphql"
          className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0F1626] px-2.5 py-1.5 text-xs text-slate-100"
        />
        <button
          type="button"
          disabled={busy}
          onClick={() => void handleIntrospect()}
          className="shrink-0 whitespace-nowrap rounded border border-[#1F2B42] px-2.5 py-1.5 text-xs text-slate-200 hover:bg-[#141E33] disabled:opacity-50"
        >
          {t("proto.gql.introspect")}
        </button>
        <button
          type="button"
          disabled={busy}
          onClick={() => void handleRun()}
          className="shrink-0 whitespace-nowrap rounded bg-[#22D3EE] px-3 py-1.5 text-xs font-semibold text-[#0B1120] hover:bg-cyan-300 disabled:opacity-50"
        >
          {busy ? t("proto.gql.running") : t("proto.gql.execute")}
        </button>
      </div>

      {error && (
        <div
          role="alert"
          className="rounded border border-rose-900 bg-rose-950/60 px-2.5 py-1.5 text-xs text-rose-200"
        >
          {error}
        </div>
      )}

      <div className="grid min-h-0 flex-1 grid-cols-1 gap-2 md:grid-cols-2">
        <div className="flex min-h-0 flex-col">
          <label className="mb-1 text-[13px] font-medium text-slate-400">
            {t("proto.gql.queryLabel")}
          </label>
          <textarea
            aria-label={t("proto.gql.queryAria")}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            className="radome-input min-h-36 flex-1 resize-none rounded border border-[#1F2B42] bg-[#0F1626] p-2 font-mono text-xs text-slate-100"
          />
        </div>
        <div className="flex min-h-0 flex-col gap-2">
          <div className="flex min-h-0 flex-1 flex-col">
            <label className="mb-1 text-[13px] font-medium text-slate-400">
              {t("proto.gql.varsLabel")}
            </label>
            <textarea
              aria-label={t("proto.gql.varsAria")}
              value={variables}
              onChange={(e) => setVariables(e.target.value)}
              className="radome-input min-h-24 flex-1 resize-none rounded border border-[#1F2B42] bg-[#0F1626] p-2 font-mono text-xs text-slate-100"
            />
          </div>
          {schema && (
            <div className="rounded border border-[#1F2B42] bg-[#0F1626] p-2 text-[13px]">
              <div className="font-semibold text-pink-300">
                {t("proto.gql.schemaHeading", { count: schema.typeCount })}
              </div>
              <div className="mt-1 text-slate-300">
                {t("proto.gql.queries")}{" "}
                <span className="font-mono text-slate-400">{schema.queryFields.join(", ")}</span>
              </div>
              <div className="text-slate-300">
                {t("proto.gql.mutations")}{" "}
                <span className="font-mono text-slate-400">
                  {schema.mutationFields.join(", ")}
                </span>
              </div>
              <div className="text-slate-300">
                {t("proto.gql.subscriptions")}{" "}
                <span className="font-mono text-slate-400">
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
  const { url, setUrl, grpcConfig, setGrpcConfig } = useRadomeStore();
  const { t } = useI18n();
  const protoPath = grpcConfig.protoPath ?? "specs/echo.proto";
  const setProtoPath = (next: string) => setGrpcConfig({ protoPath: next });
  const [services, setServices] = useState<Array<{ service: string; methods: string[] }>>([
    { service: "radome.sandbox.EchoService", methods: ["Echo"] },
    { service: "grpc.health.v1.Health", methods: ["Check", "Watch"] },
  ]);
  const service = grpcConfig.service ?? "grpc.health.v1.Health";
  const setService = (next: string) => setGrpcConfig({ service: next });
  const method = grpcConfig.method ?? "Check";
  const setMethod = (next: string) => setGrpcConfig({ method: next });
  const streamMode = grpcConfig.streamMode ?? "unary";
  const setStreamMode = (
    next: "unary" | "server_streaming" | "client_streaming" | "bidi_streaming",
  ) => setGrpcConfig({ streamMode: next });
  const firstMeta = grpcConfig.metadata?.[0];
  const metadataKey = firstMeta?.name ?? "x-trace-id";
  const metadataVal = firstMeta?.value ?? "grpc-dev-01";
  const setMetadataKey = (nextKey: string) =>
    setGrpcConfig({ metadata: [{ name: nextKey, value: metadataVal, enabled: true }] });
  const setMetadataVal = (nextVal: string) =>
    setGrpcConfig({ metadata: [{ name: metadataKey, value: nextVal, enabled: true }] });
  const payloadJson = grpcConfig.payloadJson ?? '{\n  "service": ""\n}';
  const setPayloadJson = (next: string) => setGrpcConfig({ payloadJson: next });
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
        <span className="rounded bg-[#141E33] px-2 py-1 font-mono text-[13px] font-semibold text-[#22D3EE]">
          gRPC
        </span>
        <input
          type="text"
          aria-label={t("proto.grpc.endpointAria")}
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          placeholder="https://grpc.example.invalid:443"
          className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0F1626] px-2.5 py-1.5 font-mono text-xs text-slate-100"
        />
        <button
          type="button"
          disabled={busy}
          onClick={() => void handleReflect()}
          className="shrink-0 whitespace-nowrap rounded border border-[#1F2B42] px-2.5 py-1.5 text-slate-200 hover:bg-[#141E33]"
        >
          {t("proto.grpc.reflect")}
        </button>
        <button
          type="button"
          disabled={busy}
          onClick={() => void handleInvoke()}
          className="shrink-0 whitespace-nowrap rounded bg-[#22D3EE] px-3 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300"
        >
          {t("proto.grpc.invoke")}
        </button>
      </div>

      <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
        <input
          type="text"
          aria-label={t("proto.grpc.protoAria")}
          value={protoPath}
          onChange={(e) => setProtoPath(e.target.value)}
          placeholder="specs/service.proto"
          className="radome-input rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono text-xs"
        />
        <input
          type="text"
          list="radome-grpc-services"
          aria-label={t("proto.grpc.serviceAria")}
          value={service}
          onChange={(e) => {
            const nextSvc = e.target.value;
            setService(nextSvc);
            const matched = services.find((s) => s.service === nextSvc);
            if (matched && matched.methods[0]) {
              setMethod(matched.methods[0]);
            }
          }}
          placeholder={t("proto.grpc.servicePlaceholder")}
          className="radome-input rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono text-xs"
        />
        <datalist id="radome-grpc-services">
          {services.map((s) => (
            <option key={s.service} value={s.service} />
          ))}
        </datalist>
        <div className="flex gap-1">
          <input
            type="text"
            list="radome-grpc-methods"
            aria-label={t("proto.grpc.methodAria")}
            value={method}
            onChange={(e) => setMethod(e.target.value)}
            placeholder={t("proto.grpc.methodPlaceholder")}
            className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono text-xs"
          />
          <datalist id="radome-grpc-methods">
            {currentMethods.map((m) => (
              <option key={m} value={m} />
            ))}
          </datalist>
          <select
            aria-label={t("proto.grpc.streamAria")}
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
            className="radome-input rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 text-[13px]"
          >
            <option value="unary">{t("proto.grpc.unary")}</option>
            <option value="server_streaming">{t("proto.grpc.serverStream")}</option>
            <option value="client_streaming">{t("proto.grpc.clientStream")}</option>
            <option value="bidi_streaming">{t("proto.grpc.bidiStream")}</option>
          </select>
        </div>
      </div>

      <div className="flex items-center gap-2">
        <span className="shrink-0 text-[13px] text-slate-400">{t("proto.grpc.metadata")}</span>
        <input
          type="text"
          aria-label="gRPC Metadata Key"
          value={metadataKey}
          onChange={(e) => setMetadataKey(e.target.value)}
          className="radome-input w-1/3 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono text-xs"
        />
        <input
          type="text"
          aria-label="gRPC Metadata Value"
          value={metadataVal}
          onChange={(e) => setMetadataVal(e.target.value)}
          className="radome-input flex-1 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono text-xs"
        />
      </div>

      {error && (
        <div role="alert" className="rounded border border-rose-900 bg-rose-950/60 p-2 text-rose-200">
          {error}
        </div>
      )}

      <textarea
        aria-label={t("proto.grpc.payloadAria")}
        value={payloadJson}
        onChange={(e) => setPayloadJson(e.target.value)}
        className="radome-input min-h-28 flex-1 resize-none rounded border border-[#1F2B42] bg-[#0F1626] p-2 font-mono text-xs"
      />

      {result && (
        <div className="rounded border border-[#1F2B42] bg-[#0F1626] p-2 font-mono text-[13px]">
          <div className="mb-1 flex items-center justify-between text-emerald-400">
            <span>
              gRPC {result.statusCode} ({result.statusName})
            </span>
            <span className="text-slate-400">{result.durationMs.toFixed(1)} ms</span>
          </div>
          <pre className="max-h-32 overflow-auto text-slate-200">{result.responseJson}</pre>
        </div>
      )}
    </div>
  );
}

export function WebSocketConsole() {
  const { url, setUrl, wsConfig, setWsConfig } = useRadomeStore();
  const { t } = useI18n();
  const [connected, setConnected] = useState(false);
  const [format, setFormat] = useState<"text" | "binary">("text");
  const draft = wsConfig.initialMessage ?? '{"type":"ping"}';
  const setDraft = (next: string) => setWsConfig({ initialMessage: next });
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
          payload: t("proto.ws.disconnected"),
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
        <span className="rounded bg-[#141E33] px-2 py-1 font-mono text-[13px] font-semibold text-amber-300">
          WS
        </span>
        <input
          type="text"
          aria-label={t("proto.ws.urlAria")}
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          placeholder="wss://ws.example.invalid/v1/events"
          className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0F1626] px-2.5 py-1.5 font-mono text-xs"
        />
        <button
          type="button"
          onClick={() => void handleToggleConnect()}
          className={`shrink-0 whitespace-nowrap rounded px-3 py-1.5 font-medium text-white ${
            connected ? "bg-rose-600 hover:bg-rose-500" : "bg-emerald-600 hover:bg-emerald-500"
          }`}
        >
          {connected ? t("proto.ws.disconnect") : t("proto.ws.connect")}
        </button>
      </div>

      {error && (
        <div role="alert" className="rounded border border-rose-900 bg-rose-950/60 p-2 text-rose-200">
          {error}
        </div>
      )}

      <div className="flex items-center gap-2">
        <select
          aria-label={t("proto.ws.formatAria")}
          value={format}
          onChange={(e) => setFormat(e.target.value as "text" | "binary")}
          className="radome-input min-w-36 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1.5 text-xs"
        >
          <option value="text">{t("proto.ws.textFormat")}</option>
          <option value="binary">{t("proto.ws.binaryFormat")}</option>
        </select>
        <input
          type="text"
          aria-label={t("proto.ws.messageAria")}
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          placeholder={t("proto.ws.messagePlaceholder")}
          className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0F1626] px-2.5 py-1.5 font-mono text-xs"
        />
        <button
          type="button"
          disabled={!connected}
          onClick={() => void handleSend()}
          className="shrink-0 whitespace-nowrap rounded bg-[#22D3EE] px-3 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300 disabled:opacity-40"
        >
          {t("proto.ws.sendFrame")}
        </button>
      </div>

      <div className="min-h-0 flex-1 overflow-auto rounded border border-[#1F2B42] bg-[#0F1626] p-2 font-mono text-[13px]">
        {messages.length === 0 ? (
          <div className="py-6 text-center text-slate-500">{t("proto.ws.empty")}</div>
        ) : (
          <div className="space-y-1">
            {messages.map((m) => (
              <div key={m.id} className="flex gap-2 border-b border-[#1F2B42] pb-1">
                <span
                  className={`w-14 shrink-0 font-semibold ${
                    m.direction === "out"
                      ? "text-[#22D3EE]"
                      : m.direction === "in"
                        ? "text-emerald-400"
                        : "text-slate-500"
                  }`}
                >
                  {m.direction.toUpperCase()}
                </span>
                <span className="break-all text-slate-200">{m.payload}</span>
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
  const { t } = useI18n();
  const [events, setEvents] = useState<SseEventItem[]>([]);
  const [combineLlm, setCombineLlm] = useState(true);
  const [busy, setBusy] = useState(false);
  const [stoppedNotice, setStoppedNotice] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const streamSeqRef = useRef(0);

  const sseUrl = url.trim() || "https://api.example.invalid/v1/chat/stream";

  const handleConnect = async () => {
    const seq = ++streamSeqRef.current;
    setBusy(true);
    setStoppedNotice(false);
    setError(null);
    try {
      const next = await sseConnect(sseUrl);
      if (streamSeqRef.current !== seq) return;
      setEvents(next);
    } catch (err) {
      if (streamSeqRef.current !== seq) return;
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      if (streamSeqRef.current === seq) {
        setBusy(false);
      }
    }
  };

  const handleStop = () => {
    streamSeqRef.current += 1;
    setBusy(false);
    setStoppedNotice(true);
  };

  const combinedText = combineSseLlmChunks(events);

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2 text-xs">
      <div className="flex items-center gap-2">
        <span className="rounded bg-[#141E33] px-2 py-1 font-mono text-[13px] font-semibold text-emerald-300">
          SSE
        </span>
        <input
          type="text"
          aria-label={t("proto.sse.urlAria")}
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          placeholder="https://api.example.invalid/v1/events"
          className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0F1626] px-2.5 py-1.5 font-mono text-xs"
        />
        <label className="flex shrink-0 items-center gap-1.5 whitespace-nowrap text-[13px] text-slate-300">
          <input
            type="checkbox"
            checked={combineLlm}
            onChange={(e) => setCombineLlm(e.target.checked)}
            className="accent-[#22D3EE]"
          />
          {t("proto.sse.combineLlm")}
        </label>
        {busy ? (
          <button
            type="button"
            data-testid="sse-stop-btn"
            onClick={handleStop}
            className="shrink-0 whitespace-nowrap rounded bg-rose-600 px-3 py-1.5 font-semibold text-white hover:bg-rose-500"
          >
            {t("proto.sse.stop")}
          </button>
        ) : (
          <button
            type="button"
            onClick={() => void handleConnect()}
            className="shrink-0 whitespace-nowrap rounded bg-[#22D3EE] px-3 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300"
          >
            {t("proto.sse.subscribe")}
          </button>
        )}
      </div>

      {busy && (
        <div role="status" className="rounded border border-[#1F2B42] bg-[#0F1626] px-2.5 py-1 text-slate-300">
          {t("proto.sse.streaming")}
        </div>
      )}

      {stoppedNotice && !busy && (
        <div role="status" className="rounded border border-amber-900/60 bg-amber-950/30 px-2.5 py-1 text-amber-200">
          {t("proto.sse.stopped")}
        </div>
      )}

      {error && (
        <div role="alert" className="rounded border border-rose-900 bg-rose-950/60 p-2 text-rose-200">
          {error}
        </div>
      )}

      {combineLlm && events.length > 0 && (
        <div className="rounded border border-emerald-900/50 bg-emerald-950/20 p-2.5 text-xs text-emerald-100">
          <div className="mb-1 text-[12px] font-semibold uppercase tracking-wide text-emerald-400">
            {t("proto.sse.combinedHeading")}
          </div>
          <div className="whitespace-pre-wrap font-mono">{combinedText}</div>
        </div>
      )}

      <div className="min-h-0 flex-1 overflow-auto rounded border border-[#1F2B42] bg-[#0F1626] p-2 font-mono text-[13px]">
        {events.length === 0 ? (
          <div className="py-6 text-center text-slate-500">{t("proto.sse.empty")}</div>
        ) : (
          events.map((ev) => (
            <div key={ev.id} className="flex gap-2 border-b border-[#1F2B42] py-1">
              <span className="w-20 shrink-0 text-emerald-400">{ev.eventType}</span>
              <span className="break-all text-slate-200">{ev.data}</span>
            </div>
          ))
        )}
      </div>
    </div>
  );
}

export function McpConsole() {
  const { mcpConfig, setMcpConfig } = useRadomeStore();
  const { t } = useI18n();
  const transport: McpTransport = mcpConfig.transport ?? "stdio";
  const endpoint = mcpConfig.endpoint ?? "http://127.0.0.1:8787/mcp";
  const command = mcpConfig.command ?? "npx";
  const argsText =
    mcpConfig.args !== undefined
      ? mcpConfig.args.join(" ")
      : "-y @modelcontextprotocol/server-filesystem .";
  const setTransport = (next: McpTransport) => setMcpConfig({ transport: next });
  const setEndpoint = (next: string) => setMcpConfig({ endpoint: next });
  const setCommand = (next: string) => setMcpConfig({ command: next });
  const setArgsText = (next: string) =>
    setMcpConfig({
      args: next
        .split(/\s+/)
        .map((s) => s.trim())
        .filter(Boolean),
    });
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
        <span className="rounded bg-[#141E33] px-2 py-1 font-mono text-[13px] font-semibold text-indigo-300">
          MCP
        </span>
        <select
          aria-label={t("proto.mcp.transportAria")}
          value={transport}
          onChange={(e) => {
            setTransport(e.target.value as McpTransport);
            setTrustStatus(null);
            setTools([]);
          }}
          className="radome-input min-w-36 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1.5 text-xs"
        >
          <option value="http">{t("proto.mcp.http")}</option>
          <option value="sse">{t("proto.mcp.sse")}</option>
          <option value="stdio">{t("proto.mcp.stdio")}</option>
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
              placeholder={t("proto.mcp.cmdPlaceholder")}
              className="radome-input w-28 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1.5 font-mono text-xs"
            />
            <input
              type="text"
              aria-label="MCP stdio arguments"
              value={argsText}
              onChange={(e) => {
                setArgsText(e.target.value);
                setTrustStatus(null);
              }}
              placeholder={t("proto.mcp.argsPlaceholder")}
              className="radome-input min-w-44 flex-1 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1.5 font-mono text-xs"
            />
          </>
        ) : (
          <input
            type="text"
            aria-label="MCP Endpoint URL"
            value={endpoint}
            onChange={(e) => setEndpoint(e.target.value)}
            placeholder="http://127.0.0.1:8787/mcp"
            className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0F1626] px-2.5 py-1.5 font-mono text-xs"
          />
        )}

        <button
          type="button"
          onClick={() => void handleDiscoverTools()}
          className="shrink-0 whitespace-nowrap rounded bg-[#22D3EE] px-3 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300"
        >
          {t("proto.mcp.connect")}
        </button>
      </div>

      {transport === "stdio" && (
        <div className="flex items-center justify-between rounded border border-amber-900/60 bg-amber-950/25 px-2.5 py-1.5 text-[13px] text-amber-200">
          <span>{t("proto.mcp.stdioNote")}</span>
          {trustStatus?.trusted && (
            <span className="shrink-0 rounded bg-emerald-900/70 px-1.5 py-0.5 font-mono text-[12px] text-emerald-200">
              {t("proto.mcp.trusted", { hash: trustStatus.commandSha256?.slice(0, 10) ?? "" })}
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
        <div className="flex min-h-0 flex-col rounded border border-[#1F2B42] bg-[#0F1626] p-2">
          <div className="mb-1.5 text-[13px] font-semibold text-slate-400">
            {t("proto.mcp.toolsHeading", { count: tools.length })}
          </div>
          <div className="min-h-0 flex-1 space-y-1 overflow-auto">
            {tools.map((tool) => (
              <button
                key={tool.name}
                type="button"
                onClick={() => setSelectedTool(tool.name)}
                className={`w-full rounded border p-2 text-left ${
                  selectedTool === tool.name
                    ? "border-[#22D3EE] bg-[#141E33]"
                    : "border-[#1F2B42] bg-[#0B1120]/50 hover:bg-[#141E33]"
                }`}
              >
                <div className="font-mono font-semibold text-slate-100">{tool.name}</div>
                <div className="text-[13px] text-slate-400">{tool.description}</div>
              </button>
            ))}
          </div>
        </div>

        <div className="flex min-h-0 flex-col gap-2">
          <label className="text-[13px] font-semibold text-slate-400">
            {t("proto.mcp.argsHeading", { tool: selectedTool || t("proto.mcp.selectTool") })}
          </label>
          <textarea
            aria-label="MCP Tool Arguments"
            value={toolArgsJson}
            onChange={(e) => setToolArgsJson(e.target.value)}
            className="radome-input min-h-24 flex-1 resize-none rounded border border-[#1F2B42] bg-[#0F1626] p-2 font-mono text-xs"
          />
          <button
            type="button"
            disabled={!selectedTool}
            onClick={() => void handleCallTool()}
            className="self-end whitespace-nowrap rounded bg-[#22D3EE] px-3 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300 disabled:opacity-40"
          >
            {t("proto.mcp.invoke")}
          </button>
          {callResult && (
            <pre className="max-h-28 overflow-auto rounded border border-[#1F2B42] bg-[#0F1626] p-2 font-mono text-[13px] text-emerald-200">
              {callResult.contentText}
            </pre>
          )}
        </div>
      </div>

      {showTrustModal && trustStatus && (
        <div
          role="dialog"
          aria-modal="true"
          aria-label={t("proto.mcp.trustModalAria")}
          className="fixed inset-0 z-50 flex items-center justify-center bg-[#0B1120]/80 p-4"
        >
          <div className="w-full max-w-lg rounded-lg border border-amber-700/70 bg-[#0F1626] p-4 shadow-xl">
            <h3 className="text-sm font-semibold text-amber-300">{t("proto.mcp.trustTitle")}</h3>
            <p className="mt-1.5 text-xs text-slate-300">{t("proto.mcp.trustDesc")}</p>
            <div className="mt-3 space-y-1.5 rounded border border-[#1F2B42] bg-[#0B1120] p-2.5 font-mono text-[13px]">
              <div>
                <span className="text-slate-500">{t("proto.mcp.commandLabel")}</span>
                <span className="text-slate-100">{trustStatus.commandPreview}</span>
              </div>
              <div>
                <span className="text-slate-500">SHA-256: </span>
                <span className="break-all text-amber-300">{trustStatus.commandSha256}</span>
              </div>
            </div>
            <div className="mt-4 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setShowTrustModal(false)}
                className="rounded border border-[#1F2B42] px-3 py-1.5 text-xs text-slate-300 hover:bg-[#141E33]"
              >
                {t("proto.mcp.deny")}
              </button>
              <button
                type="button"
                onClick={() => void handleApproveStdio()}
                className="rounded bg-amber-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-amber-500"
              >
                {t("proto.mcp.approve")}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
