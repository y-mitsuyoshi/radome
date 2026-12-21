import { useState } from "react";
import { useRadomeStore } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type { CollectionNode, CollectionRequestItem, ProtocolKind } from "../lib/types";

function protocolBadgeClass(protocol: ProtocolKind, method: string): string {
  if (protocol === "graphql") return "text-pink-400";
  if (protocol === "grpc") return "text-[#22D3EE]";
  if (protocol === "websocket") return "text-amber-400";
  if (protocol === "sse") return "text-emerald-400";
  if (protocol === "mcp") return "text-indigo-400";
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
    setMigrationModalOpen,
    setRunnerDrawerOpen,
    setRunnerFolderPath,
    initWorkspace,
    openWorkspace,
    addCollectionRequest,
    createFolderInWorkspace,
    deleteRequestFromWorkspace,
    renameCollectionNode,
    duplicateCollectionRequest,
  } = useWorkspaceStore();
  const {
    loadFromCollectionRequest,
    openNewTab,
    history,
    inspectHistoryEntry,
    setDiffBaselineId,
  } = useRadomeStore();

  const [collapsedFolders, setCollapsedFolders] = useState<Set<string>>(() => new Set());
  const [wsModalMode, setWsModalMode] = useState<"closed" | "init" | "open">("closed");
  const [wsPathInput, setWsPathInput] = useState(workspace.path ?? "./radome-workspace");
  const [wsNameInput, setWsNameInput] = useState(workspace.name);
  const [wsStatusMsg, setWsStatusMsg] = useState<string | null>(null);
  const [section, setSection] = useState<"collections" | "history">("collections");
  const [creatingFolder, setCreatingFolder] = useState(false);
  const [newFolderName, setNewFolderName] = useState("");
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [renameDraft, setRenameDraft] = useState("");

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

  const handleOpenInTab = (req: CollectionRequestItem) => {
    openNewTab({
      title: req.name,
      relativePath: req.relativePath ?? null,
      protocol: req.protocol,
      method: req.method,
      url: req.url,
      body: req.body ?? '{\n  "hello": "radome"\n}',
    });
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
      url: "{{ env.BASE_URL }}/v1/resource",
      tags: ["draft"],
      headers: [["Accept", "application/json"]],
    };
    addCollectionRequest(item);
    openNewTab({ title: item.name, method: item.method, url: item.url });
    loadFromCollectionRequest(item);
  };

  const handleCreateFolder = async () => {
    if (!newFolderName.trim()) return;
    await createFolderInWorkspace(newFolderName.trim());
    setNewFolderName("");
    setCreatingFolder(false);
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
          <div
            style={{ paddingLeft: `${8 + depth * 12}px` }}
            className="group flex w-full items-center gap-1 rounded px-2 py-1 text-left text-xs font-medium text-slate-300 hover:bg-[#131D33]"
          >
            <button
              type="button"
              onClick={() => toggleFolder(node.id)}
              className="flex min-w-0 flex-1 items-center gap-1.5 text-left"
            >
              <span className="text-[10px] text-slate-500">{isCollapsed ? "▸" : "▾"}</span>
              <span className="truncate">{node.name}</span>
              <span className="ml-auto text-[10px] text-slate-500">{node.children.length}</span>
            </button>
            <button
              type="button"
              title={`Run folder "${node.name}"`}
              onClick={() => {
                setRunnerFolderPath(node.relativePath ?? node.name);
                setRunnerDrawerOpen(true);
              }}
              className="hidden rounded bg-[#22D3EE]/15 px-1.5 py-0.5 text-[10px] text-[#22D3EE] hover:bg-[#22D3EE]/25 group-hover:inline-block"
            >
              Run
            </button>
          </div>
          {!isCollapsed && (
            <div className="space-y-0.5">
              {node.children.map((child) => renderNode(child, depth + 1))}
            </div>
          )}
        </div>
      );
    }

    const badge = node.protocol === "http" ? node.method : node.protocol.toUpperCase();
    const isRenaming = renamingId === node.id;
    return (
      <div
        key={node.id}
        style={{ paddingLeft: `${10 + depth * 12}px` }}
        className="group flex w-full items-center gap-1 rounded px-1.5 py-1 text-xs text-slate-300 hover:bg-[#131D33] hover:text-white"
      >
        {isRenaming ? (
          <input
            type="text"
            aria-label="Rename request"
            value={renameDraft}
            onChange={(e) => setRenameDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                renameCollectionNode(node.id, renameDraft);
                setRenamingId(null);
              } else if (e.key === "Escape") {
                setRenamingId(null);
              }
            }}
            onBlur={() => {
              renameCollectionNode(node.id, renameDraft);
              setRenamingId(null);
            }}
            className="min-w-0 flex-1 rounded border border-[#22D3EE] bg-[#0B1120] px-1.5 py-0.5 text-xs text-slate-100"
          />
        ) : (
          <button
            type="button"
            onClick={() => handleSelectRequest(node)}
            className="flex min-w-0 flex-1 items-center gap-2 text-left"
          >
            <span
              className={`w-10 shrink-0 font-mono text-[10px] font-semibold ${protocolBadgeClass(
                node.protocol,
                node.method,
              )}`}
            >
              {badge.slice(0, 6)}
            </span>
            <span className="min-w-0 flex-1 truncate">{node.name}</span>
          </button>
        )}
        {!isRenaming && (
          <div className="hidden shrink-0 items-center gap-0.5 group-hover:flex">
            <button
              type="button"
              title="Open in New Tab"
              onClick={() => handleOpenInTab(node)}
              className="rounded px-1 text-[10px] text-cyan-300 hover:bg-[#1E293B]"
            >
              ↗
            </button>
            <button
              type="button"
              title="Rename"
              onClick={() => {
                setRenamingId(node.id);
                setRenameDraft(node.name);
              }}
              className="rounded px-1 text-[10px] text-slate-400 hover:bg-[#1E293B] hover:text-slate-100"
            >
              ✎
            </button>
            <button
              type="button"
              title="Duplicate"
              onClick={() => {
                const dup = duplicateCollectionRequest(node);
                handleOpenInTab(dup);
              }}
              className="rounded px-1 text-[10px] text-slate-400 hover:bg-[#1E293B] hover:text-slate-100"
            >
              ⧉
            </button>
            <button
              type="button"
              title="Delete"
              onClick={() => void deleteRequestFromWorkspace(node.id, node.relativePath)}
              className="rounded px-1 text-[10px] text-rose-400 hover:bg-rose-950/60"
            >
              ×
            </button>
          </div>
        )}
      </div>
    );
  };

  return (
    <aside
      aria-label="Workspace Sidebar"
      className="radome-surface-panel flex h-full w-64 shrink-0 flex-col border-r border-[#24324E] bg-[#0F172A]"
    >
      <div className="border-b border-[#24324E] p-2.5">
        <div className="flex items-center justify-between gap-1">
          <div className="min-w-0">
            <div className="truncate text-xs font-semibold text-slate-100">{workspace.name}</div>
            <div className="truncate font-mono text-[10px] text-slate-400">
              AI: {workspace.ai_policy}
            </div>
          </div>
          <div className="flex shrink-0 items-center gap-1">
            <button
              type="button"
              onClick={() => setWsModalMode(wsModalMode === "open" ? "closed" : "open")}
              className="rounded border border-[#24324E] px-1.5 py-0.5 text-[10px] text-slate-300 hover:bg-[#131D33]"
              title="Open Workspace"
            >
              Open
            </button>
            <button
              type="button"
              onClick={() => setWsModalMode(wsModalMode === "init" ? "closed" : "init")}
              className="rounded border border-[#24324E] px-1.5 py-0.5 text-[10px] text-slate-300 hover:bg-[#131D33]"
              title="Initialize Workspace"
            >
              Init
            </button>
          </div>
        </div>

        {wsModalMode !== "closed" && (
          <div className="mt-2 space-y-1.5 rounded border border-[#24324E] bg-[#131D33] p-2 text-xs">
            <div className="font-medium text-slate-200">
              {wsModalMode === "init" ? "Init Radome Workspace" : "Open Workspace"}
            </div>
            <input
              type="text"
              aria-label="Workspace path"
              value={wsPathInput}
              onChange={(e) => setWsPathInput(e.target.value)}
              placeholder="/path/to/workspace"
              className="radome-input w-full rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 font-mono text-[11px] text-slate-100"
            />
            {wsModalMode === "init" && (
              <input
                type="text"
                aria-label="Workspace name"
                value={wsNameInput}
                onChange={(e) => setWsNameInput(e.target.value)}
                placeholder="Workspace Name"
                className="radome-input w-full rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 text-[11px] text-slate-100"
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
                className="rounded px-2 py-0.5 text-[11px] text-slate-400 hover:text-slate-200"
              >
                Cancel
              </button>
              <button
                type="button"
                onClick={() => void handleWorkspaceAction()}
                className="rounded bg-[#22D3EE] px-2 py-0.5 text-[11px] font-semibold text-[#0B1120] hover:bg-cyan-300"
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
            className="radome-input min-w-0 flex-1 rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 text-xs text-slate-100 placeholder:text-slate-500 focus:border-[#22D3EE] focus:outline-none"
          />
          <button
            type="button"
            onClick={() => setCommandPaletteOpen(true)}
            title="Open Command Palette (Ctrl/Cmd+K)"
            className="shrink-0 rounded border border-[#24324E] bg-[#131D33] px-1.5 py-1 font-mono text-[10px] text-slate-400 hover:bg-[#1E293B] hover:text-slate-200"
          >
            ⌘K
          </button>
        </div>

        <button
          type="button"
          onClick={() => setMigrationModalOpen(true)}
          className="mt-2 flex w-full items-center justify-center gap-1.5 rounded-md border border-[#6366F1]/50 bg-[#6366F1]/15 px-2 py-1 text-[11px] font-medium text-indigo-200 transition-colors hover:bg-[#6366F1]/25"
        >
          <span>⇄</span>
          <span>Migrate Insomnia / Postman</span>
        </button>
      </div>

      <div className="flex border-b border-[#24324E] text-[11px]">
        <button
          type="button"
          aria-pressed={section === "collections"}
          onClick={() => setSection("collections")}
          className={`flex-1 py-1.5 font-medium ${
            section === "collections"
              ? "border-b-2 border-[#22D3EE] text-slate-100"
              : "text-slate-400 hover:text-slate-200"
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
              ? "border-b-2 border-[#22D3EE] text-slate-100"
              : "text-slate-400 hover:text-slate-200"
          }`}
        >
          History ({history.length})
        </button>
      </div>

      <div className="min-h-0 flex-1 overflow-auto p-1.5">
        {section === "collections" ? (
          <div className="space-y-1">
            <div className="mb-1 flex items-center gap-1">
              <button
                type="button"
                onClick={handleCreateQuickRequest}
                className="flex-1 rounded border border-dashed border-[#24324E] px-2 py-1 text-left text-[11px] text-slate-300 hover:border-[#22D3EE]/60 hover:bg-[#131D33] hover:text-[#22D3EE]"
              >
                + New Request
              </button>
              <button
                type="button"
                onClick={() => setCreatingFolder((v) => !v)}
                className="rounded border border-dashed border-[#24324E] px-2 py-1 text-[11px] text-slate-400 hover:border-[#22D3EE]/60 hover:bg-[#131D33] hover:text-slate-200"
                title="Create Folder"
              >
                + Folder
              </button>
            </div>

            {creatingFolder && (
              <div className="mb-1 flex items-center gap-1">
                <input
                  type="text"
                  aria-label="New folder name"
                  value={newFolderName}
                  onChange={(e) => setNewFolderName(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") void handleCreateFolder();
                    if (e.key === "Escape") setCreatingFolder(false);
                  }}
                  placeholder="Folder name..."
                  className="radome-input min-w-0 flex-1 rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 text-[11px]"
                />
                <button
                  type="button"
                  onClick={() => void handleCreateFolder()}
                  className="rounded bg-[#22D3EE] px-2 py-1 text-[10px] font-semibold text-[#0B1120]"
                >
                  Add
                </button>
              </div>
            )}

            {filteredTree.length === 0 ? (
              <div className="px-2 py-4 text-center text-xs text-slate-500">
                No matching requests.
              </div>
            ) : (
              filteredTree.map((node) => renderNode(node))
            )}
          </div>
        ) : history.length === 0 ? (
          <div className="px-2 py-4 text-center text-xs text-slate-500">No executions yet.</div>
        ) : (
          <div className="space-y-1">
            {history.map((entry) => (
              <div
                key={entry.executionId}
                className="rounded border border-[#24324E]/70 bg-[#131D33]/60 p-1.5 text-[11px] hover:border-[#22D3EE]/40"
              >
                <div className="flex items-center justify-between gap-1 font-mono">
                  <span className="font-semibold text-[#22D3EE]">{entry.method}</span>
                  <span className={entry.status < 400 ? "text-emerald-400" : "text-amber-400"}>
                    {entry.status}
                  </span>
                  <span className="text-slate-500">{entry.totalMs.toFixed(0)}ms</span>
                </div>
                <div className="mt-0.5 truncate text-slate-300" title={entry.url}>
                  {entry.url}
                </div>
                <div className="mt-1 flex gap-1">
                  <button
                    type="button"
                    onClick={() => inspectHistoryEntry(entry)}
                    className="rounded bg-[#1E293B] px-1.5 py-0.5 text-[10px] text-slate-200 hover:bg-[#24324E]"
                  >
                    Inspect
                  </button>
                  <button
                    type="button"
                    onClick={() => setDiffBaselineId(entry.executionId)}
                    className="rounded border border-[#24324E] px-1.5 py-0.5 text-[10px] text-slate-300 hover:bg-[#1E293B]"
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
