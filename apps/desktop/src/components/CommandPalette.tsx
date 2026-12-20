import { useEffect, useMemo, useRef, useState } from "react";
import { useRadomeStore } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type { CollectionNode, CollectionRequestItem, EnvironmentLayerName, ProtocolKind } from "../lib/types";

interface PaletteCommand {
  id: string;
  label: string;
  category: string;
  detail: string;
  run: () => void;
}

function flattenRequests(nodes: readonly CollectionNode[]): CollectionRequestItem[] {
  const out: CollectionRequestItem[] = [];
  for (const node of nodes) {
    if (node.kind === "request") {
      out.push(node);
    } else {
      out.push(...flattenRequests(node.children));
    }
  }
  return out;
}

export function CommandPalette() {
  const {
    commandPaletteOpen,
    setCommandPaletteOpen,
    tree,
    setActiveEnv,
    setEnvDrawerOpen,
    setToolsDrawerOpen,
    setAiDrawerOpen,
  } = useWorkspaceStore();
  const { setProtocol, loadFromCollectionRequest, sendRequest } = useRadomeStore();

  const [query, setQuery] = useState("");
  const [selectedIndex, setSelectedIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (commandPaletteOpen) {
      setQuery("");
      setSelectedIndex(0);
      setTimeout(() => inputRef.current?.focus(), 0);
    }
  }, [commandPaletteOpen]);

  const commands = useMemo<PaletteCommand[]>(() => {
    const reqCommands: PaletteCommand[] = flattenRequests(tree).map((req) => ({
      id: `req:${req.id}`,
      label: req.name,
      category: "Request",
      detail: `${req.protocol.toUpperCase()} ${req.method} ${req.url}`,
      run: () => loadFromCollectionRequest(req),
    }));

    const protocols: ProtocolKind[] = ["http", "graphql", "grpc", "websocket", "sse", "mcp"];
    const protoCommands: PaletteCommand[] = protocols.map((p) => ({
      id: `proto:${p}`,
      label: `Switch protocol to ${p.toUpperCase()}`,
      category: "Protocol",
      detail: `Open ${p.toUpperCase()} request console`,
      run: () => setProtocol(p),
    }));

    const envs: EnvironmentLayerName[] = ["base", "dev", "staging", "prod"];
    const envCommands: PaletteCommand[] = envs.map((env) => ({
      id: `env:${env}`,
      label: `Switch environment to ${env}`,
      category: "Environment",
      detail: `Activate ${env} variable layer`,
      run: () => setActiveEnv(env),
    }));

    const actionCommands: PaletteCommand[] = [
      {
        id: "act:send",
        label: "Send Active Request",
        category: "Action",
        detail: "Cmd/Ctrl+Enter",
        run: () => void sendRequest(),
      },
      {
        id: "act:vault",
        label: "Open Environment & Vault Secrets",
        category: "Drawer",
        detail: "Manage layered variables and OS keyring secrets",
        run: () => setEnvDrawerOpen(true),
      },
      {
        id: "act:tools",
        label: "Open Tools (Import, Snippets, OpenAPI, Mock, Git)",
        category: "Drawer",
        detail: "Developer utilities drawer",
        run: () => setToolsDrawerOpen(true),
      },
      {
        id: "act:ai",
        label: "Open BYOK AI Assistant",
        category: "Drawer",
        detail: "Dry-run SecretScrubber preview & AI workflows",
        run: () => setAiDrawerOpen(true),
      },
    ];

    return [...actionCommands, ...reqCommands, ...protoCommands, ...envCommands];
  }, [
    tree,
    loadFromCollectionRequest,
    setProtocol,
    setActiveEnv,
    sendRequest,
    setEnvDrawerOpen,
    setToolsDrawerOpen,
    setAiDrawerOpen,
  ]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) {
      return commands;
    }
    return commands.filter((cmd) =>
      `${cmd.label} ${cmd.category} ${cmd.detail}`.toLowerCase().includes(q),
    );
  }, [commands, query]);

  if (!commandPaletteOpen) {
    return null;
  }

  const executeCommand = (cmd: PaletteCommand | undefined) => {
    if (!cmd) return;
    setCommandPaletteOpen(false);
    cmd.run();
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Command Palette"
      className="fixed inset-0 z-50 flex items-start justify-center bg-black/70 pt-20"
      onClick={() => setCommandPaletteOpen(false)}
    >
      <div
        className="w-full max-w-xl overflow-hidden rounded-lg border border-zinc-700 bg-zinc-900 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="border-b border-zinc-800 p-3">
          <input
            ref={inputRef}
            type="text"
            aria-label="Command palette search"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setSelectedIndex(0);
            }}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                setCommandPaletteOpen(false);
              } else if (e.key === "ArrowDown") {
                e.preventDefault();
                setSelectedIndex((i) =>
                  filtered.length === 0 ? 0 : Math.min(filtered.length - 1, i + 1),
                );
              } else if (e.key === "ArrowUp") {
                e.preventDefault();
                setSelectedIndex((i) => Math.max(0, i - 1));
              } else if (e.key === "Enter") {
                e.preventDefault();
                executeCommand(filtered[selectedIndex]);
              }
            }}
            placeholder="Type a request name, protocol, environment, or command..."
            className="w-full bg-transparent text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none"
          />
        </div>
        <div className="max-h-80 overflow-auto p-1.5">
          {filtered.length === 0 ? (
            <div className="px-3 py-6 text-center text-xs text-zinc-500">
              No matching commands.
            </div>
          ) : (
            filtered.map((cmd, index) => (
              <button
                key={cmd.id}
                type="button"
                onClick={() => executeCommand(cmd)}
                className={`flex w-full items-center justify-between gap-2 rounded px-3 py-2 text-left text-xs ${
                  index === selectedIndex
                    ? "bg-indigo-600/30 text-white"
                    : "text-zinc-300 hover:bg-zinc-800"
                }`}
              >
                <div className="min-w-0">
                  <div className="truncate font-medium">{cmd.label}</div>
                  <div className="truncate font-mono text-[10px] text-zinc-400">
                    {cmd.detail}
                  </div>
                </div>
                <span className="shrink-0 rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] text-zinc-400">
                  {cmd.category}
                </span>
              </button>
            ))
          )}
        </div>
      </div>
    </div>
  );
}
