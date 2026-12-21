import { useEffect, useMemo, useState } from "react";
import { useI18n } from "../lib/useI18n";

interface JsonTreeViewerProps {
  jsonText: string;
  onSelectJsonPath?: (path: string) => void;
}

const MAX_TREE_DEPTH = 32;
const MAX_EXPANDABLE_PATHS = 2000;
const MAX_CHILDREN_PER_NODE = 200;

function childPath(parentPath: string, key: string | number): string {
  if (typeof key === "number") {
    return `${parentPath}[${key}]`;
  }
  if (/^[A-Za-z_$][A-Za-z0-9_$]*$/.test(key)) {
    return `${parentPath}.${key}`;
  }
  return `${parentPath}[${JSON.stringify(key)}]`;
}

function collectExpandablePaths(
  value: unknown,
  path = "$",
  depth = 0,
  out = new Set<string>(),
): Set<string> {
  if (depth >= MAX_TREE_DEPTH || out.size >= MAX_EXPANDABLE_PATHS) {
    return out;
  }
  if (value !== null && typeof value === "object") {
    out.add(path);
    if (Array.isArray(value)) {
      const limit = Math.min(value.length, MAX_CHILDREN_PER_NODE);
      for (let idx = 0; idx < limit; idx += 1) {
        if (out.size >= MAX_EXPANDABLE_PATHS) break;
        collectExpandablePaths(value[idx], childPath(path, idx), depth + 1, out);
      }
    } else {
      const entries = Object.entries(value as Record<string, unknown>);
      const limit = Math.min(entries.length, MAX_CHILDREN_PER_NODE);
      for (let i = 0; i < limit; i += 1) {
        if (out.size >= MAX_EXPANDABLE_PATHS) break;
        const entry = entries[i];
        if (entry) {
          collectExpandablePaths(entry[1], childPath(path, entry[0]), depth + 1, out);
        }
      }
    }
  }
  return out;
}

function collectInitialExpanded(
  value: unknown,
  depth = 0,
  path = "$",
  out = new Set<string>(),
): Set<string> {
  if (depth > 2 || depth >= MAX_TREE_DEPTH || out.size >= MAX_EXPANDABLE_PATHS) return out;
  if (value !== null && typeof value === "object") {
    out.add(path);
    if (Array.isArray(value)) {
      const limit = Math.min(value.length, 50);
      for (let idx = 0; idx < limit; idx += 1) {
        if (out.size >= MAX_EXPANDABLE_PATHS) break;
        collectInitialExpanded(value[idx], depth + 1, childPath(path, idx), out);
      }
    } else {
      const entries = Object.entries(value as Record<string, unknown>);
      const limit = Math.min(entries.length, 50);
      for (let i = 0; i < limit; i += 1) {
        if (out.size >= MAX_EXPANDABLE_PATHS) break;
        const entry = entries[i];
        if (entry) {
          collectInitialExpanded(entry[1], depth + 1, childPath(path, entry[0]), out);
        }
      }
    }
  }
  return out;
}

