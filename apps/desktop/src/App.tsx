import { useCallback, useEffect, useMemo, useState } from "react";
import { AiAssistantDrawer } from "./components/AiAssistantDrawer";
import { CollectionRunnerDrawer } from "./components/CollectionRunnerDrawer";
import { CommandPalette } from "./components/CommandPalette";
import { EnvironmentVaultDrawer } from "./components/EnvironmentVaultDrawer";
import { FolderSettingsModal } from "./components/FolderSettingsModal";
import { MigrationWizardModal } from "./components/MigrationWizardModal";
import { NetworkConsoleDrawer } from "./components/NetworkConsoleDrawer";
import { ProductionConfirmModal } from "./components/ProductionConfirmModal";
import { RequestPane } from "./components/RequestPane";
import { ResponsePane } from "./components/ResponsePane";
import { SettingsModal } from "./components/SettingsModal";
import { Sidebar } from "./components/Sidebar";
import { SplashScreen } from "./components/SplashScreen";
import { ToolsDrawer } from "./components/ToolsDrawer";
import { WorkspaceManagerModal } from "./components/WorkspaceManagerModal";
import {
  flattenFolders,
  folderPathFromRequestPath,
  formatShortcut,
  isProductionEnvName,
} from "./lib/responseUtils";
import { applyThemeToDocument, nextTheme } from "./lib/themePreference";
import { useI18n } from "./lib/useI18n";
import { useRadomeStore } from "./store/useRadomeStore";
import { useWorkspaceStore } from "./store/useWorkspaceStore";
import type { SaveWorkspaceRequestSpec } from "./lib/types";

