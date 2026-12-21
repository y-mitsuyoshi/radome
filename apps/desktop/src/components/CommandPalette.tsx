import { useEffect, useMemo, useRef, useState } from "react";
import { useRadomeStore } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type { CollectionNode, CollectionRequestItem, ProtocolKind } from "../lib/types";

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
    environments,
    setActiveEnv,
    setEnvDrawerOpen,
    setToolsDrawerOpen,
    setAiDrawerOpen,
    setMigrationModalOpen,
    setRunnerDrawerOpen,
    toggleTheme,
  } = useWorkspaceStore();
  const { setProtocol, loadFromCollectionRequest, openNewTab, sendRequest } = useRadomeStore();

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

    const envCommands: PaletteCommand[] = environments.map((env) => ({
      id: `env:${env.name}`,
      label: `Switch environment to ${env.name}`,
      category: "Environment",
      detail: env.isProduction
        ? `Activate ${env.name} (PRODUCTION GUARDED)`
        : `Activate ${env.name} variable layer`,
      run: () => setActiveEnv(env.name),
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
        id: "act:new-tab",
        label: "Open New Request Tab",
        category: "Action",
        detail: "Create a clean request tab",
        run: () => openNewTab({ title: "New Request" }),
      },
      {
        id: "act:migrate",
        label: "Launch Insomnia / Postman Migration Wizard",
        category: "Drawer",
        detail: "1-click import with automatic secret vaulting",
        run: () => setMigrationModalOpen(true),
      },
      {
        id: "act:runner",
        label: "Open Collection Runner",
        category: "Drawer",
        detail: "Run workspace folder suites with assertions",
        run: () => setRunnerDrawerOpen(true),
      },
      {
        id: "act:vault",
        label: "Open Environment & Vault Secrets",
        category: "Drawer",
        detail: "Manage layered variables, encrypted vault & team sharing",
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
      {
        id: "act:theme",
        label: "Toggle Dark / Light Theme",
        category: "Appearance",
        detail: "Switch in-memory color scheme",
        run: () => toggleTheme(),
      },
    ];

    return [...actionCommands, ...reqCommands, ...protoCommands, ...envCommands];
  }, [
    tree,
    environments,
    loadFromCollectionRequest,
    openNewTab,
    setProtocol,
    setActiveEnv,
    sendRequest,
    setEnvDrawerOpen,
    setToolsDrawerOpen,
    setAiDrawerOpen,
    setMigrationModalOpen,
    setRunnerDrawerOpen,
    toggleTheme,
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
      className="fixed inset-0 z-50 flex items-start justify-center bg-[#0B1120]/75 pt-20 backdrop-blur-xs"
      onClick={() => setCommandPaletteOpen(false)}
    >
      <div
        className="w-full max-w-xl overflow-hidden rounded-xl border border-[#24324E] bg-[#0F172A] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="border-b border-[#24324E] p-3">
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
            className="w-full bg-transparent text-sm text-slate-100 placeholder:text-slate-500 focus:outline-none"
          />
        </div>
        <div className="max-h-80 overflow-auto p-1.5">
          {filtered.length === 0 ? (
            <div className="px-3 py-6 text-center text-xs text-slate-500">
              No matching commands.
            </div>
          ) : (
            filtered.map((cmd, index) => (
              <button
                key={cmd.id}
                type="button"
                onClick={() => executeCommand(cmd)}
                className={`flex w-full items-center justify-between gap-2 rounded-md px-3 py-2 text-left text-xs ${
                  index === selectedIndex
                    ? "bg-[#22D3EE]/20 text-white ring-1 ring-[#22D3EE]/40"
                    : "text-slate-300 hover:bg-[#131D33]"
                }`}
              >
                <div className="min-w-0">
                  <div className="truncate font-medium">{cmd.label}</div>
                  <div className="truncate font-mono text-[10px] text-slate-400">{cmd.detail}</div>
                </div>
                <span className="shrink-0 rounded bg-[#131D33] px-1.5 py-0.5 text-[10px] text-cyan-300">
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
