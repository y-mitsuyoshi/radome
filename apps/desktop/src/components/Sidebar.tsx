import { useEffect, useMemo, useState } from "react";
import { flattenFolders } from "../lib/responseUtils";
import { pickWorkspaceDirectory } from "../lib/tauri";
import { useI18n } from "../lib/useI18n";
import { useRadomeStore } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type {
  CollectionFolderItem,
  CollectionNode,
  CollectionRequestItem,
  ProtocolKind,
} from "../lib/types";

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
      const hay =
        `${node.name} ${node.method} ${node.protocol} ${node.url} ${node.tags.join(" ")}`.toLowerCase();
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

function normalizeWorkspacePath(path: string): string {
  const trimmed = path.trim();
  const stripped = trimmed.replace(/[\\/]+$/, "");
  return stripped === "" ? trimmed : stripped;
}

function sameWorkspacePath(a: string, b: string): boolean {
  return normalizeWorkspacePath(a) === normalizeWorkspacePath(b);
}

interface ActiveMenuState {
  nodeId: string;
  kind: "folder" | "request";
  showMovePicker?: boolean;
}

export function Sidebar() {
  const {
    workspace,
    workspaces,
    workspaceListError,
    tree,
    sidebarFilter,
    setSidebarFilter,
    setRunnerDrawerOpen,
    setRunnerFolderPath,
    setWorkspaceManagerOpen,
    setFolderSettingsTarget,
    initWorkspace,
    openWorkspace,
    switchWorkspace,
    removeWorkspace,
    refreshWorkspaces,
    addCollectionRequest,
    saveRequestToWorkspace,
    createFolderInWorkspace,
    deleteRequestFromWorkspace,
    deleteFolderFromWorkspace,
    renameNodeInWorkspace,
    moveNodeInWorkspace,
    duplicateRequestInWorkspace,
  } = useWorkspaceStore();
  const {
    loadFromCollectionRequest,
    openNewTab,
    history,
    inspectHistoryEntry,
    setDiffBaselineId,
    setToastMessage,
  } = useRadomeStore();
  const { t } = useI18n();

  const [collapsedFolders, setCollapsedFolders] = useState<Set<string>>(() => new Set());
  const [wsModalMode, setWsModalMode] = useState<"closed" | "init" | "open">("closed");
  const [wsPathInput, setWsPathInput] = useState("");
  const [wsNameInput, setWsNameInput] = useState("");
  const [wsStatusMsg, setWsStatusMsg] = useState<string | null>(null);
  const [wsSwitcherOpen, setWsSwitcherOpen] = useState(false);
  const [wsBusy, setWsBusy] = useState(false);
  const [section, setSection] = useState<"collections" | "history">("collections");
  const [creatingFolderParent, setCreatingFolderParent] = useState<string | null>(null);
  const [newFolderName, setNewFolderName] = useState("");
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [activeMenu, setActiveMenu] = useState<ActiveMenuState | null>(null);
  const [draggingSourcePath, setDraggingSourcePath] = useState<string | null>(null);
  const [dropTargetPath, setDropTargetPath] = useState<string | null>(null);

  const filteredTree = useMemo(() => filterTree(tree, sidebarFilter), [tree, sidebarFilter]);
  const allFolderOptions = useMemo(() => flattenFolders(tree), [tree]);

  useEffect(() => {
    void refreshWorkspaces();
  }, [refreshWorkspaces]);

  useEffect(() => {
    if (!activeMenu) return;
    const closeMenu = () => setActiveMenu(null);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setActiveMenu(null);
    };
    window.addEventListener("click", closeMenu);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("click", closeMenu);
      window.removeEventListener("keydown", onKey);
    };
  }, [activeMenu]);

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
      name: t("sidebar.newRequestName"),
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

  const handleCreateRequestInFolder = async (folder: CollectionFolderItem) => {
    const folderRel = (folder.relativePath ?? folder.name).trim().replace(/^\/+|\/+$/g, "");
    const cleanPrefix = folderRel.startsWith("collections/")
      ? folderRel
      : folderRel === "collections"
        ? "collections"
        : `collections/${folderRel}`;
    const stamp = Date.now();
    const relPath = `${cleanPrefix}/new_request_${stamp}.req.yaml`;
    const reqName = t("sidebar.newRequestName");
    setCollapsedFolders((prev) => {
      const next = new Set(prev);
      next.delete(folder.id);
      return next;
    });
    try {
      const saved = await saveRequestToWorkspace(relPath, {
        name: reqName,
        protocol: "http",
        method: "GET",
        url: "{{ env.BASE_URL }}/v1/resource",
        headers: [["Accept", "application/json"]],
      });
      if (saved.kind === "request") {
        openNewTab({
          title: saved.name,
          relativePath: saved.relativePath ?? relPath,
          protocol: saved.protocol,
          method: saved.method,
          url: saved.url,
        });
        loadFromCollectionRequest(saved);
      }
    } catch {
      const fallback: CollectionRequestItem = {
        id: `req-new-${stamp}`,
        kind: "request",
        name: reqName,
        protocol: "http",
        method: "GET",
        url: "{{ env.BASE_URL }}/v1/resource",
        tags: ["draft"],
        headers: [["Accept", "application/json"]],
      };
      addCollectionRequest(fallback, folderRel);
      openNewTab({ title: fallback.name, method: fallback.method, url: fallback.url });
      loadFromCollectionRequest(fallback);
    }
  };

  const handleCreateFolder = async () => {
    if (!newFolderName.trim()) return;
    const parent = creatingFolderParent ?? "";
    await createFolderInWorkspace(newFolderName.trim(), parent);
    setNewFolderName("");
    setCreatingFolderParent(null);
  };

  const handleCommitRename = async (node: CollectionNode) => {
    const nextName = renameDraft.trim();
    setRenamingId(null);
    if (!nextName || nextName === node.name) return;
    try {
      await renameNodeInWorkspace(node.id, node.relativePath, nextName);
    } catch (err) {
      setToastMessage(err instanceof Error ? err.message : String(err));
    }
  };

  const handleMoveNode = async (sourcePath: string | undefined, targetFolderPath: string) => {
    if (!sourcePath) return;
    if (sourcePath === targetFolderPath) return;
    try {
      await moveNodeInWorkspace(sourcePath, targetFolderPath);
    } catch (err) {
      setToastMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setDraggingSourcePath(null);
      setDropTargetPath(null);
    }
  };

  const handleWorkspaceAction = async () => {
    const path = wsPathInput.trim();
    if (!path) return;
    setWsBusy(true);
    setWsStatusMsg(null);
    try {
      if (wsModalMode === "init") {
        await initWorkspace(path, wsNameInput.trim());
      } else if (wsModalMode === "open") {
        await openWorkspace(path);
      }
      setWsModalMode("closed");
      setWsSwitcherOpen(false);
      setWsPathInput("");
      setWsNameInput("");
      setWsStatusMsg(null);
    } catch (err) {
      setWsStatusMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setWsBusy(false);
    }
  };

  const handleToggleWsSwitcher = () => {
    const next = !wsSwitcherOpen;
    setWsSwitcherOpen(next);
    if (next) {
      setWsModalMode("closed");
      setWsStatusMsg(null);
      void refreshWorkspaces();
    }
  };

  const handleSwitchWorkspace = async (path: string) => {
    if (sameWorkspacePath(path, workspace.path ?? "")) return;
    setWsBusy(true);
    setWsStatusMsg(null);
    try {
      await switchWorkspace(path);
      setWsSwitcherOpen(false);
    } catch (err) {
      setWsStatusMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setWsBusy(false);
    }
  };

  const handleRemoveWorkspace = async (path: string) => {
    setWsBusy(true);
    setWsStatusMsg(null);
    try {
      await removeWorkspace(path);
    } catch (err) {
      setWsStatusMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setWsBusy(false);
    }
  };

  const handleBrowseWorkspace = async () => {
    const picked = await pickWorkspaceDirectory();
    if (picked) {
      setWsPathInput(picked);
    }
  };

  const renderNode = (node: CollectionNode, depth = 0) => {
    if (node.kind === "folder") {
      const isCollapsed = collapsedFolders.has(node.id);
      const folderRel = node.relativePath ?? node.name;
      const isRenaming = renamingId === node.id;
      const isDropOver = dropTargetPath === folderRel;
      const menuOpen = activeMenu?.nodeId === node.id;
      const creatingSubHere = creatingFolderParent === folderRel;

      return (
        <div key={node.id} className="relative">
          <div
            draggable={Boolean(node.relativePath)}
            onDragStart={(e) => {
              if (!node.relativePath) return;
              e.stopPropagation();
              e.dataTransfer.setData("text/plain", node.relativePath);
              e.dataTransfer.effectAllowed = "move";
              setDraggingSourcePath(node.relativePath);
            }}
            onDragEnd={() => {
              setDraggingSourcePath(null);
              setDropTargetPath(null);
            }}
            onDragOver={(e) => {
              e.preventDefault();
              e.stopPropagation();
              if (dropTargetPath !== folderRel) {
                setDropTargetPath(folderRel);
              }
            }}
            onDragLeave={(e) => {
              e.stopPropagation();
              if (dropTargetPath === folderRel) {
                setDropTargetPath(null);
              }
            }}
            onDrop={(e) => {
              e.preventDefault();
              e.stopPropagation();
              const src = e.dataTransfer.getData("text/plain") || draggingSourcePath || undefined;
              void handleMoveNode(src, folderRel);
            }}
            onContextMenu={(e) => {
              e.preventDefault();
              e.stopPropagation();
              setActiveMenu({ nodeId: node.id, kind: "folder" });
            }}
            data-testid={`folder-row-${node.id}`}
            className={`group flex w-full items-center gap-1 rounded px-1.5 py-1 text-left text-xs font-medium text-slate-200 transition-colors ${
              isDropOver
                ? "bg-[#141E33] ring-1 ring-[#22D3EE]"
                : "hover:bg-[#141E33]"
            }`}
          >
            {isRenaming ? (
              <input
                type="text"
                aria-label={t("sidebar.renameAria")}
                value={renameDraft}
                onChange={(e) => setRenameDraft(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") void handleCommitRename(node);
                  else if (e.key === "Escape") setRenamingId(null);
                }}
                onBlur={() => void handleCommitRename(node)}
                className="min-w-0 flex-1 rounded border border-[#22D3EE] bg-[#0B1120] px-1.5 py-0.5 text-xs text-slate-100"
              />
            ) : (
              <button
                type="button"
                onClick={() => toggleFolder(node.id)}
                className="flex min-w-0 flex-1 items-center gap-1.5 text-left"
              >
                <span className="w-3 shrink-0 text-[11px] text-slate-500">
                  {isCollapsed ? "▸" : "▾"}
                </span>
                <span className="truncate">{node.name}</span>
                <span className="ml-auto shrink-0 font-mono text-[11px] text-slate-500">
                  {node.children.length}
                </span>
              </button>
            )}

            {!isRenaming && (
              <div className="flex shrink-0 items-center gap-0.5">
                <button
                  type="button"
                  data-testid={`folder-add-request-${node.id}`}
                  aria-label={t("sidebar.addRequestInFolder", { name: node.name })}
                  title={t("sidebar.addRequestInFolder", { name: node.name })}
                  onClick={(e) => {
                    e.stopPropagation();
                    void handleCreateRequestInFolder(node);
                  }}
                  className="rounded px-1.5 py-0.5 font-mono text-xs text-slate-400 hover:bg-[#1F2B42] hover:text-[#22D3EE]"
                >
                  +
                </button>
                <button
                  type="button"
                  data-testid={`folder-menu-${node.id}`}
                  aria-label={t("sidebar.nodeMenuAria", { name: node.name })}
                  title={t("sidebar.nodeMenuAria", { name: node.name })}
                  onClick={(e) => {
                    e.stopPropagation();
                    setActiveMenu(menuOpen ? null : { nodeId: node.id, kind: "folder" });
                  }}
                  className="rounded px-1 py-0.5 text-xs text-slate-400 hover:bg-[#1F2B42] hover:text-slate-100"
                >
                  ⋯
                </button>
              </div>
            )}
          </div>

          {menuOpen && (
            <div
              role="menu"
              data-testid={`node-context-menu-${node.id}`}
              onClick={(e) => e.stopPropagation()}
              className="radome-surface-elevated absolute right-1 top-7 z-30 w-48 rounded border border-[#1F2B42] bg-[#141E33] py-1 text-xs shadow-lg"
            >
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setActiveMenu(null);
                  void handleCreateRequestInFolder(node);
                }}
                className="block w-full px-3 py-1.5 text-left text-slate-200 hover:bg-[#1F2B42]"
              >
                {t("sidebar.newRequestMenu")}
              </button>
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setActiveMenu(null);
                  setCollapsedFolders((prev) => {
                    const next = new Set(prev);
                    next.delete(node.id);
                    return next;
                  });
                  setCreatingFolderParent(folderRel);
                  setNewFolderName("");
                }}
                className="block w-full px-3 py-1.5 text-left text-slate-200 hover:bg-[#1F2B42]"
              >
                {t("sidebar.newSubfolderMenu")}
              </button>
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setActiveMenu(null);
                  setFolderSettingsTarget(node);
                }}
                className="block w-full px-3 py-1.5 text-left text-slate-200 hover:bg-[#1F2B42]"
              >
                {t("sidebar.folderSettings")}
              </button>
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setActiveMenu(null);
                  setRunnerFolderPath(folderRel);
                  setRunnerDrawerOpen(true);
                }}
                className="block w-full px-3 py-1.5 text-left text-slate-200 hover:bg-[#1F2B42]"
              >
                {t("sidebar.runFolderTitle", { name: node.name })}
              </button>
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setActiveMenu(null);
                  setRenamingId(node.id);
                  setRenameDraft(node.name);
                }}
                className="block w-full px-3 py-1.5 text-left text-slate-200 hover:bg-[#1F2B42]"
              >
                {t("sidebar.rename")}
              </button>
              <div className="my-1 border-t border-[#1F2B42]" />
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setActiveMenu(null);
                  void deleteFolderFromWorkspace(node.id, node.relativePath);
                }}
                className="block w-full px-3 py-1.5 text-left text-rose-300 hover:bg-rose-950/60"
              >
                {t("common.delete")}
              </button>
            </div>
          )}

          {!isCollapsed && (
            <div className="ml-2.5 space-y-0.5 border-l border-[#1F2B42] pl-2">
              {creatingSubHere && (
                <div className="my-1 flex items-center gap-1">
                  <input
                    type="text"
                    aria-label={t("sidebar.folderNameAria")}
                    value={newFolderName}
                    onChange={(e) => setNewFolderName(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") void handleCreateFolder();
                      if (e.key === "Escape") setCreatingFolderParent(null);
                    }}
                    placeholder={t("sidebar.folderNamePlaceholder")}
                    className="radome-input min-w-0 flex-1 rounded border border-[#22D3EE] bg-[#0B1120] px-2 py-0.5 text-xs"
                  />
                  <button
                    type="button"
                    onClick={() => void handleCreateFolder()}
                    className="shrink-0 rounded bg-[#22D3EE] px-2 py-0.5 text-[11px] font-semibold text-[#0B1120]"
                  >
                    {t("common.add")}
                  </button>
                </div>
              )}
              {node.children.map((child) => renderNode(child, depth + 1))}
            </div>
          )}
        </div>
      );
    }

    const badge = node.protocol === "http" ? node.method : node.protocol.toUpperCase();
    const isRenaming = renamingId === node.id;
    const menuOpen = activeMenu?.nodeId === node.id;

    return (
      <div
        key={node.id}
        draggable={Boolean(node.relativePath)}
        onDragStart={(e) => {
          if (!node.relativePath) return;
          e.stopPropagation();
          e.dataTransfer.setData("text/plain", node.relativePath);
          e.dataTransfer.effectAllowed = "move";
          setDraggingSourcePath(node.relativePath);
        }}
        onDragEnd={() => {
          setDraggingSourcePath(null);
          setDropTargetPath(null);
        }}
        onContextMenu={(e) => {
          e.preventDefault();
          e.stopPropagation();
          setActiveMenu({ nodeId: node.id, kind: "request" });
        }}
        data-testid={`request-row-${node.id}`}
        className="group relative flex w-full items-center gap-1 rounded px-1.5 py-1 text-xs text-slate-300 hover:bg-[#141E33] hover:text-white"
      >
        {isRenaming ? (
          <input
            type="text"
            aria-label={t("sidebar.renameAria")}
            value={renameDraft}
            onChange={(e) => setRenameDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void handleCommitRename(node);
              else if (e.key === "Escape") setRenamingId(null);
            }}
            onBlur={() => void handleCommitRename(node)}
            className="min-w-0 flex-1 rounded border border-[#22D3EE] bg-[#0B1120] px-1.5 py-0.5 text-xs text-slate-100"
          />
        ) : (
          <button
            type="button"
            onClick={() => handleSelectRequest(node)}
            className="flex min-w-0 flex-1 items-center gap-1.5 text-left"
          >
            <span
              className={`w-10 shrink-0 font-mono text-[11px] font-semibold ${protocolBadgeClass(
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
          <button
            type="button"
            data-testid={`request-menu-${node.id}`}
            aria-label={t("sidebar.nodeMenuAria", { name: node.name })}
            title={t("sidebar.nodeMenuAria", { name: node.name })}
            onClick={(e) => {
              e.stopPropagation();
              setActiveMenu(menuOpen ? null : { nodeId: node.id, kind: "request" });
            }}
            className="shrink-0 rounded px-1 py-0.5 text-xs text-slate-400 opacity-0 hover:bg-[#1F2B42] hover:text-slate-100 group-hover:opacity-100 focus:opacity-100"
          >
            ⋯
          </button>
        )}

        {menuOpen && (
          <div
            role="menu"
            data-testid={`node-context-menu-${node.id}`}
            onClick={(e) => e.stopPropagation()}
            className="radome-surface-elevated absolute right-1 top-7 z-30 w-48 rounded border border-[#1F2B42] bg-[#141E33] py-1 text-xs shadow-lg"
          >
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                setActiveMenu(null);
                handleOpenInTab(node);
              }}
              className="block w-full px-3 py-1.5 text-left text-slate-200 hover:bg-[#1F2B42]"
            >
              {t("sidebar.openInTab")}
            </button>
            {node.relativePath && (
              <>
                <button
                  type="button"
                  role="menuitem"
                  onClick={() =>
                    setActiveMenu({
                      nodeId: node.id,
                      kind: "request",
                      showMovePicker: !activeMenu?.showMovePicker,
                    })
                  }
                  className="block w-full px-3 py-1.5 text-left text-slate-200 hover:bg-[#1F2B42]"
                >
                  {t("sidebar.moveToFolder")}
                </button>
                {activeMenu?.showMovePicker && (
                  <div className="mx-2 mb-1 max-h-32 space-y-0.5 overflow-auto rounded border border-[#1F2B42] bg-[#0B1120] p-1">
                    <button
                      type="button"
                      onClick={() => {
                        setActiveMenu(null);
                        void handleMoveNode(node.relativePath, "");
                      }}
                      className="block w-full truncate rounded px-2 py-1 text-left text-[12px] text-slate-300 hover:bg-[#141E33]"
                    >
                      {t("sidebar.moveToRoot")}
                    </button>
                    {allFolderOptions.map((opt) => (
                      <button
                        key={opt.id}
                        type="button"
                        onClick={() => {
                          setActiveMenu(null);
                          void handleMoveNode(node.relativePath, opt.relativePath);
                        }}
                        className="block w-full truncate rounded px-2 py-1 text-left text-[12px] text-slate-300 hover:bg-[#141E33]"
                      >
                        {opt.label}
                      </button>
                    ))}
                  </div>
                )}
              </>
            )}
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                setActiveMenu(null);
                setRenamingId(node.id);
                setRenameDraft(node.name);
              }}
              className="block w-full px-3 py-1.5 text-left text-slate-200 hover:bg-[#1F2B42]"
            >
              {t("sidebar.rename")}
            </button>
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                setActiveMenu(null);
                void duplicateRequestInWorkspace(node).then((dup) => handleOpenInTab(dup));
              }}
              className="block w-full px-3 py-1.5 text-left text-slate-200 hover:bg-[#1F2B42]"
            >
              {t("sidebar.duplicate")}
            </button>
            <div className="my-1 border-t border-[#1F2B42]" />
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                setActiveMenu(null);
                void deleteRequestFromWorkspace(node.id, node.relativePath);
              }}
              className="block w-full px-3 py-1.5 text-left text-rose-300 hover:bg-rose-950/60"
            >
              {t("common.delete")}
            </button>
          </div>
        )}
      </div>
    );
  };

  return (
    <aside
      aria-label={t("sidebar.aria")}
      className="radome-surface-panel flex h-full w-64 shrink-0 flex-col border-r border-[#1F2B42] bg-[#0F1626]"
    >
      <div className="border-b border-[#1F2B42] p-2.5">
        <div className="flex items-start justify-between gap-1">
          <div className="min-w-0 flex-1">
            <div
              className="truncate text-xs font-semibold text-slate-100"
              title={workspace.path}
            >
              {workspace.name}
            </div>
            <div
              className="truncate font-mono text-[12px] text-slate-500"
              title={workspace.path}
            >
              {workspace.path}
            </div>
          </div>
          <button
            type="button"
            data-testid="workspace-switcher-toggle"
            aria-expanded={wsSwitcherOpen}
            aria-controls="workspace-switcher-panel"
            onClick={handleToggleWsSwitcher}
            title={t("sidebar.workspacesTitle")}
            className="shrink-0 whitespace-nowrap rounded border border-[#1F2B42] px-1.5 py-0.5 text-[12px] text-slate-300 hover:bg-[#141E33]"
          >
            {t("sidebar.workspaces")} ▾
          </button>
        </div>

        {wsSwitcherOpen && (
          <div
            id="workspace-switcher-panel"
            data-testid="workspace-switcher-panel"
            aria-busy={wsBusy}
            aria-label={t("sidebar.workspacesTitle")}
            className="mt-2 space-y-1 rounded border border-[#1F2B42] bg-[#141E33] p-1.5 text-xs"
          >
            <div className="px-1 text-[12px] font-semibold uppercase tracking-wide text-slate-400">
              {t("sidebar.workspacesTitle")}
            </div>
            {workspaces.length === 0 ? (
              <div className="px-1 py-2 text-[13px] text-slate-500">
                {t("sidebar.workspaceEmpty")}
              </div>
            ) : (
              <div className="max-h-48 space-y-0.5 overflow-auto">
                {workspaces.map((entry, idx) => {
                  const active = sameWorkspacePath(entry.path, workspace.path ?? "");
                  return (
                    <div
                      key={entry.path}
                      className="flex items-center gap-1 rounded hover:bg-[#1F2B42]/60"
                    >
                      <button
                        type="button"
                        disabled={active || wsBusy}
                        aria-current={active ? "page" : undefined}
                        data-testid={`workspace-item-${idx}`}
                        onClick={() => void handleSwitchWorkspace(entry.path)}
                        className="flex min-w-0 flex-1 flex-col items-start rounded px-1.5 py-1 text-left text-[13px] text-slate-200 disabled:cursor-default disabled:opacity-90"
                      >
                        <span className="flex min-w-0 max-w-full items-center gap-1">
                          <span className="truncate font-medium">{entry.name}</span>
                          {active && (
                            <span className="shrink-0 rounded bg-emerald-950/70 px-1 text-[11px] font-semibold text-emerald-300">
                              {t("sidebar.workspaceActive")}
                            </span>
                          )}
                          {!entry.available && (
                            <span className="shrink-0 rounded bg-amber-950/70 px-1 text-[11px] font-semibold text-amber-300">
                              {t("sidebar.workspaceUnavailable")}
                            </span>
                          )}
                        </span>
                        <span className="w-full truncate font-mono text-[12px] text-slate-500">
                          {entry.path}
                        </span>
                      </button>
                      <button
                        type="button"
                        aria-label={t("sidebar.workspaceRemove")}
                        title={t("sidebar.workspaceRemove")}
                        data-testid={`workspace-remove-${idx}`}
                        disabled={active || wsBusy}
                        onClick={(e) => {
                          e.stopPropagation();
                          void handleRemoveWorkspace(entry.path);
                        }}
                        className="shrink-0 rounded px-1.5 py-0.5 text-[13px] text-slate-400 hover:bg-rose-950/60 hover:text-rose-300 disabled:cursor-default disabled:opacity-40"
                      >
                        ×
                      </button>
                    </div>
                  );
                })}
              </div>
            )}
            {(wsStatusMsg ?? workspaceListError) && (
              <div role="alert" className="px-1 text-[13px] text-rose-300">
                {wsStatusMsg ?? workspaceListError}
              </div>
            )}
            <div className="flex flex-col gap-1 border-t border-[#1F2B42] pt-1.5">
              <button
                type="button"
                data-testid="workspace-manage-btn"
                onClick={() => {
                  setWsSwitcherOpen(false);
                  setWorkspaceManagerOpen(true);
                }}
                className="w-full whitespace-nowrap rounded border border-[#1F2B42] bg-[#0B1120] px-1.5 py-0.5 text-[12px] text-[#22D3EE] hover:bg-[#1F2B42]"
              >
                {t("sidebar.workspaceManage")}
              </button>
              <button
                type="button"
                data-testid="workspace-open"
                onClick={() => {
                  setWsModalMode("open");
                  setWsPathInput("");
                  setWsNameInput("");
                  setWsSwitcherOpen(false);
                  setWsStatusMsg(null);
                }}
                className="w-full whitespace-nowrap rounded border border-[#1F2B42] px-1.5 py-0.5 text-[12px] text-slate-300 hover:bg-[#1F2B42]"
              >
                {t("sidebar.workspaceOpenPath")}
              </button>
              <button
                type="button"
                data-testid="workspace-new"
                onClick={() => {
                  setWsModalMode("init");
                  setWsPathInput("");
                  setWsNameInput("");
                  setWsSwitcherOpen(false);
                  setWsStatusMsg(null);
                }}
                className="w-full whitespace-nowrap rounded border border-[#1F2B42] px-1.5 py-0.5 text-[12px] text-slate-300 hover:bg-[#1F2B42]"
              >
                {t("sidebar.workspaceNew")}
              </button>
            </div>
          </div>
        )}

        {wsModalMode !== "closed" && (
          <div className="mt-2 space-y-1.5 rounded border border-[#1F2B42] bg-[#141E33] p-2 text-xs">
            <div className="font-medium text-slate-200">
              {wsModalMode === "init" ? t("sidebar.initHeading") : t("sidebar.openHeading")}
            </div>
            <div className="flex items-center gap-1">
              <input
                type="text"
                aria-label={t("sidebar.workspacePath")}
                value={wsPathInput}
                onChange={(e) => setWsPathInput(e.target.value)}
                placeholder="/path/to/workspace"
                className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono text-[13px] text-slate-100 placeholder:text-slate-500"
              />
              <button
                type="button"
                data-testid="workspace-browse"
                onClick={() => void handleBrowseWorkspace()}
                className="shrink-0 whitespace-nowrap rounded border border-[#1F2B42] px-2 py-1 text-[12px] text-slate-300 hover:bg-[#1F2B42]"
              >
                {t("sidebar.browse")}
              </button>
            </div>
            {wsModalMode === "init" && (
              <div data-testid="workspace-init-hint" className="text-[11px] text-slate-400">
                {t("sidebar.workspaceInitHint")}
              </div>
            )}
            {wsModalMode === "init" && (
              <input
                type="text"
                aria-label={t("sidebar.workspaceName")}
                value={wsNameInput}
                onChange={(e) => setWsNameInput(e.target.value)}
                placeholder={t("sidebar.workspaceNamePlaceholder")}
                className="radome-input w-full rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 text-[13px] text-slate-100 placeholder:text-slate-500"
              />
            )}
            {wsStatusMsg && (
              <div role="alert" className="text-[13px] text-rose-300">
                {wsStatusMsg}
              </div>
            )}
            <div className="flex justify-end gap-1">
              <button
                type="button"
                data-testid="workspace-cancel"
                onClick={() => {
                  setWsModalMode("closed");
                  setWsStatusMsg(null);
                }}
                className="rounded px-2 py-0.5 text-[13px] text-slate-400 hover:text-slate-200"
              >
                {t("common.cancel")}
              </button>
              <button
                type="button"
                data-testid="workspace-submit"
                disabled={!wsPathInput.trim() || wsBusy}
                onClick={() => void handleWorkspaceAction()}
                className="rounded bg-[#22D3EE] px-2 py-0.5 text-[13px] font-semibold text-[#0B1120] hover:bg-cyan-300 disabled:opacity-50"
              >
                {wsModalMode === "init" ? t("sidebar.initialize") : t("common.open")}
              </button>
            </div>
          </div>
        )}

        <div className="mt-2">
          <input
            type="text"
            aria-label={t("sidebar.filterAria")}
            value={sidebarFilter}
            onChange={(e) => setSidebarFilter(e.target.value)}
            placeholder={t("sidebar.filterPlaceholder")}
            className="radome-input w-full rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 text-xs text-slate-100 placeholder:text-slate-500 focus:border-[#22D3EE] focus:outline-none"
          />
        </div>
      </div>

      <div className="flex border-b border-[#1F2B42] text-[13px]">
        <button
          type="button"
          aria-pressed={section === "collections"}
          onClick={() => setSection("collections")}
          className={`flex-1 whitespace-nowrap py-1.5 font-medium ${
            section === "collections"
              ? "border-b-2 border-[#22D3EE] text-slate-100"
              : "text-slate-400 hover:text-slate-200"
          }`}
        >
          {t("sidebar.collections")}
        </button>
        <button
          type="button"
          aria-pressed={section === "history"}
          onClick={() => setSection("history")}
          className={`flex-1 whitespace-nowrap py-1.5 font-medium ${
            section === "history"
              ? "border-b-2 border-[#22D3EE] text-slate-100"
              : "text-slate-400 hover:text-slate-200"
          }`}
        >
          {t("sidebar.history", { count: history.length })}
        </button>
      </div>

      <div className="min-h-0 flex-1 overflow-auto p-1.5">
        {section === "collections" ? (
          <div className="space-y-1">
            <div className="mb-1 flex items-center gap-1">
              <button
                type="button"
                onClick={handleCreateQuickRequest}
                className="flex-1 whitespace-nowrap rounded border border-dashed border-[#1F2B42] px-2 py-1 text-left text-[13px] text-slate-300 hover:border-[#22D3EE]/60 hover:bg-[#141E33] hover:text-slate-100"
              >
                {t("sidebar.newRequest")}
              </button>
              <button
                type="button"
                onClick={() =>
                  setCreatingFolderParent((curr) => (curr === "" ? null : ""))
                }
                className="whitespace-nowrap rounded border border-dashed border-[#1F2B42] px-2 py-1 text-[13px] text-slate-400 hover:border-[#22D3EE]/60 hover:bg-[#141E33] hover:text-slate-200"
                title={t("sidebar.createFolderTitle")}
              >
                {t("sidebar.newFolder")}
              </button>
            </div>

            {creatingFolderParent === "" && (
              <div className="mb-1 flex items-center gap-1">
                <input
                  type="text"
                  aria-label={t("sidebar.folderNameAria")}
                  value={newFolderName}
                  onChange={(e) => setNewFolderName(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") void handleCreateFolder();
                    if (e.key === "Escape") setCreatingFolderParent(null);
                  }}
                  placeholder={t("sidebar.folderNamePlaceholder")}
                  className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 text-[13px]"
                />
                <button
                  type="button"
                  onClick={() => void handleCreateFolder()}
                  className="shrink-0 whitespace-nowrap rounded bg-[#22D3EE] px-2 py-1 text-[12px] font-semibold text-[#0B1120]"
                >
                  {t("common.add")}
                </button>
              </div>
            )}

            {filteredTree.length === 0 ? (
              <div className="px-2 py-4 text-center text-xs text-slate-500">
                {t("sidebar.noRequests")}
              </div>
            ) : (
              filteredTree.map((node) => renderNode(node))
            )}

            {/* Root drag-and-drop dropzone */}
            <div
              data-testid="sidebar-root-dropzone"
              onDragOver={(e) => {
                e.preventDefault();
                if (dropTargetPath !== "__root__") setDropTargetPath("__root__");
              }}
              onDragLeave={() => {
                if (dropTargetPath === "__root__") setDropTargetPath(null);
              }}
              onDrop={(e) => {
                e.preventDefault();
                const src = e.dataTransfer.getData("text/plain") || draggingSourcePath || undefined;
                void handleMoveNode(src, "");
              }}
              className={`mt-2 rounded border border-dashed px-2 py-1.5 text-center text-[11px] transition-colors ${
                dropTargetPath === "__root__"
                  ? "border-[#22D3EE] bg-[#141E33] text-[#22D3EE]"
                  : draggingSourcePath
                    ? "border-[#1F2B42] text-slate-400"
                    : "border-transparent text-transparent"
              }`}
            >
              {t("sidebar.rootDropHint")}
            </div>
          </div>
        ) : history.length === 0 ? (
          <div className="px-2 py-4 text-center text-xs text-slate-500">
            {t("sidebar.noHistory")}
          </div>
        ) : (
          <div className="space-y-1">
            {history.map((entry) => (
              <div
                key={entry.executionId}
                className="rounded border border-[#1F2B42] bg-[#141E33]/50 p-1.5 text-[13px] hover:border-[#22D3EE]/40"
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
                    className="whitespace-nowrap rounded bg-[#1F2B42] px-1.5 py-0.5 text-[12px] text-slate-200 hover:bg-[#293855]"
                  >
                    {t("sidebar.inspect")}
                  </button>
                  <button
                    type="button"
                    onClick={() => setDiffBaselineId(entry.executionId)}
                    className="whitespace-nowrap rounded border border-[#1F2B42] px-1.5 py-0.5 text-[12px] text-slate-300 hover:bg-[#1F2B42]"
                  >
                    {t("sidebar.setDiffBase")}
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
