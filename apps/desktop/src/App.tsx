import { useEffect, useMemo, useState } from "react";
import { AiAssistantDrawer } from "./components/AiAssistantDrawer";
import { CommandPalette } from "./components/CommandPalette";
import { EnvironmentVaultDrawer } from "./components/EnvironmentVaultDrawer";
import { RequestPane } from "./components/RequestPane";
import { ResponsePane } from "./components/ResponsePane";
import { Sidebar } from "./components/Sidebar";
import { ToolsDrawer } from "./components/ToolsDrawer";
import { useRadomeStore } from "./store/useRadomeStore";
import { useWorkspaceStore } from "./store/useWorkspaceStore";
import { applyTheme, nextTheme, preferredTheme, type Theme } from "./lib/theme";
import type { EnvironmentLayerName } from "./lib/types";

const DEFAULT_ENV_LAYERS: EnvironmentLayerName[] = ["base", "dev", "staging", "prod"];

export function App() {
  const { error, sendRequest, protocol } = useRadomeStore();
  const {
    workspace,
    environments,
    activeEnv,
    setActiveEnv,
    loadInitialWorkspace,
    setCommandPaletteOpen,
    setEnvDrawerOpen,
    setToolsDrawerOpen,
    setAiDrawerOpen,
  } = useWorkspaceStore();

  const [sidebarOpen, setSidebarOpen] = useState(true);
  const [theme, setTheme] = useState<Theme>(() => {
    const root = typeof document !== "undefined" ? document.documentElement : null;
    if (root?.classList.contains("light")) {
      return "light";
    }
    if (root?.classList.contains("dark")) {
      return "dark";
    }
    return preferredTheme();
  });

  useEffect(() => {
    applyTheme(theme);
  }, [theme]);

  const envOptions = useMemo(() => {
    const names = (
      environments.length > 0
        ? environments.map((environment) => environment.name)
        : DEFAULT_ENV_LAYERS
    ).filter((name) => name.trim().length > 0);
    const options: string[] = [];
    for (const name of names) {
      if (!options.includes(name)) {
        options.push(name);
      }
    }
    if (activeEnv && !options.includes(activeEnv)) {
      options.push(activeEnv);
    }
    if (options.length === 0) {
      options.push("dev");
    }
    return options;
  }, [environments, activeEnv]);

  useEffect(() => {
    void loadInitialWorkspace();
  }, [loadInitialWorkspace]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const mod = event.metaKey || event.ctrlKey;
      if (mod && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setCommandPaletteOpen(true);
      } else if (mod && event.key === "Enter" && protocol === "http") {
        event.preventDefault();
        void sendRequest();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [protocol, sendRequest, setCommandPaletteOpen]);

  return (
    <div className="flex h-screen w-screen flex-col overflow-hidden bg-zinc-950 text-zinc-100">
      <header className="flex flex-wrap items-center justify-between gap-3 border-b border-zinc-800 bg-zinc-900/80 px-4 py-2.5">
        <div className="flex min-w-0 items-center gap-2.5">
          <button
            type="button"
            aria-label="Toggle Sidebar"
            aria-pressed={sidebarOpen}
            onClick={() => setSidebarOpen((open) => !open)}
            className="rounded border border-zinc-800 px-2.5 py-1 text-xs text-zinc-300 hover:bg-zinc-800"
          >
            ☰
          </button>
          <div className="flex min-w-0 items-baseline gap-2">
            <span className="text-base font-semibold tracking-tight text-indigo-400">Radome</span>
            <span className="hidden rounded bg-zinc-800 px-1.5 py-0.5 font-mono text-[10px] text-zinc-400 sm:inline">
              local-first
            </span>
            {workspace.name && (
              <span
                className="hidden truncate text-xs text-zinc-500 md:inline"
                title={workspace.name}
              >
                {workspace.name}
              </span>
            )}
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-1.5 text-xs">
          <span className="hidden items-center gap-1 rounded border border-zinc-800 bg-zinc-950 px-2 py-1 text-[11px] text-zinc-400 sm:flex">
            <span>Active env</span>
            <span data-testid="header-active-env" className="font-mono text-indigo-300">
              {activeEnv}
            </span>
          </span>
          <label className="flex items-center gap-1 text-zinc-400">
            <span className="sr-only">Active Environment</span>
            <select
              aria-label="Active Environment"
              value={activeEnv}
              onChange={(e) => void setActiveEnv(e.target.value)}
              className="rounded border border-zinc-700 bg-zinc-950 px-2 py-1 font-mono text-xs text-zinc-100"
            >
              {envOptions.map((environment) => (
                <option key={environment} value={environment}>
                  env:{environment}
                </option>
              ))}
            </select>
          </label>

          <button
            type="button"
            onClick={() => setEnvDrawerOpen(true)}
            className="rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-zinc-200 hover:bg-zinc-800"
          >
            Vault & Env
          </button>

          <button
            type="button"
            onClick={() => setToolsDrawerOpen(true)}
            className="rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-zinc-200 hover:bg-zinc-800"
          >
            Tools
          </button>

          <button
            type="button"
            onClick={() => setAiDrawerOpen(true)}
            className="flex items-center gap-1.5 rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-zinc-200 hover:bg-zinc-800"
          >
            <span>AI</span>
            <span
              className={`rounded px-1 font-mono text-[10px] ${
                workspace.ai_policy === "disabled"
                  ? "bg-rose-950 text-rose-300"
                  : workspace.ai_policy === "local_only"
                    ? "bg-amber-950 text-amber-300"
                    : "bg-emerald-950 text-emerald-300"
              }`}
            >
              {workspace.ai_policy}
            </span>
          </button>

          <button
            type="button"
            data-testid="theme-toggle"
            aria-label={theme === "dark" ? "Switch to light theme" : "Switch to dark theme"}
            title={theme === "dark" ? "Switch to light theme" : "Switch to dark theme"}
            onClick={() => setTheme((current) => nextTheme(current))}
            className="rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-zinc-200 hover:bg-zinc-800"
          >
            {theme === "dark" ? "☀" : "☾"}
          </button>

          <button
            type="button"
            onClick={() => setCommandPaletteOpen(true)}
            className="rounded border border-zinc-800 bg-zinc-950 px-2 py-1 font-mono text-[11px] text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200"
            title="Command Palette (Ctrl/Cmd+K)"
          >
            ⌘K
          </button>
        </div>
      </header>

      {error && (
        <div
          role="alert"
          className="border-b border-red-900/60 bg-red-950/60 px-4 py-2 text-xs text-red-200"
        >
          {error}
        </div>
      )}

      <div className="flex min-h-0 flex-1 overflow-hidden">
        {sidebarOpen && <Sidebar />}
        <main className="grid min-h-0 min-w-0 flex-1 grid-cols-1 divide-y divide-zinc-800 lg:grid-cols-2 lg:divide-x lg:divide-y-0">
          <RequestPane />
          <ResponsePane />
        </main>
      </div>

      <CommandPalette />
      <EnvironmentVaultDrawer />
      <ToolsDrawer />
      <AiAssistantDrawer />
    </div>
  );
}
