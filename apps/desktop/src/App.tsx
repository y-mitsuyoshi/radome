import { useCallback, useEffect, useState } from "react";
import { AiAssistantDrawer } from "./components/AiAssistantDrawer";
import { CollectionRunnerDrawer } from "./components/CollectionRunnerDrawer";
import { CommandPalette } from "./components/CommandPalette";
import { EnvironmentVaultDrawer } from "./components/EnvironmentVaultDrawer";
import { MigrationWizardModal } from "./components/MigrationWizardModal";
import { ProductionConfirmModal } from "./components/ProductionConfirmModal";
import { RequestPane } from "./components/RequestPane";
import { ResponsePane } from "./components/ResponsePane";
import { Sidebar } from "./components/Sidebar";
import { SplashScreen } from "./components/SplashScreen";
import { ToolsDrawer } from "./components/ToolsDrawer";
import { isProductionEnvName } from "./lib/responseUtils";
import { useRadomeStore } from "./store/useRadomeStore";
import { useWorkspaceStore } from "./store/useWorkspaceStore";

function envSelectTone(envName: string, isProd: boolean): string {
  const lower = envName.toLowerCase();
  if (isProd || isProductionEnvName(envName)) {
    return "border-rose-500/80 bg-rose-950/70 text-rose-200";
  }
  if (lower === "staging" || lower.includes("stage")) {
    return "border-amber-500/70 bg-amber-950/60 text-amber-200";
  }
  if (lower === "sandbox" || lower === "dev") {
    return "border-emerald-500/60 bg-emerald-950/60 text-emerald-200";
  }
  return "border-[#24324E] bg-[#0B1120] text-slate-200";
}