function envSelectTone(envName: string, isProd: boolean): string {
  const lower = envName.toLowerCase();
  if (isProd || isProductionEnvName(envName)) {
    return "border-rose-500/70 bg-rose-950/60 text-rose-200";
  }
  if (lower === "staging" || lower.includes("stage")) {
    return "border-amber-500/60 bg-amber-950/50 text-amber-200";
  }
  if (lower === "sandbox" || lower === "dev") {
    return "border-emerald-500/50 bg-emerald-950/50 text-emerald-200";
  }
  return "border-[#1F2B42] bg-[#0B1120] text-slate-200";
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
    queryParams,
    headers,
    body,
    bodyMode,
    formRows,
    binaryFilePath,
    binaryFileName,
    binaryContentType,
    auth,
    assertions,
    preScript,
    postScript,
    chainRules,
    settings,
    examples,
    graphqlConfig,
    grpcConfig,
    wsConfig,
    sseConfig,
    mcpConfig,
    inheritedFromFolder,
    openNewTab,
    switchTab,
    closeTab,
    markActiveTabClean,
    setToastMessage,
  } = useRadomeStore();

  const {
    workspaceReady,
    theme,
    activeEnv,
    environments,
    tree,
    vaultStatus,
    teamPolicy,
    layoutSplit,
    toggleLayoutSplit,
    setActiveEnv,
    isActiveEnvProduction,
    loadInitialWorkspace,
    saveRequestToWorkspace,
    setCommandPaletteOpen,
    setEnvDrawerOpen,
    setToolsDrawerOpen,
    setAiDrawerOpen,
    setRunnerDrawerOpen,
    setSettingsModalOpen,
    setTheme,
  } = useWorkspaceStore();

  const { locale, t } = useI18n();
  const [sidebarOpen, setSidebarOpen] = useState(true);
  const [saveAsOpen, setSaveAsOpen] = useState(false);
  const [saveTargetFolder, setSaveTargetFolder] = useState("");
  const [saveNameDraft, setSaveNameDraft] = useState("");

  const isProd = isActiveEnvProduction();
  const safeFallbackEnv =
    environments.find((e) => e.name === "sandbox")?.name ??
    environments.find((e) => e.name === "dev")?.name ??
    environments.find((e) => e.name === "base")?.name ??
    environments.find((e) => !e.isProduction)?.name ??
    "base";

  const folderOptions = useMemo(() => flattenFolders(tree), [tree]);
  const cmdKShortcut = formatShortcut("K");
  const cmdSShortcut = formatShortcut("S");

  useEffect(() => {
    void loadInitialWorkspace();
  }, [loadInitialWorkspace]);

  useEffect(() => {
    document.documentElement.lang = locale;
  }, [locale]);

  useEffect(() => {
    applyThemeToDocument(theme);
  }, [theme]);

  const buildFullSaveSpec = useCallback(
    (nameOverride?: string): SaveWorkspaceRequestSpec => {
      const normalizedMethod = method.trim().toUpperCase();
      const headerItems = headers
        .filter((h) => h.name.trim())
        .map((h) => ({ name: h.name.trim(), value: h.value, enabled: h.enabled }));
      const spec: SaveWorkspaceRequestSpec = {
        name: nameOverride || activeRequestTitle || t("header.untitledRequest"),
        protocol,
        method,
        url,
        headers: headers
          .filter((h) => h.enabled && h.name.trim())
          .map((h) => [h.name.trim(), h.value]),
        headerItems,
        queryParams: queryParams
          .filter((q) => q.name.trim())
          .map((q) => ({ name: q.name.trim(), value: q.value, enabled: q.enabled })),
        body: ["GET", "HEAD"].includes(normalizedMethod) ? null : body,
        bodyMode,
        formFields:
          bodyMode === "form"
            ? formRows
                .filter((r) => r.name.trim())
                .map((r) => ({ name: r.name.trim(), value: r.value, enabled: r.enabled }))
            : undefined,
        multipartFields:
          bodyMode === "multipart"
            ? formRows
                .filter((r) => r.name.trim())
                .map((r) => ({
                  name: r.name.trim(),
                  value: r.kind === "file" ? undefined : r.value,
                  kind: r.kind ?? "text",
                  filePath: r.filePath,
                  fileName: r.fileName,
                  contentType: r.contentType,
                  enabled: r.enabled,
                }))
            : undefined,
        binaryFilePath: bodyMode === "binary" ? binaryFilePath || binaryFileName || undefined : undefined,
        binaryFileName: bodyMode === "binary" ? binaryFileName || undefined : undefined,
        binaryContentType: bodyMode === "binary" ? binaryContentType || undefined : undefined,
        auth:
          auth.type === "inherit"
            ? undefined
            : auth.type !== "none" || Boolean(inheritedFromFolder?.auth?.scheme)
              ? auth
              : undefined,
        assertions,
        preScript,
        postScript,
        chainRules,
        settings,
        examples: examples.length > 0 ? examples : undefined,
        graphql:
          protocol === "graphql"
            ? {
                endpoint: graphqlConfig.endpoint || url,
                query: graphqlConfig.query ?? "",
                variablesJson: graphqlConfig.variablesJson ?? "{}",
                operationName: graphqlConfig.operationName,
                headers: graphqlConfig.headers ?? headerItems,
              }
            : undefined,
        grpc:
          protocol === "grpc"
            ? {
                endpoint: grpcConfig.endpoint || url,
                protoPath: grpcConfig.protoPath ?? "",
                service: grpcConfig.service ?? "",
                method: grpcConfig.method ?? "",
                streamMode: grpcConfig.streamMode ?? "unary",
                metadata: grpcConfig.metadata ?? [],
                payloadJson: grpcConfig.payloadJson ?? "{}",
              }
            : undefined,
        websocket:
          protocol === "websocket"
            ? {
                url: wsConfig.url || url,
                headers: wsConfig.headers ?? headerItems,
                subprotocols: wsConfig.subprotocols ?? [],
                initialMessage: wsConfig.initialMessage,
              }
            : undefined,
        sse:
          protocol === "sse"
            ? {
                url: sseConfig.url || url,
                headers: sseConfig.headers ?? headerItems,
              }
            : undefined,
        mcp:
          protocol === "mcp"
            ? {
                transport: mcpConfig.transport ?? "stdio",
                endpoint: mcpConfig.endpoint ?? url,
                command: mcpConfig.command ?? "",
                args: mcpConfig.args ?? [],
              }
            : undefined,
      };
      return spec;
    },
    [
      activeRequestTitle,
      protocol,
      method,
      url,
      headers,
      queryParams,
      body,
      bodyMode,
      formRows,
      binaryFilePath,
      binaryFileName,
      binaryContentType,
      auth,
      inheritedFromFolder,
      assertions,
      preScript,
      postScript,
      chainRules,
      settings,
      examples,
      graphqlConfig,
      grpcConfig,
      wsConfig,
      sseConfig,
      mcpConfig,
      t,
    ],
  );

  const handleSaveActiveRequest = useCallback(
    async (overrideFolder?: string, overrideName?: string) => {
      const effectiveName = (overrideName ?? activeRequestTitle) || t("header.untitledRequest");
      const slug = effectiveName
        .toLowerCase()
        .replace(/[^a-z0-9_-]+/g, "_")
        .replace(/^_+|_+$/g, "");
      let relPath = activeRelativePath;
      if (overrideFolder !== undefined || !relPath) {
        const cleanFolder = (overrideFolder ?? "").trim().replace(/^\/+|\/+$/g, "");
        const baseDir = !cleanFolder
          ? "collections"
          : cleanFolder.startsWith("collections/") || cleanFolder === "collections"
            ? cleanFolder
            : `collections/${cleanFolder}`;
        relPath = `${baseDir}/${slug || "untitled"}.req.yaml`;
      }
      try {
        await saveRequestToWorkspace(relPath, buildFullSaveSpec(effectiveName));
        markActiveTabClean(relPath, effectiveName);
        setToastMessage(t("header.savedToast", { path: relPath }));
        setSaveAsOpen(false);
      } catch (err) {
        setToastMessage(err instanceof Error ? err.message : String(err));
      }
    },
    [
      activeRequestTitle,
      activeRelativePath,
      buildFullSaveSpec,
      saveRequestToWorkspace,
      markActiveTabClean,
      setToastMessage,
      t,
    ],
  );

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      if (event.defaultPrevented || event.repeat) return;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable)
      ) {
        return;
      }
      const ws = useWorkspaceStore.getState();
      const overlayOpen =
        ws.commandPaletteOpen ||
        ws.envDrawerOpen ||
        ws.toolsDrawerOpen ||
        ws.aiDrawerOpen ||
        ws.migrationModalOpen ||
        ws.runnerDrawerOpen ||
        ws.settingsModalOpen ||
        ws.workspaceManagerOpen ||
        Boolean(ws.folderSettingsTarget) ||
        saveAsOpen;
      if (overlayOpen) return;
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
  }, [protocol, sendRequest, setCommandPaletteOpen, handleSaveActiveRequest, saveAsOpen]);

  useEffect(() => {
    if (!saveAsOpen) return;
    const onEscape = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setSaveAsOpen(false);
      }
    };
    window.addEventListener("keydown", onEscape);
    return () => window.removeEventListener("keydown", onEscape);
  }, [saveAsOpen]);

  const vaultUnlocked = vaultStatus ? vaultStatus.unlocked : true;

  return (
    <div className="radome-app-shell flex h-screen w-screen flex-col overflow-hidden bg-[#0B1120] text-slate-100">
      <SplashScreen ready={workspaceReady} />

      {/* Top Header Bar */}
      <header className="radome-surface-panel flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-[#1F2B42] bg-[#0F1626] px-3 py-1.5">
        <div className="flex items-center gap-2">
          <button
            type="button"
            aria-label={t("header.toggleSidebar")}
            aria-pressed={sidebarOpen}
            onClick={() => setSidebarOpen((open) => !open)}
            className="rounded border border-[#1F2B42] px-2 py-1 text-xs text-slate-300 hover:bg-[#141E33] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#22D3EE]/50"
          >
            ☰
          </button>
          <img
            src="/radome-icon.png"
            alt="Radome"
            width={20}
            height={20}
            className="h-5 w-5 rounded border border-[#1F2B42]"
          />
          <span className="text-sm font-semibold tracking-tight text-slate-100">Radome</span>
        </div>

        <div className="flex flex-wrap items-center gap-1.5 text-xs">
          <label className="flex items-center">
            <span className="sr-only">{t("header.activeEnv")}</span>
            <select
              aria-label={t("header.activeEnv")}
              value={activeEnv}
              onChange={(e) => setActiveEnv(e.target.value)}
              className={`rounded border px-2 py-1 font-mono text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#22D3EE]/50 ${envSelectTone(
                activeEnv,
                isProd,
              )}`}
            >
              {environments.map((env) => (
                <option key={env.name} value={env.name}>
                  {env.name}
                  {env.isProduction ? ` [${t("prod.badge")}]` : ""}
                </option>
              ))}
            </select>
          </label>

          <button
            type="button"
            onClick={() => setEnvDrawerOpen(true)}
            data-testid="vault-status-pill"
            className={`whitespace-nowrap rounded border px-2.5 py-1 text-xs transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#22D3EE]/50 ${
              vaultUnlocked
                ? "border-[#1F2B42] bg-[#141E33] text-slate-200 hover:bg-[#1B2840]"
                : "border-amber-700/70 bg-amber-950/40 text-amber-200 hover:bg-amber-950/70"
            }`}
            title={t("header.vaultTitle")}
          >
            {vaultUnlocked ? "" : "🔒 "}
            {t("header.vault")}
          </button>

          <button
            type="button"
            onClick={() => setRunnerDrawerOpen(true)}
            className="whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-2.5 py-1 text-slate-200 hover:bg-[#1B2840] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#22D3EE]/50"
          >
            {t("header.runner")}
          </button>

          <button
            type="button"
            onClick={() => setToolsDrawerOpen(true)}
            className="whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-2.5 py-1 text-slate-200 hover:bg-[#1B2840] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#22D3EE]/50"
          >
            {t("header.tools")}
          </button>

          <button
            type="button"
            onClick={() => setAiDrawerOpen(true)}
            className="whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-2.5 py-1 text-slate-200 hover:bg-[#1B2840] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#22D3EE]/50"
          >
            {t("header.ai")}
          </button>

          <button
            type="button"
            data-testid="layout-split-toggle"
            aria-label={t("header.toggleSplit")}
            title={
              layoutSplit === "horizontal"
                ? t("header.splitVertical")
                : t("header.splitHorizontal")
            }
            onClick={toggleLayoutSplit}
            className="whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-2 py-1 text-xs text-slate-300 hover:bg-[#1B2840] hover:text-slate-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#22D3EE]/50"
          >
            {layoutSplit === "horizontal" ? "◫" : "⬓"}
          </button>

          <button
            type="button"
            data-testid="theme-toggle"
            aria-label={theme === "dark" ? t("header.themeToLight") : t("header.themeToDark")}
            title={theme === "dark" ? t("header.themeToLight") : t("header.themeToDark")}
            onClick={() => setTheme(nextTheme(theme))}
            className="whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-2 py-1 text-xs text-slate-300 hover:bg-[#1B2840] hover:text-slate-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#22D3EE]/50"
          >
            {theme === "dark" ? "☀" : "☾"}
          </button>

          <button
            type="button"
            data-testid="command-palette-trigger"
            onClick={() => setCommandPaletteOpen(true)}
            className="whitespace-nowrap rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono text-[12px] text-slate-400 hover:bg-[#141E33] hover:text-slate-200 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#22D3EE]/50"
            title={t("header.commandPaletteTitle", { shortcut: cmdKShortcut })}
          >
            {cmdKShortcut}
          </button>

          <button
            type="button"
            aria-label={t("header.settings")}
            title={t("header.settings")}
            data-testid="open-settings-btn"
            onClick={() => setSettingsModalOpen(true)}
            className="rounded border border-[#1F2B42] bg-[#141E33] px-2 py-1 text-xs text-slate-300 hover:bg-[#1B2840] hover:text-slate-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#22D3EE]/50"
          >
            ⚙
          </button>
        </div>
      </header>

      {/* Production Warning Bar */}
      {isProd && (
        <div
          role="status"
          data-testid="production-env-banner"
          className="flex shrink-0 items-center justify-between gap-2 border-b border-rose-700/70 bg-rose-950/75 px-3 py-1.5 text-xs text-rose-100"
        >
          <div className="flex items-center gap-2">
            <span className="rounded bg-rose-600 px-1.5 py-0.5 font-mono text-[12px] font-bold uppercase text-white">
              {t("prod.badge")}
            </span>
            <span>
              {t("prod.bannerText", { env: activeEnv })}
              {teamPolicy.requireProdConfirmation ? t("prod.bannerConfirmNote") : ""}
            </span>
          </div>
          <button
            type="button"
            onClick={() => setActiveEnv(safeFallbackEnv)}
            className="shrink-0 whitespace-nowrap rounded border border-rose-500/60 bg-rose-900/60 px-2 py-0.5 text-[13px] text-rose-100 hover:bg-rose-800/80"
          >
            {t("prod.switchEnv", { env: safeFallbackEnv })}
          </button>
        </div>
      )}

      {error && (
        <div
          role="alert"
          className="shrink-0 border-b border-rose-900/60 bg-rose-950/60 px-4 py-2 text-xs text-rose-200"
        >
          {error}
        </div>
      )}

      <div className="flex min-h-0 flex-1 overflow-hidden">
        {sidebarOpen && <Sidebar />}
        <div className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden">
          {/* Request Tab Bar: scrollable tab strip + right-pinned + & Save */}
          <div
            data-testid="request-tab-bar"
            className="radome-surface-elevated relative flex shrink-0 items-center gap-1 border-b border-[#1F2B42] bg-[#0F1626] px-2 py-1 text-xs"
          >
            <div
              role="tablist"
              aria-label={t("header.openTabs")}
              className="radome-tab-strip flex min-w-0 flex-1 flex-nowrap items-center gap-1 overflow-x-auto"
            >
              {tabs.map((tab) => {
                const isActive = tab.id === activeTabId;
                const isDirty = isActive ? activeTabDirty : tab.dirty;
                const tabMethod = isActive ? method : tab.method;
                const tabTitle = isActive ? activeRequestTitle : tab.title;
                const displayTitle =
                  tabTitle === "Untitled Request" ? t("header.untitledRequest") : tabTitle;
                return (
                  <div
                    key={tab.id}
                    role="tab"
                    aria-selected={isActive}
                    className={`group flex max-w-44 shrink-0 items-center gap-1.5 rounded-t border-b-2 px-2.5 py-1 transition-colors ${
                      isActive
                        ? "border-[#22D3EE] bg-[#141E33] text-white"
                        : "border-transparent text-slate-400 hover:bg-[#141E33]/50 hover:text-slate-200"
                    }`}
                  >
                    <button
                      type="button"
                      onClick={() => switchTab(tab.id)}
                      className="flex min-w-0 items-center gap-1.5 text-left"
                    >
                      <span className="font-mono text-[11px] font-bold text-[#22D3EE]">
                        {tabMethod.slice(0, 4)}
                      </span>
                      <span className="truncate">{displayTitle}</span>
                      {isDirty && (
                        <span
                          aria-label={t("header.unsavedChanges")}
                          data-testid="tab-dirty-dot"
                          className="h-1.5 w-1.5 shrink-0 rounded-full bg-[#22D3EE]"
                        />
                      )}
                    </button>
                    <button
                      type="button"
                      aria-label={t("header.closeTab", { title: displayTitle })}
                      onClick={() => closeTab(tab.id)}
                      className="ml-1 rounded px-1 text-[12px] text-slate-500 hover:bg-[#1F2B42] hover:text-slate-200"
                    >
                      ×
                    </button>
                  </div>
                );
              })}
            </div>

            <div className="flex shrink-0 items-center gap-1 border-l border-[#1F2B42] pl-1.5">
              <button
                type="button"
                aria-label={t("header.newTab")}
                onClick={() =>
                  openNewTab({ title: t("header.defaultRequestTitle", { index: tabs.length + 1 }) })
                }
                className="shrink-0 rounded px-2 py-1 font-mono text-xs text-slate-400 hover:bg-[#141E33] hover:text-slate-100"
                title={t("header.newTab")}
              >
                +
              </button>

              <div className="flex shrink-0 items-center">
                <button
                  type="button"
                  data-testid="save-request-btn"
                  onClick={() => void handleSaveActiveRequest()}
                  className="shrink-0 whitespace-nowrap rounded-l border border-[#1F2B42] bg-[#141E33] px-2 py-0.5 text-[12px] text-slate-200 hover:border-[#22D3EE]/50 hover:text-[#22D3EE]"
                  title={t("header.saveTitle", { shortcut: cmdSShortcut })}
                >
                  {t("header.saveShortcut", { shortcut: cmdSShortcut })}
                </button>
                <button
                  type="button"
                  data-testid="save-folder-toggle"
                  aria-label={t("header.saveToFolder")}
                  title={t("header.saveToFolder")}
                  aria-expanded={saveAsOpen}
                  onClick={() => {
                    setSaveNameDraft(
                      activeRequestTitle === "Untitled Request"
                        ? t("header.untitledRequest")
                        : activeRequestTitle,
                    );
                    setSaveTargetFolder(folderPathFromRequestPath(activeRelativePath));
                    setSaveAsOpen((v) => !v);
                  }}
                  className="shrink-0 rounded-r border border-l-0 border-[#1F2B42] bg-[#141E33] px-1.5 py-0.5 text-[12px] text-slate-300 hover:border-[#22D3EE]/50 hover:text-[#22D3EE]"
                >
                  ▾
                </button>
              </div>
            </div>

            {saveAsOpen && (
              <div
                data-testid="save-folder-popover"
                className="radome-surface-panel absolute right-2 top-9 z-40 w-72 space-y-2 rounded border border-[#1F2B42] bg-[#0F1626] p-3 text-xs shadow-xl"
              >
                <div className="font-semibold text-slate-200">{t("header.saveAsTitle")}</div>
                <label className="flex flex-col gap-1">
                  <span className="text-[12px] text-slate-400">{t("header.saveNameLabel")}</span>
                  <input
                    type="text"
                    aria-label={t("header.saveNameLabel")}
                    value={saveNameDraft}
                    onChange={(e) => setSaveNameDraft(e.target.value)}
                    className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 text-xs text-slate-100"
                  />
                </label>
                <label className="flex flex-col gap-1">
                  <span className="text-[12px] text-slate-400">{t("header.saveFolderLabel")}</span>
                  <select
                    aria-label={t("header.saveFolderLabel")}
                    data-testid="save-target-folder-select"
                    value={saveTargetFolder}
                    onChange={(e) => setSaveTargetFolder(e.target.value)}
                    className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono text-xs text-slate-100"
                  >
                    <option value="">{t("header.saveRootFolder")}</option>
                    {folderOptions.map((opt) => (
                      <option key={opt.id} value={opt.relativePath}>
                        {opt.label}
                      </option>
                    ))}
                  </select>
                </label>
                <div className="flex justify-end gap-1.5 pt-1">
                  <button
                    type="button"
                    onClick={() => setSaveAsOpen(false)}
                    className="rounded px-2 py-1 text-slate-400 hover:text-slate-200"
                  >
                    {t("common.cancel")}
                  </button>
                  <button
                    type="button"
                    data-testid="save-folder-confirm"
                    onClick={() => void handleSaveActiveRequest(saveTargetFolder, saveNameDraft)}
                    className="rounded bg-[#22D3EE] px-2.5 py-1 font-semibold text-[#0B1120] hover:bg-cyan-300"
                  >
                    {t("common.save")}
                  </button>
                </div>
              </div>
            )}
          </div>

          <main
            data-layout-split={layoutSplit}
            className={`grid min-h-0 min-w-0 flex-1 overflow-hidden ${
              layoutSplit === "vertical"
                ? "grid-cols-1 grid-rows-2 divide-y divide-[#1F2B42]"
                : "grid-cols-1 divide-y divide-[#1F2B42] lg:grid-cols-2 lg:divide-x lg:divide-y-0"
            }`}
          >
            <RequestPane />
            <ResponsePane />
          </main>
        </div>
      </div>

      <NetworkConsoleDrawer />

      <CommandPalette />
      <EnvironmentVaultDrawer />
      <ToolsDrawer />
      <AiAssistantDrawer />
      <MigrationWizardModal />
      <CollectionRunnerDrawer />
      <ProductionConfirmModal />
      <SettingsModal />
      <WorkspaceManagerModal />
      <FolderSettingsModal />
    </div>
  );
}