export function JsonTreeViewer({ jsonText, onSelectJsonPath }: JsonTreeViewerProps) {
  const { t } = useI18n();

  const parsed = useMemo(() => {
    try {
      return { ok: true as const, value: JSON.parse(jsonText) as unknown };
    } catch {
      return { ok: false as const, value: null };
    }
  }, [jsonText]);

  const [expanded, setExpanded] = useState<Set<string>>(() =>
    parsed.ok ? collectInitialExpanded(parsed.value) : new Set(["$"]),
  );
  const [copiedPath, setCopiedPath] = useState<string | null>(null);

  useEffect(() => {
    setExpanded(parsed.ok ? collectInitialExpanded(parsed.value) : new Set(["$"]));
    setCopiedPath(null);
  }, [parsed]);

  const togglePath = (path: string) => {
    setExpanded((prev) => {
      const next = new Set(prev);
      if (next.has(path)) {
        next.delete(path);
      } else {
        next.add(path);
      }
      return next;
    });
  };

  const handleCopyPath = async (path: string) => {
    try {
      await navigator.clipboard?.writeText(path);
    } catch {
      // Clipboard may be unavailable in headless jsdom.
    }
    setCopiedPath(path);
    onSelectJsonPath?.(path);
    setTimeout(() => {
      setCopiedPath((curr) => (curr === path ? null : curr));
    }, 1500);
  };

  if (!parsed.ok) {
    return (
      <div
        data-testid="json-tree-invalid"
        className="flex h-full items-center justify-center rounded border border-[#1F2B42] bg-[#0F1626] p-4 text-xs text-slate-400"
      >
        {t("res.tree.invalidJson")}
      </div>
    );
  }

  const renderNode = (
    value: unknown,
    path: string,
    label: string | null,
    depth: number,
  ): React.ReactNode => {
    const isArray = Array.isArray(value);
    const isObject = value !== null && typeof value === "object" && !isArray;
    const isExpandable = isArray || isObject;

    if (isExpandable && depth >= MAX_TREE_DEPTH) {
      return (
        <div
          key={path}
          data-testid="json-tree-depth-capped"
          className="flex items-center gap-1.5 border-l border-[#1F2B42] px-1 py-0.5 pl-3 text-slate-500"
        >
          {label !== null && <span className="text-[#22D3EE]">{label}:</span>}
          <span>{isArray ? "[…]" : "{…}"}</span>
        </div>
      );
    }

    if (isExpandable) {
      const isOpen = expanded.has(path);
      const entries: Array<[string | number, unknown]> = isArray
        ? (value as unknown[]).map((v, i) => [i, v])
        : Object.entries(value as Record<string, unknown>);
      const summary = isArray ? `[${entries.length}]` : `{${entries.length}}`;
      const visibleEntries = entries.slice(0, MAX_CHILDREN_PER_NODE);
      const hiddenCount = entries.length - visibleEntries.length;

      return (
        <div key={path} className={depth > 0 ? "border-l border-[#1F2B42] pl-3" : ""}>
          <div className="group relative flex items-center gap-1.5 rounded px-1 py-0.5 hover:bg-[#141E33]">
            <button
              type="button"
              onClick={() => togglePath(path)}
              aria-expanded={isOpen}
              className="flex shrink-0 items-center gap-1 whitespace-nowrap text-left"
            >
              <span className="w-3 shrink-0 text-center text-slate-500">{isOpen ? "▾" : "▸"}</span>
              {label !== null && <span className="text-[#22D3EE]">{label}:</span>}
              <span className="text-slate-400">{summary}</span>
            </button>
            <button
              type="button"
              title={t("res.tree.copyPath")}
              data-testid={`copy-jsonpath-${path}`}
              onClick={() => void handleCopyPath(path)}
              className="ml-2 hidden shrink-0 rounded border border-[#1F2B42] bg-[#0B1120] px-1.5 py-0.2 text-[11px] text-slate-400 hover:border-[#22D3EE] hover:text-[#22D3EE] group-hover:inline-block focus:inline-block"
            >
              {path}
            </button>
          </div>
          {isOpen && (
            <div className="ml-2">
              {visibleEntries.map(([k, v]) =>
                renderNode(v, childPath(path, k), typeof k === "number" ? `[${k}]` : k, depth + 1),
              )}
              {hiddenCount > 0 && (
                <div
                  data-testid="json-tree-truncated"
                  className="border-l border-[#1F2B42] py-0.5 pl-4 text-[11px] text-slate-500"
                >
                  … +{hiddenCount.toLocaleString()}
                </div>
              )}
            </div>
          )}
        </div>
      );
    }

    let valClass = "text-slate-200";
    let formatted = String(value);
    if (typeof value === "string") {
      valClass = "text-emerald-300";
      formatted = JSON.stringify(value);
    } else if (typeof value === "number") {
      valClass = "text-amber-300";
    } else if (typeof value === "boolean") {
      valClass = "text-sky-400";
    } else if (value === null) {
      valClass = "text-slate-500";
      formatted = "null";
    }

    return (
      <div
        key={path}
        className={`group flex items-center gap-1.5 whitespace-nowrap rounded px-1 py-0.5 hover:bg-[#141E33] ${
          depth > 0 ? "border-l border-[#1F2B42] pl-3" : ""
        }`}
      >
        <span className="w-3 shrink-0" />
        {label !== null && <span className="shrink-0 text-[#22D3EE]">{label}:</span>}
        <span className={`shrink-0 ${valClass}`}>{formatted}</span>
        <button
          type="button"
          title={t("res.tree.copyPath")}
          data-testid={`copy-jsonpath-${path}`}
          onClick={() => void handleCopyPath(path)}
          className="ml-2 hidden shrink-0 rounded border border-[#1F2B42] bg-[#0B1120] px-1.5 py-0.2 text-[11px] text-slate-400 hover:border-[#22D3EE] hover:text-[#22D3EE] group-hover:inline-block focus:inline-block"
        >
          {path}
        </button>
      </div>
    );
  };

  return (
    <div
      data-testid="json-tree-viewer"
      className="flex h-full flex-col overflow-hidden rounded border border-[#1F2B42] bg-[#0F1626] font-mono text-xs"
    >
      <div className="flex items-center justify-between gap-2 border-b border-[#1F2B42] px-2.5 py-1 text-[12px]">
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={() => setExpanded(collectExpandablePaths(parsed.value))}
            className="rounded border border-[#1F2B42] bg-[#141E33] px-2 py-0.5 text-slate-300 hover:text-white"
          >
            {t("res.tree.expandAll")}
          </button>
          <button
            type="button"
            onClick={() => setExpanded(new Set(["$"]))}
            className="rounded border border-[#1F2B42] bg-[#141E33] px-2 py-0.5 text-slate-300 hover:text-white"
          >
            {t("res.tree.collapseAll")}
          </button>
        </div>
        {copiedPath && (
          <span data-testid="jsonpath-copied-badge" className="text-[#22D3EE]">
            {t("res.tree.copiedPath", { path: copiedPath })}
          </span>
        )}
      </div>
      <div className="min-h-0 flex-1 overflow-auto p-2">
        <div className="min-w-max">{renderNode(parsed.value, "$", null, 0)}</div>
      </div>
    </div>
  );
}
