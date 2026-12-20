import { useState } from "react";
import { useRadomeStore } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type { CollectionNode, CollectionRequestItem, ProtocolKind } from "../lib/types";

function protocolBadgeClass(protocol: ProtocolKind, method: string): string {
  if (protocol === "graphql") return "text-pink-400";
  if (protocol === "grpc") return "text-cyan-400";
  if (protocol === "websocket") return "text-amber-400";
  if (protocol === "sse") return "text-emerald-400";
  if (protocol === "mcp") return "text-violet-400";
  switch (method.toUpperCase()) {
    case "POST":
      return "text-amber-400";
    case "PUT":
    case "PATCH":
      return "text-sky-400";
    case "DELETE":
      return "text-rose-400";
    default:
      return "text-emerald-400";
  }
}

function filterTree(nodes: readonly CollectionNode[], query: string): CollectionNode[] {
  const q = query.trim().toLowerCase();
  if (!q) {
    return [...nodes];
  }
  const out: CollectionNode[] = [];
  for (const node of nodes) {
    if (node.kind === "request") {
      const hay = `${node.name} ${node.method} ${node.protocol} ${node.url} ${node.tags.join(" ")}`.toLowerCase();
      if (hay.includes(q)) {
        out.push(node);
      }
    } else {
      const kids = filterTree(node.children, q);
      if (kids.length > 0 || node.name.toLowerCase().includes(q)) {
        out.push({ ...node, children: kids });
      }
    }
  }
  return out;
}

