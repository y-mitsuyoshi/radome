import { useEffect, useMemo, useRef, useState } from "react";
import { formatShortcut } from "../lib/responseUtils";
import { useI18n } from "../lib/useI18n";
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
    setSettingsModalOpen,
    toggleTheme,
  } = useWorkspaceStore();
  const { setProtocol, loadFromCollectionRequest, openNewTab, sendRequest } = useRadomeStore();
  const { t } = useI18n();

  const [query, setQuery] = useState("");
  const [selectedIndex, setSelectedIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (!commandPaletteOpen) return;
    setQuery("");
    setSelectedIndex(0);
    setTimeout(() => inputRef.current?.focus(), 0);
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setCommandPaletteOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [commandPaletteOpen, setCommandPaletteOpen]);

  const commands = useMemo<PaletteCommand[]>(() => {
    const reqCommands: PaletteCommand[] = flattenRequests(tree).map((req) => ({
      id: `req:${req.id}`,
      label: req.name,
      category: t("palette.cat.request"),
      detail: `${req.protocol.toUpperCase()} ${req.method} ${req.url}`,
      run: () => loadFromCollectionRequest(req),
    }));

    const protocols: ProtocolKind[] = ["http", "graphql", "grpc", "websocket", "sse", "mcp"];
    const protoCommands: PaletteCommand[] = protocols.map((p) => ({
      id: `proto:${p}`,
      label: t("palette.protoLabel", { proto: p.toUpperCase() }),
      category: t("palette.cat.protocol"),
      detail: t("palette.protoDetail", { proto: p.toUpperCase() }),
      run: () => setProtocol(p),
    }));

    const envCommands: PaletteCommand[] = environments.map((env) => ({
      id: `env:${env.name}`,
      label: t("palette.envLabel", { env: env.name }),
      category: t("palette.cat.env"),
      detail: env.isProduction
        ? t("palette.envDetailProd", { env: env.name })
        : t("palette.envDetailNormal", { env: env.name }),
      run: () => setActiveEnv(env.name),
    }));

    const actionCommands: PaletteCommand[] = [
      {
        id: "act:send",
        label: t("palette.act.send"),
        category: t("palette.cat.action"),
        detail: formatShortcut("Enter"),
        run: () => void sendRequest(),
      },
      {
        id: "act:new-tab",
        label: t("palette.act.newTab"),
        category: t("palette.cat.action"),
        detail: t("palette.act.newTabDetail"),
        run: () => openNewTab({ title: t("header.untitledRequest") }),
      },
      {
        id: "act:settings",
        label: t("palette.act.settings"),
        category: t("palette.cat.drawer"),
        detail: t("palette.act.settingsDetail"),
        run: () => setSettingsModalOpen(true),
      },
      {
        id: "act:vault",
        label: t("palette.act.vault"),
        category: t("palette.cat.drawer"),
        detail: t("palette.act.vaultDetail"),
        run: () => setEnvDrawerOpen(true),
      },
      {
        id: "act:runner",
        label: t("palette.act.runner"),
        category: t("palette.cat.drawer"),
        detail: t("palette.act.runnerDetail"),
        run: () => setRunnerDrawerOpen(true),
      },
      {
        id: "act:tools",
        label: t("palette.act.tools"),
        category: t("palette.cat.drawer"),
        detail: t("palette.act.toolsDetail"),
        run: () => setToolsDrawerOpen(true),
      },
      {
        id: "act:ai",
        label: t("palette.act.ai"),
        category: t("palette.cat.drawer"),
        detail: t("palette.act.aiDetail"),
        run: () => setAiDrawerOpen(true),
      },
      {
        id: "act:migrate",
        label: t("palette.act.migrate"),
        category: t("palette.cat.drawer"),
        detail: t("palette.act.migrateDetail"),
        run: () => setMigrationModalOpen(true),
      },
      {
        id: "act:theme",
        label: t("palette.act.theme"),
        category: t("palette.cat.appearance"),
        detail: t("palette.act.themeDetail"),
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
    setSettingsModalOpen,
    toggleTheme,
    t,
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
      aria-label={t("palette.aria")}
      className="fixed inset-0 z-50 flex items-start justify-center bg-[#0B1120]/75 pt-20"
      onClick={() => setCommandPaletteOpen(false)}
    >
      <div
        className="radome-surface-panel w-full max-w-xl overflow-hidden rounded-lg border border-[#1F2B42] bg-[#0F1626] shadow-xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="border-b border-[#1F2B42] p-3">
          <input
            ref={inputRef}
            type="text"
            aria-label={t("palette.searchAria")}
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
            placeholder={t("palette.placeholder")}
            className="w-full bg-transparent text-sm text-slate-100 placeholder:text-slate-500 focus:outline-none"
          />
        </div>
        <div className="max-h-80 overflow-auto p-1.5">
          {filtered.length === 0 ? (
            <div className="px-3 py-6 text-center text-xs text-slate-500">
              {t("palette.empty")}
            </div>
          ) : (
            filtered.map((cmd, index) => (
              <button
                key={cmd.id}
                type="button"
                onClick={() => executeCommand(cmd)}
                className={`flex w-full items-center justify-between gap-2 rounded px-3 py-2 text-left text-xs ${
                  index === selectedIndex
                    ? "bg-[#141E33] text-white ring-1 ring-[#22D3EE]/50"
                    : "text-slate-300 hover:bg-[#141E33]"
                }`}
              >
                <div className="min-w-0">
                  <div className="truncate font-medium">{cmd.label}</div>
                  <div className="truncate font-mono text-[12px] text-slate-400">{cmd.detail}</div>
                </div>
                <span className="shrink-0 whitespace-nowrap rounded border border-[#1F2B42] bg-[#0B1120] px-1.5 py-0.5 text-[12px] text-slate-300">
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