export function App() {
  const {
    error,
    sendRequest,
    protocol,
    tabs,
    activeTabId,
    activeRequestTitle,
    activeRelativePath,
    activeTabDirty,
    method,
    url,
    headers,
    body,
    openNewTab,
    switchTab,
    closeTab,
    markActiveTabClean,
    setToastMessage,
  } = useRadomeStore();

  const {
    workspace,
    workspaceReady,
    startupStatus,
    theme,
    toggleTheme,
    activeEnv,
    environments,
    vaultStatus,
    teamPolicy,
    setActiveEnv,
    isActiveEnvProduction,
    loadInitialWorkspace,
    saveRequestToWorkspace,
    setCommandPaletteOpen,
    setEnvDrawerOpen,
    setToolsDrawerOpen,
    setAiDrawerOpen,
    setMigrationModalOpen,
    setRunnerDrawerOpen,
  } = useWorkspaceStore();

  const [sidebarOpen, setSidebarOpen] = useState(true);
  const isProd = isActiveEnvProduction();
  const safeFallbackEnv =
    environments.find((e) => e.name === "sandbox")?.name ??
    environments.find((e) => e.name === "dev")?.name ??
    environments.find((e) => e.name === "base")?.name ??
    environments.find((e) => !e.isProduction)?.name ??
    "base";

  useEffect(() => {
    void loadInitialWorkspace();
  }, [loadInitialWorkspace]);

  useEffect(() => {
    const html = document.documentElement;
    if (theme === "light") {
      html.classList.add("radome-light");
      html.classList.remove("dark");
    } else {
      html.classList.remove("radome-light");
      html.classList.add("dark");
    }
  }, [theme]);

  const handleSaveActiveRequest = useCallback(async () => {
    const slug = (activeRequestTitle || "request")
      .toLowerCase()
      .replace(/[^a-z0-9_-]+/g, "_")
      .replace(/^_+|_+$/g, "");
    const relPath = activeRelativePath || `collections/${slug || "untitled"}.req.yaml`;
    try {
      await saveRequestToWorkspace(relPath, {
        name: activeRequestTitle || "Untitled Request",
        protocol,
        method,
        url,
        headers: headers
          .filter((h) => h.enabled && h.name.trim())
          .map((h) => [h.name.trim(), h.value]),
        body: ["GET", "HEAD"].includes(method.trim().toUpperCase()) ? null : body,
      });
      markActiveTabClean(relPath, activeRequestTitle);
      setToastMessage(`Saved ${relPath}`);
    } catch (err) {
      setToastMessage(err instanceof Error ? err.message : String(err));
    }
  }, [
    activeRequestTitle,
    activeRelativePath,
    protocol,
    method,
    url,
    headers,
    body,
    saveRequestToWorkspace,
    markActiveTabClean,
    setToastMessage,
  ]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const mod = event.metaKey || event.ctrlKey;
      if (mod && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setCommandPaletteOpen(true);
      } else if (mod && event.key.toLowerCase() === "s") {
        event.preventDefault();
        void handleSaveActiveRequest();
      } else if (mod && event.key === "Enter" && protocol === "http") {
        event.preventDefault();
        void sendRequest();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [protocol, sendRequest, setCommandPaletteOpen, handleSaveActiveRequest]);

  const vaultUnlocked = vaultStatus ? vaultStatus.unlocked : true;

  return (
    <div className="radome-app-shell flex h-screen w-screen flex-col overflow-hidden bg-[#0B1120] text-slate-100">
      <SplashScreen ready={workspaceReady} statusText={startupStatus} />

      {/* Top Brand Header Bar */}
      <header className="radome-surface-panel flex flex-wrap items-center justify-between gap-2 border-b border-[#24324E] bg-[#0F172A] px-3 py-2">
        <div className="flex items-center gap-2">
          <button
            type="button"
            aria-label="Toggle Sidebar"
            aria-pressed={sidebarOpen}
            onClick={() => setSidebarOpen((open) => !open)}
            className="rounded border border-[#24324E] px-2 py-1 text-xs text-slate-300 hover:bg-[#131D33]"
          >
            ☰
          </button>
          <img
            src="/radome-icon.png"
            alt="Radome"
            width={24}
            height={24}
            className="h-6 w-6 rounded-md border border-[#24324E]"
          />
          <span className="bg-gradient-to-r from-[#22D3EE] to-[#6366F1] bg-clip-text font-bold tracking-tight text-transparent">
            Radome
          </span>
          <span className="hidden rounded border border-[#24324E] bg-[#131D33] px-1.5 py-0.5 font-mono text-[10px] text-cyan-300/90 sm:inline">
            local-first
          </span>
        </div>

        <div className="flex flex-wrap items-center gap-1.5 text-xs">
          <label className="flex items-center gap-1 text-slate-400">
            <span className="sr-only">Active Environment</span>
            <select
              aria-label="Active Environment"
              value={activeEnv}
              onChange={(e) => setActiveEnv(e.target.value)}
              className={`rounded border px-2 py-1 font-mono text-xs font-medium transition-colors ${envSelectTone(
                activeEnv,
                isProd,
              )}`}
            >
              {environments.map((env) => (
                <option key={env.name} value={env.name}>
                  env:{env.name}
                  {env.isProduction ? " [PROD]" : ""}
                </option>
              ))}
            </select>
          </label>

          <button
            type="button"
            onClick={() => setEnvDrawerOpen(true)}
            data-testid="vault-status-pill"
            className={`flex items-center gap-1.5 rounded border px-2.5 py-1 text-xs transition-colors ${
              vaultUnlocked
                ? "border-emerald-700/60 bg-emerald-950/35 text-emerald-200 hover:bg-emerald-950/60"
                : "border-amber-700/70 bg-amber-950/40 text-amber-200 hover:bg-amber-950/70"
            }`}
            title="Environments, Encrypted Vault & Team Sharing"
          >
            <span>{vaultUnlocked ? "🔓" : "🔒"}</span>
            <span>Vault &amp; Env</span>
          </button>

          <button
            type="button"
            onClick={() => setMigrationModalOpen(true)}
            className="rounded border border-[#6366F1]/50 bg-[#6366F1]/15 px-2.5 py-1 text-indigo-200 hover:bg-[#6366F1]/25"
          >
            Migrate
          </button>

          <button
            type="button"
            onClick={() => setRunnerDrawerOpen(true)}
            className="rounded border border-[#24324E] bg-[#131D33] px-2.5 py-1 text-slate-200 hover:bg-[#1E293B]"
          >
            Runner
          </button>

          <button
            type="button"
            onClick={() => setToolsDrawerOpen(true)}
            className="rounded border border-[#24324E] bg-[#131D33] px-2.5 py-1 text-slate-200 hover:bg-[#1E293B]"
          >
            Tools
          </button>

          <button
            type="button"
            onClick={() => setAiDrawerOpen(true)}
            className="flex items-center gap-1.5 rounded border border-[#24324E] bg-[#131D33] px-2.5 py-1 text-slate-200 hover:bg-[#1E293B]"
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
            aria-label="Toggle Light/Dark Theme"
            onClick={toggleTheme}
            className="rounded border border-[#24324E] bg-[#131D33] px-2 py-1 text-xs text-slate-300 hover:bg-[#1E293B]"
            title={`Switch to ${theme === "dark" ? "Light" : "Dark"} Mode`}
          >
            {theme === "dark" ? "☀" : "☾"}
          </button>

          <button
            type="button"
            onClick={() => setCommandPaletteOpen(true)}
            className="rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 font-mono text-[11px] text-slate-400 hover:bg-[#131D33] hover:text-slate-200"
            title="Command Palette (Ctrl/Cmd+K)"
          >
            ⌘K
          </button>
        </div>
      </header>

      {/* Production Safety Warning Bar */}
      {isProd && (
        <div
          role="status"
          data-testid="production-env-banner"
          className="flex items-center justify-between gap-2 border-b border-rose-600/80 bg-rose-950/80 px-4 py-1.5 text-xs font-medium text-rose-100"
        >
          <div className="flex items-center gap-2">
            <span className="rounded bg-rose-600 px-1.5 py-0.5 font-mono text-[10px] font-bold uppercase text-white">
              PRODUCTION ENVIRONMENT
            </span>
            <span>
              Active environment <code className="font-mono font-bold">{activeEnv}</code> targets
              production systems.
              {teamPolicy.requireProdConfirmation
                ? " Mutating requests (POST/PUT/PATCH/DELETE) require confirmation."
                : ""}
            </span>
          </div>
          <button
            type="button"
            onClick={() => setActiveEnv(safeFallbackEnv)}
            className="rounded border border-rose-400/60 bg-rose-900/60 px-2 py-0.5 text-[11px] text-rose-100 hover:bg-rose-800/80"
          >
            {safeFallbackEnv === "sandbox" ? "Switch to Sandbox" : `Switch to ${safeFallbackEnv}`}
          </button>
        </div>
      )}

      {error && (
        <div
          role="alert"
          className="border-b border-rose-900/60 bg-rose-950/60 px-4 py-2 text-xs text-rose-200"
        >
          {error}
        </div>
      )}

      <div className="flex min-h-0 flex-1 overflow-hidden">
        {sidebarOpen && <Sidebar />}
        <div className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden">
          {/* Multi-Request Tab Bar */}
          <div
            role="tablist"
            aria-label="Open Request Tabs"
            data-testid="request-tab-bar"
            className="radome-surface-elevated flex items-center gap-1 overflow-x-auto border-b border-[#24324E] bg-[#0F172A]/85 px-2 py-1 text-xs"
          >
            {tabs.map((tab) => {
              const isActive = tab.id === activeTabId;
              const isDirty = isActive ? activeTabDirty : tab.dirty;
              const tabMethod = isActive ? method : tab.method;
              const tabTitle = isActive ? activeRequestTitle : tab.title;
              return (
                <div
                  key={tab.id}
                  role="tab"
                  aria-selected={isActive}
                  className={`group flex max-w-48 shrink-0 items-center gap-1.5 rounded-t-md border-b-2 px-2.5 py-1 transition-colors ${
                    isActive
                      ? "border-[#22D3EE] bg-[#131D33] text-white"
                      : "border-transparent text-slate-400 hover:bg-[#131D33]/50 hover:text-slate-200"
                  }`}
                >
                  <button
                    type="button"
                    onClick={() => switchTab(tab.id)}
                    className="flex min-w-0 items-center gap-1.5 text-left"
                  >
                    <span className="font-mono text-[10px] font-bold text-[#22D3EE]">
                      {tabMethod.slice(0, 4)}
                    </span>
                    <span className="truncate">{tabTitle}</span>
                    {isDirty && (
                      <span
                        aria-label="Unsaved changes"
                        data-testid="tab-dirty-dot"
                        className="h-1.5 w-1.5 shrink-0 rounded-full bg-[#22D3EE]"
                      />
                    )}
                  </button>
                  <button
                    type="button"
                    aria-label={`Close tab ${tabTitle}`}
                    onClick={() => closeTab(tab.id)}
                    className="ml-1 rounded px-1 text-[10px] text-slate-500 hover:bg-[#1E293B] hover:text-slate-200"
                  >
                    ×
                  </button>
                </div>
              );
            })}

            <button
              type="button"
              aria-label="New Request Tab"
              onClick={() => openNewTab({ title: `Request ${tabs.length + 1}` })}
              className="shrink-0 rounded px-2 py-1 font-mono text-xs text-slate-400 hover:bg-[#131D33] hover:text-[#22D3EE]"
              title="Open New Request Tab"
            >
              +
            </button>

            <button
              type="button"
              onClick={() => void handleSaveActiveRequest()}
              className="ml-auto shrink-0 rounded border border-[#24324E] bg-[#131D33] px-2 py-0.5 text-[11px] text-slate-200 hover:border-[#22D3EE]/50 hover:text-[#22D3EE]"
              title="Save Request to Workspace (Cmd/Ctrl+S)"
            >
              Save (⌘S)
            </button>
          </div>

          <main className="grid min-h-0 min-w-0 flex-1 grid-cols-1 divide-y divide-[#24324E] lg:grid-cols-2 lg:divide-x lg:divide-y-0">
            <RequestPane />
            <ResponsePane />
          </main>
        </div>
      </div>

      <CommandPalette />
      <EnvironmentVaultDrawer />
      <ToolsDrawer />
      <AiAssistantDrawer />
      <MigrationWizardModal />
      <CollectionRunnerDrawer />
      <ProductionConfirmModal />
    </div>
  );
}