export function Sidebar() {
  const {
    workspace,
    tree,
    sidebarFilter,
    setSidebarFilter,
    setCommandPaletteOpen,
    initWorkspace,
    openWorkspace,
    addCollectionRequest,
  } = useWorkspaceStore();
  const { loadFromCollectionRequest, history, inspectHistoryEntry, setDiffBaselineId } =
    useRadomeStore();

  const [collapsedFolders, setCollapsedFolders] = useState<Set<string>>(() => new Set());
  const [wsModalMode, setWsModalMode] = useState<"closed" | "init" | "open">("closed");
  const [wsPathInput, setWsPathInput] = useState(workspace.path ?? "./radome-workspace");
  const [wsNameInput, setWsNameInput] = useState(workspace.name);
  const [wsStatusMsg, setWsStatusMsg] = useState<string | null>(null);
  const [section, setSection] = useState<"collections" | "history">("collections");

  const filteredTree = filterTree(tree, sidebarFilter);

  const toggleFolder = (id: string) => {
    setCollapsedFolders((prev) => {
      const next = new Set(prev);
      if (next.has(id)) {
        next.delete(id);
      } else {
        next.add(id);
      }
      return next;
    });
  };

  const handleSelectRequest = (req: CollectionRequestItem) => {
    loadFromCollectionRequest(req);
  };

  const handleCreateQuickRequest = () => {
    const id = `req-new-${Date.now()}`;
    const item: CollectionRequestItem = {
      id,
      kind: "request",
      name: "New HTTP Request",
      protocol: "http",
      method: "GET",
      url: "https://api.example.invalid/v1/resource",
      tags: ["draft"],
      headers: [["Accept", "application/json"]],
    };
    addCollectionRequest(item);
    loadFromCollectionRequest(item);
  };

  const handleWorkspaceAction = async () => {
    setWsStatusMsg(null);
    try {
      if (wsModalMode === "init") {
        await initWorkspace(wsPathInput, wsNameInput);
      } else if (wsModalMode === "open") {
        await openWorkspace(wsPathInput);
      }
      setWsModalMode("closed");
    } catch (err) {
      setWsStatusMsg(err instanceof Error ? err.message : String(err));
    }
  };

  const renderNode = (node: CollectionNode, depth = 0) => {
    if (node.kind === "folder") {
      const isCollapsed = collapsedFolders.has(node.id);
      return (
        <div key={node.id}>
          <button
            type="button"
            onClick={() => toggleFolder(node.id)}
            style={{ paddingLeft: `${8 + depth * 12}px` }}
            className="flex w-full items-center gap-1.5 rounded px-2 py-1 text-left text-xs font-medium text-zinc-300 hover:bg-zinc-800/70"
          >
            <span className="text-[10px] text-zinc-500">{isCollapsed ? "▸" : "▾"}</span>
            <span className="truncate">{node.name}</span>
            <span className="ml-auto text-[10px] text-zinc-500">{node.children.length}</span>
          </button>
          {!isCollapsed && (
            <div className="space-y-0.5">
              {node.children.map((child) => renderNode(child, depth + 1))}
            </div>
          )}
        </div>
      );
    }

    const badge = node.protocol === "http" ? node.method : node.protocol.toUpperCase();
    return (
      <button
        key={node.id}
        type="button"
        onClick={() => handleSelectRequest(node)}
        style={{ paddingLeft: `${12 + depth * 12}px` }}
        className="flex w-full items-center gap-2 rounded px-2 py-1 text-left text-xs text-zinc-300 hover:bg-zinc-800/80 hover:text-white"
      >
        <span
          className={`w-11 shrink-0 font-mono text-[10px] font-semibold ${protocolBadgeClass(
            node.protocol,
            node.method,
          )}`}
        >
          {badge.slice(0, 6)}
        </span>
        <span className="min-w-0 flex-1 truncate">{node.name}</span>
      </button>
    );
  };

  return (
    <aside
      aria-label="Workspace Sidebar"
      className="flex h-full w-60 shrink-0 flex-col border-r border-zinc-800 bg-zinc-950"
    >
      <div className="border-b border-zinc-800 p-2.5">
        <div className="flex items-center justify-between gap-1">
          <div className="min-w-0">
            <div className="truncate text-xs font-semibold text-zinc-100">{workspace.name}</div>
            <div className="truncate font-mono text-[10px] text-zinc-500">
              AI: {workspace.ai_policy}
            </div>
          </div>
          <div className="flex shrink-0 items-center gap-1">
            <button
              type="button"
              onClick={() => setWsModalMode(wsModalMode === "open" ? "closed" : "open")}
              className="rounded border border-zinc-800 px-1.5 py-0.5 text-[10px] text-zinc-300 hover:bg-zinc-800"
              title="Open Workspace"
            >
              Open
            </button>
            <button
              type="button"
              onClick={() => setWsModalMode(wsModalMode === "init" ? "closed" : "init")}
              className="rounded border border-zinc-800 px-1.5 py-0.5 text-[10px] text-zinc-300 hover:bg-zinc-800"
              title="Initialize Workspace"
            >
              Init
            </button>
          </div>
        </div>

        {wsModalMode !== "closed" && (
          <div className="mt-2 space-y-1.5 rounded border border-zinc-800 bg-zinc-900 p-2 text-xs">
            <div className="font-medium text-zinc-200">
              {wsModalMode === "init" ? "Init Radome Workspace" : "Open Workspace"}
            </div>
            <input
              type="text"
              aria-label="Workspace path"
              value={wsPathInput}
              onChange={(e) => setWsPathInput(e.target.value)}
              placeholder="/path/to/workspace"
              className="w-full rounded border border-zinc-700 bg-zinc-950 px-2 py-1 font-mono text-[11px] text-zinc-100"
            />
            {wsModalMode === "init" && (
              <input
                type="text"
                aria-label="Workspace name"
                value={wsNameInput}
                onChange={(e) => setWsNameInput(e.target.value)}
                placeholder="Workspace Name"
                className="w-full rounded border border-zinc-700 bg-zinc-950 px-2 py-1 text-[11px] text-zinc-100"
              />
            )}
            {wsStatusMsg && (
              <div role="alert" className="text-[11px] text-rose-300">
                {wsStatusMsg}
              </div>
            )}
            <div className="flex justify-end gap-1">
              <button
                type="button"
                onClick={() => setWsModalMode("closed")}
                className="rounded px-2 py-0.5 text-[11px] text-zinc-400 hover:text-zinc-200"
              >
                Cancel
              </button>
              <button
                type="button"
                onClick={() => void handleWorkspaceAction()}
                className="rounded bg-indigo-600 px-2 py-0.5 text-[11px] text-white hover:bg-indigo-500"
              >
                {wsModalMode === "init" ? "Initialize" : "Open"}
              </button>
            </div>
          </div>
        )}

        <div className="mt-2 flex items-center gap-1">
          <input
            type="text"
            aria-label="Filter collections"
            value={sidebarFilter}
            onChange={(e) => setSidebarFilter(e.target.value)}
            placeholder="Filter requests..."
            className="min-w-0 flex-1 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 text-xs text-zinc-100 placeholder:text-zinc-500 focus:border-indigo-500 focus:outline-none"
          />
          <button
            type="button"
            onClick={() => setCommandPaletteOpen(true)}
            title="Open Command Palette (Ctrl/Cmd+K)"
            className="shrink-0 rounded border border-zinc-800 bg-zinc-900 px-1.5 py-1 font-mono text-[10px] text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200"
          >
            ⌘K
          </button>
        </div>
      </div>

      <div className="flex border-b border-zinc-800 text-[11px]">
        <button
          type="button"
          aria-pressed={section === "collections"}
          onClick={() => setSection("collections")}
          className={`flex-1 py-1.5 font-medium ${
            section === "collections"
              ? "border-b-2 border-indigo-500 text-zinc-100"
              : "text-zinc-400 hover:text-zinc-200"
          }`}
        >
          Collections
        </button>
        <button
          type="button"
          aria-pressed={section === "history"}
          onClick={() => setSection("history")}
          className={`flex-1 py-1.5 font-medium ${
            section === "history"
              ? "border-b-2 border-indigo-500 text-zinc-100"
              : "text-zinc-400 hover:text-zinc-200"
          }`}
        >
          History ({history.length})
        </button>
      </div>

      <div className="min-h-0 flex-1 overflow-auto p-1.5">
        {section === "collections" ? (
          <div className="space-y-1">
            <button
              type="button"
              onClick={handleCreateQuickRequest}
              className="mb-1 w-full rounded border border-dashed border-zinc-800 px-2 py-1 text-left text-[11px] text-zinc-400 hover:border-zinc-700 hover:bg-zinc-900 hover:text-zinc-200"
            >
              + New Request
            </button>
            {filteredTree.length === 0 ? (
              <div className="px-2 py-4 text-center text-xs text-zinc-500">
                No matching requests.
              </div>
            ) : (
              filteredTree.map((node) => renderNode(node))
            )}
          </div>
        ) : history.length === 0 ? (
          <div className="px-2 py-4 text-center text-xs text-zinc-500">
            No executions yet.
          </div>
        ) : (
          <div className="space-y-1">
            {history.map((entry) => (
              <div
                key={entry.executionId}
                className="rounded border border-zinc-900 bg-zinc-900/40 p-1.5 text-[11px] hover:border-zinc-800"
              >
                <div className="flex items-center justify-between gap-1 font-mono">
                  <span className="font-semibold text-indigo-300">{entry.method}</span>
                  <span
                    className={
                      entry.status < 400 ? "text-emerald-400" : "text-amber-400"
                    }
                  >
                    {entry.status}
                  </span>
                  <span className="text-zinc-500">{entry.totalMs.toFixed(0)}ms</span>
                </div>
                <div className="mt-0.5 truncate text-zinc-300" title={entry.url}>
                  {entry.url}
                </div>
                <div className="mt-1 flex gap-1">
                  <button
                    type="button"
                    onClick={() => inspectHistoryEntry(entry)}
                    className="rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] text-zinc-200 hover:bg-zinc-700"
                  >
                    Inspect
                  </button>
                  <button
                    type="button"
                    onClick={() => setDiffBaselineId(entry.executionId)}
                    className="rounded border border-zinc-700 px-1.5 py-0.5 text-[10px] text-zinc-300 hover:bg-zinc-800"
                  >
                    Set Diff Base
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
    </aside>
  );
}
