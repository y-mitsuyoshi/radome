import { useEffect, useState } from "react";
import { isProductionEnvName } from "../lib/responseUtils";
import { useI18n } from "../lib/useI18n";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type { TeamPolicyDto, WorkspaceAiPolicy } from "../lib/types";

type DrawerTab = "env" | "global" | "vault" | "team";

function envPillClasses(name: string, isProd: boolean, active: boolean): string {
  const lower = name.toLowerCase();
  if (isProd || isProductionEnvName(name)) {
    return active
      ? "bg-rose-600 text-white"
      : "bg-rose-950/60 text-rose-300 hover:bg-rose-900/60";
  }
  if (lower === "staging" || lower.includes("stage")) {
    return active
      ? "bg-amber-500 text-[#0B1120] font-semibold"
      : "bg-amber-950/50 text-amber-300 hover:bg-amber-900/50";
  }
  if (lower === "sandbox" || lower === "dev") {
    return active
      ? "bg-emerald-500 text-[#0B1120] font-semibold"
      : "bg-emerald-950/50 text-emerald-300 hover:bg-emerald-900/50";
  }
  return active
    ? "bg-[#22D3EE] text-[#0B1120] font-semibold"
    : "bg-[#141E33] text-slate-300 hover:bg-[#1B2840]";
}

export function EnvironmentVaultDrawer() {
  const {
    envDrawerOpen,
    setEnvDrawerOpen,
    activeEnv,
    setActiveEnv,
    environments,
    envVariables,
    globalVariables,
    refreshGlobalVariables,
    persistGlobalVariables,
    addEnvVariable,
    updateEnvVariable,
    removeEnvVariable,
    createEnvironment,
    persistEnvironment,
    toggleEnvironmentProduction,
    removeEnvironment,
    vaultSecrets,
    vaultStatus,
    revealedSecrets,
    vaultError,
    refreshVaultSecrets,
    refreshVaultStatus,
    unlockOrInitVault,
    lockVault,
    rotateVaultPassphrase,
    saveVaultSecret,
    toggleRevealSecret,
    removeVaultSecret,
    teamPolicy,
    refreshTeamPolicy,
    updateTeamPolicy,
    runExportTeamBundle,
    runImportTeamBundle,
    lastTeamBundleExport,
    lastTeamBundleImport,
    teamError,
  } = useWorkspaceStore();
  const { t } = useI18n();

  const [tab, setTab] = useState<DrawerTab>("env");
  const [newEnvName, setNewEnvName] = useState("");
  const [newEnvProd, setNewEnvProd] = useState(false);
  const [envSaveStatus, setEnvSaveStatus] = useState<string | null>(null);
  const [globalRows, setGlobalRows] = useState<Array<{ id: string; key: string; value: string }>>(
    [],
  );
  const [globalSaveStatus, setGlobalSaveStatus] = useState<string | null>(null);

  const [newSecretName, setNewSecretName] = useState("");
  const [newSecretValue, setNewSecretValue] = useState("");
  const [vaultPassphrase, setVaultPassphrase] = useState("");
  const [showRotate, setShowRotate] = useState(false);
  const [currentPass, setCurrentPass] = useState("");
  const [nextPass, setNextPass] = useState("");
  const [vaultStatusMsg, setVaultStatusMsg] = useState<string | null>(null);

  const [policyDraft, setPolicyDraft] = useState<TeamPolicyDto>(teamPolicy);
  const [includeEncryptedVault, setIncludeEncryptedVault] = useState(true);
  const [importBundleJson, setImportBundleJson] = useState("");
  const [overwriteExisting, setOverwriteExisting] = useState(false);
  const [teamSavedMsg, setTeamSavedMsg] = useState<string | null>(null);

  useEffect(() => {
    setPolicyDraft(teamPolicy);
  }, [teamPolicy]);

  useEffect(() => {
    setGlobalRows(
      Object.entries(globalVariables).map(([key, value], idx) => ({
        id: `gv-${idx}-${key}`,
        key,
        value,
      })),
    );
  }, [globalVariables]);

  useEffect(() => {
    if (envDrawerOpen) {
      void refreshVaultSecrets();
      void refreshVaultStatus();
      void refreshTeamPolicy();
      void refreshGlobalVariables();
    }
  }, [envDrawerOpen, refreshVaultSecrets, refreshVaultStatus, refreshTeamPolicy, refreshGlobalVariables]);

  useEffect(() => {
    if (!envDrawerOpen) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setEnvDrawerOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [envDrawerOpen, setEnvDrawerOpen]);

  if (!envDrawerOpen) {
    return null;
  }

  const activeEnvMeta = environments.find((e) => e.name === activeEnv);
  const activeIsProd = activeEnvMeta?.isProduction ?? isProductionEnvName(activeEnv);

  const resolvedPreview = new Map<string, { value: string; source: string }>();
  for (const [k, val] of Object.entries(globalVariables)) {
    if (k.trim()) {
      resolvedPreview.set(k.trim(), { value: val, source: "global" });
    }
  }
  for (const layer of activeEnv === "base" ? ["base"] : ["base", activeEnv]) {
    for (const v of envVariables) {
      if (v.enabled && v.layer === layer && v.key.trim()) {
        resolvedPreview.set(v.key.trim(), { value: v.value, source: layer });
      }
    }
  }

  const handleSaveGlobals = async () => {
    const next: Record<string, string> = {};
    for (const row of globalRows) {
      if (row.key.trim()) {
        next[row.key.trim()] = row.value;
      }
    }
    await persistGlobalVariables(next);
    setGlobalSaveStatus(t("env.global.saved"));
    setTimeout(() => setGlobalSaveStatus(null), 2000);
  };

  const handleAddSecret = async () => {
    if (!newSecretName.trim() || !newSecretValue) {
      return;
    }
    await saveVaultSecret(newSecretName.trim(), newSecretValue);
    setNewSecretName("");
    setNewSecretValue("");
  };

  const handleCreateEnv = async () => {
    if (!newEnvName.trim()) return;
    await createEnvironment(newEnvName.trim(), newEnvProd);
    setNewEnvName("");
    setNewEnvProd(false);
  };

  const handlePersistEnv = async () => {
    await persistEnvironment(activeEnv);
    setEnvSaveStatus(t("env.savedYaml", { env: activeEnv }));
    setTimeout(() => setEnvSaveStatus(null), 2000);
  };

  const handleUnlockVault = async () => {
    if (!vaultPassphrase.trim()) return;
    const ok = await unlockOrInitVault(vaultPassphrase);
    if (ok) {
      setVaultPassphrase("");
      setVaultStatusMsg(t("env.vault.unlockedMsg"));
    }
  };

  const handleRotatePassphrase = async () => {
    const ok = await rotateVaultPassphrase(currentPass, nextPass);
    if (ok) {
      setCurrentPass("");
      setNextPass("");
      setShowRotate(false);
      setVaultStatusMsg(t("env.vault.rotatedMsg"));
    }
  };

  const handleSaveTeamPolicy = async () => {
    await updateTeamPolicy(policyDraft);
    setTeamSavedMsg(t("env.team.savedPolicy"));
    setTimeout(() => setTeamSavedMsg(null), 2000);
  };

  const isVaultUnlocked = vaultStatus ? vaultStatus.unlocked : true;

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={t("env.aria")}
      className="fixed inset-0 z-40 flex justify-end bg-[#0B1120]/70"
      onClick={() => setEnvDrawerOpen(false)}
    >
      <div
        className="radome-surface-panel flex h-full w-full max-w-2xl flex-col border-l border-[#1F2B42] bg-[#0F1626] text-slate-100 shadow-xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[#1F2B42] px-4 py-3">
          <div>
            <h2 className="text-sm font-semibold text-slate-100">{t("env.title")}</h2>
            <p data-testid="env-precedence-text" className="text-[13px] text-slate-400">
              {activeEnv === "base"
                ? t("env.precedenceBase")
                : t("env.precedence", { env: activeEnv })}
            </p>
          </div>
          <button
            type="button"
            onClick={() => setEnvDrawerOpen(false)}
            className="rounded border border-[#1F2B42] px-2.5 py-1 text-xs text-slate-300 hover:bg-[#141E33]"
          >
            {t("common.close")}
          </button>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[#1F2B42] px-4 py-2 text-xs">
          <div className="flex gap-1.5">
            <button
              type="button"
              aria-pressed={tab === "env"}
              onClick={() => setTab("env")}
              className={`whitespace-nowrap rounded px-2.5 py-1 font-medium ${
                tab === "env"
                  ? "border-b-2 border-[#22D3EE] bg-[#141E33] text-white"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              {t("env.tab.envs", { count: environments.length })}
            </button>
            <button
              type="button"
              data-testid="env-global-tab-btn"
              aria-pressed={tab === "global"}
              onClick={() => setTab("global")}
              className={`whitespace-nowrap rounded px-2.5 py-1 font-medium ${
                tab === "global"
                  ? "border-b-2 border-[#22D3EE] bg-[#141E33] text-white"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              {t("env.tab.global", { count: Object.keys(globalVariables).length })}
            </button>
            <button
              type="button"
              aria-pressed={tab === "vault"}
              onClick={() => setTab("vault")}
              className={`whitespace-nowrap rounded px-2.5 py-1 font-medium ${
                tab === "vault"
                  ? "border-b-2 border-[#22D3EE] bg-[#141E33] text-white"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              {t("env.tab.vault", { count: vaultSecrets.length })}
            </button>
            <button
              type="button"
              aria-pressed={tab === "team"}
              onClick={() => setTab("team")}
              className={`whitespace-nowrap rounded px-2.5 py-1 font-medium ${
                tab === "team"
                  ? "border-b-2 border-[#22D3EE] bg-[#141E33] text-white"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              {t("env.tab.team")}
            </button>
          </div>
          <div className="flex flex-wrap items-center gap-1">
            {environments.map((env) => (
              <button
                key={env.name}
                type="button"
                aria-pressed={activeEnv === env.name}
                onClick={() => setActiveEnv(env.name)}
                className={`rounded px-2 py-0.5 font-mono text-[13px] ${envPillClasses(
                  env.name,
                  env.isProduction,
                  activeEnv === env.name,
                )}`}
              >
                {env.name}
              </button>
            ))}
          </div>
        </div>

        <div className="min-h-0 flex-1 overflow-auto p-4 text-xs">
          {tab === "env" && (
            <div className="space-y-4">
              <div className="flex flex-wrap items-center gap-2 rounded border border-[#1F2B42] bg-[#141E33]/50 p-2.5">
                <input
                  type="text"
                  aria-label={t("env.newNameAria")}
                  value={newEnvName}
                  onChange={(e) => setNewEnvName(e.target.value)}
                  placeholder={t("env.newNamePlaceholder")}
                  className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono text-xs text-slate-100"
                />
                <label className="flex items-center gap-1.5 text-[13px] text-rose-300">
                  <input
                    type="checkbox"
                    aria-label={t("env.markProdAria")}
                    checked={newEnvProd}
                    onChange={(e) => setNewEnvProd(e.target.checked)}
                    className="accent-rose-500"
                  />
                  {t("env.production")}
                </label>
                <button
                  type="button"
                  onClick={() => void handleCreateEnv()}
                  className="whitespace-nowrap rounded bg-[#22D3EE] px-2.5 py-1 font-semibold text-[#0B1120] hover:bg-cyan-300"
                >
                  {t("env.createBtn")}
                </button>
              </div>

              <div className="space-y-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <span className="font-medium text-slate-200">
                      {t("env.layer")}{" "}
                      <span className="font-mono text-[#22D3EE]">{activeEnv}</span>
                    </span>
                    <label className="flex items-center gap-1 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-0.5 text-[13px] text-slate-300">
                      <input
                        type="checkbox"
                        aria-label={t("env.toggleProdAria")}
                        checked={activeIsProd}
                        onChange={() => void toggleEnvironmentProduction(activeEnv)}
                        className="accent-rose-500"
                      />
                      <span>{t("env.production")}</span>
                    </label>
                  </div>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => addEnvVariable(activeEnv)}
                      className="whitespace-nowrap rounded border border-[#1F2B42] px-2 py-0.5 text-[13px] text-slate-200 hover:bg-[#141E33]"
                    >
                      {t("env.addVar")}
                    </button>
                    <button
                      type="button"
                      onClick={() => void handlePersistEnv()}
                      className="whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-2.5 py-0.5 text-[13px] font-medium text-slate-100 hover:border-[#22D3EE]/60"
                    >
                      {t("env.saveYaml")}
                    </button>
                    {activeEnv !== "base" && (
                      <button
                        type="button"
                        onClick={() => void removeEnvironment(activeEnv)}
                        className="whitespace-nowrap rounded px-2 py-0.5 text-[13px] text-rose-300 hover:bg-rose-950/60"
                      >
                        {t("env.deleteEnv")}
                      </button>
                    )}
                  </div>
                </div>
                {envSaveStatus && (
                  <div className="font-mono text-[13px] text-emerald-300">{envSaveStatus}</div>
                )}

                {envVariables
                  .filter((v) => v.layer === activeEnv)
                  .map((v) => (
                    <div key={v.id} className="flex items-center gap-2">
                      <input
                        type="checkbox"
                        aria-label={`Enable env variable ${v.key || v.id}`}
                        checked={v.enabled}
                        onChange={(e) => updateEnvVariable(v.id, { enabled: e.target.checked })}
                        className="accent-[#22D3EE]"
                      />
                      <input
                        type="text"
                        aria-label="Variable key"
                        value={v.key}
                        onChange={(e) => updateEnvVariable(v.id, { key: e.target.value })}
                        placeholder="KEY"
                        className="radome-input w-1/3 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono text-xs text-slate-100"
                      />
                      <input
                        type="text"
                        aria-label="Variable value"
                        value={v.value}
                        onChange={(e) => updateEnvVariable(v.id, { value: e.target.value })}
                        placeholder="value"
                        className="radome-input flex-1 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono text-xs text-slate-100"
                      />
                      <button
                        type="button"
                        onClick={() => removeEnvVariable(v.id)}
                        className="whitespace-nowrap rounded px-2 py-1 text-slate-400 hover:bg-[#141E33] hover:text-slate-200"
                      >
                        {t("common.remove")}
                      </button>
                    </div>
                  ))}
              </div>

              <div className="rounded border border-[#1F2B42] bg-[#0B1120]/70 p-3">
                <div className="mb-2 text-[13px] font-semibold text-slate-400">
                  {t("env.mergedPreview")}
                </div>
                <div className="space-y-1 font-mono text-[13px]">
                  {Array.from(resolvedPreview.entries()).map(([k, meta]) => (
                    <div key={k} className="flex items-center justify-between gap-2">
                      <span className="text-[#22D3EE]">{k}</span>
                      <span className="truncate text-slate-200">{meta.value}</span>
                      <span className="shrink-0 rounded bg-[#141E33] px-1.5 py-0.5 text-[12px] text-slate-400">
                        {meta.source}
                      </span>
                    </div>
                  ))}
                </div>
              </div>
            </div>
          )}

          {tab === "global" && (
            <div data-testid="global-variables-panel" className="space-y-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="text-[13px] text-slate-400">{t("env.global.desc")}</span>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() =>
                      setGlobalRows((prev) => [
                        ...prev,
                        { id: `gv-new-${Date.now()}-${prev.length}`, key: "", value: "" },
                      ])
                    }
                    className="whitespace-nowrap rounded border border-[#1F2B42] px-2 py-0.5 text-[13px] text-slate-200 hover:bg-[#141E33]"
                  >
                    {t("env.addVar")}
                  </button>
                  <button
                    type="button"
                    data-testid="save-globals-btn"
                    onClick={() => void handleSaveGlobals()}
                    className="whitespace-nowrap rounded bg-[#22D3EE] px-2.5 py-0.5 text-[13px] font-semibold text-[#0B1120] hover:bg-cyan-300"
                  >
                    {t("env.global.save")}
                  </button>
                </div>
              </div>
              {globalSaveStatus && (
                <div className="font-mono text-[13px] text-emerald-300">{globalSaveStatus}</div>
              )}
              <div className="space-y-2">
                {globalRows.map((row) => (
                  <div key={row.id} className="flex items-center gap-2">
                    <input
                      type="text"
                      aria-label="Global variable key"
                      value={row.key}
                      onChange={(e) =>
                        setGlobalRows((prev) =>
                          prev.map((r) => (r.id === row.id ? { ...r, key: e.target.value } : r)),
                        )
                      }
                      placeholder="GLOBAL_KEY"
                      className="radome-input w-1/3 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono text-xs text-slate-100"
                    />
                    <input
                      type="text"
                      aria-label="Global variable value"
                      value={row.value}
                      onChange={(e) =>
                        setGlobalRows((prev) =>
                          prev.map((r) => (r.id === row.id ? { ...r, value: e.target.value } : r)),
                        )
                      }
                      placeholder="value"
                      className="radome-input flex-1 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono text-xs text-slate-100"
                    />
                    <button
                      type="button"
                      onClick={() => setGlobalRows((prev) => prev.filter((r) => r.id !== row.id))}
                      className="whitespace-nowrap rounded px-2 py-1 text-slate-400 hover:bg-[#141E33] hover:text-slate-200"
                    >
                      {t("common.remove")}
                    </button>
                  </div>
                ))}
              </div>
            </div>
          )}

          {tab === "vault" && (
            <div className="space-y-4">
              <div
                data-testid="vault-status-card"
                className={`space-y-2.5 rounded border p-3 ${
                  isVaultUnlocked
                    ? "border-emerald-800/70 bg-emerald-950/20"
                    : "border-amber-700/70 bg-amber-950/20"
                }`}
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <span
                      data-testid="vault-lock-state"
                      className={`rounded px-2 py-0.5 font-mono text-[12px] font-semibold ${
                        isVaultUnlocked
                          ? "bg-emerald-500/20 text-emerald-300"
                          : "bg-amber-500/20 text-amber-300"
                      }`}
                    >
                      {isVaultUnlocked ? t("env.vault.unlocked") : t("env.vault.locked")}
                    </span>
                    <span className="font-mono text-[13px] text-slate-200">
                      {vaultStatus?.vaultPath ?? ".radome/secrets.vault.enc"}
                    </span>
                  </div>
                  <span className="rounded bg-[#141E33] px-2 py-0.5 font-mono text-[12px] text-slate-300">
                    {vaultStatus?.kdfSummary ?? "Argon2id + XChaCha20-Poly1305"}
                  </span>
                </div>

                <div className="text-[13px] text-slate-400">{t("env.vault.desc")}</div>

                <div className="flex flex-wrap items-center gap-2">
                  {!isVaultUnlocked ? (
                    <>
                      <input
                        type="password"
                        aria-label={t("env.vault.passphraseAria")}
                        value={vaultPassphrase}
                        onChange={(e) => setVaultPassphrase(e.target.value)}
                        placeholder={
                          vaultStatus?.exists
                            ? t("env.vault.passphraseUnlockPlaceholder")
                            : t("env.vault.passphraseInitPlaceholder")
                        }
                        className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 font-mono text-xs text-slate-100"
                      />
                      <button
                        type="button"
                        onClick={() => void handleUnlockVault()}
                        className="whitespace-nowrap rounded bg-[#22D3EE] px-3 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300"
                      >
                        {vaultStatus?.exists ? t("env.vault.unlock") : t("env.vault.init")}
                      </button>
                    </>
                  ) : (
                    <>
                      <button
                        type="button"
                        onClick={() => void lockVault()}
                        className="whitespace-nowrap rounded border border-amber-700/80 bg-amber-950/50 px-3 py-1 font-medium text-amber-200 hover:bg-amber-900/50"
                      >
                        {t("env.vault.lock")}
                      </button>
                      <button
                        type="button"
                        onClick={() => setShowRotate((v) => !v)}
                        className="whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-3 py-1 text-slate-200 hover:bg-[#1B2840]"
                      >
                        {t("env.vault.rotate")}
                      </button>
                    </>
                  )}
                </div>

                {showRotate && isVaultUnlocked && (
                  <div className="grid grid-cols-1 gap-2 rounded border border-[#1F2B42] bg-[#0B1120] p-2.5 sm:grid-cols-3">
                    <input
                      type="password"
                      aria-label="Current vault passphrase"
                      value={currentPass}
                      onChange={(e) => setCurrentPass(e.target.value)}
                      placeholder={t("env.vault.currentPass")}
                      className="radome-input rounded border border-[#1F2B42] bg-[#141E33] px-2 py-1 font-mono"
                    />
                    <input
                      type="password"
                      aria-label="New vault passphrase"
                      value={nextPass}
                      onChange={(e) => setNextPass(e.target.value)}
                      placeholder={t("env.vault.newPass")}
                      className="radome-input rounded border border-[#1F2B42] bg-[#141E33] px-2 py-1 font-mono"
                    />
                    <button
                      type="button"
                      onClick={() => void handleRotatePassphrase()}
                      className="rounded border border-[#1F2B42] bg-[#141E33] px-2.5 py-1 font-medium text-slate-100 hover:border-[#22D3EE]/60"
                    >
                      {t("env.vault.reencrypt")}
                    </button>
                  </div>
                )}

                {vaultStatusMsg && (
                  <div className="font-mono text-[13px] text-emerald-300">{vaultStatusMsg}</div>
                )}
              </div>

              {vaultError && (
                <div
                  role="alert"
                  className="rounded border border-rose-800 bg-rose-950/50 p-2 text-rose-200"
                >
                  {vaultError}
                </div>
              )}

              <div className="flex items-center gap-2">
                <input
                  type="text"
                  aria-label="New secret name"
                  value={newSecretName}
                  onChange={(e) => setNewSecretName(e.target.value)}
                  placeholder={t("env.vault.secretNamePlaceholder")}
                  className="radome-input w-1/3 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono text-xs text-slate-100"
                />
                <input
                  type="password"
                  aria-label="New secret value"
                  value={newSecretValue}
                  onChange={(e) => setNewSecretValue(e.target.value)}
                  placeholder={t("env.vault.secretValuePlaceholder")}
                  className="radome-input flex-1 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono text-xs text-slate-100"
                />
                <button
                  type="button"
                  onClick={() => void handleAddSecret()}
                  className="whitespace-nowrap rounded bg-[#22D3EE] px-3 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300"
                >
                  {t("common.save")}
                </button>
              </div>

              <div className="space-y-2">
                {vaultSecrets.map((secret) => {
                  const revealed = revealedSecrets[secret.name];
                  return (
                    <div
                      key={secret.name}
                      className="flex items-center justify-between gap-2 rounded border border-[#1F2B42] bg-[#141E33]/50 px-3 py-2"
                    >
                      <div className="min-w-0">
                        <div className="font-mono font-semibold text-slate-100">{secret.name}</div>
                        <div className="truncate font-mono text-[13px] text-slate-400">
                          {revealed !== undefined ? revealed : secret.maskedPreview}
                        </div>
                      </div>
                      <div className="flex shrink-0 items-center gap-1.5">
                        <button
                          type="button"
                          onClick={() => void toggleRevealSecret(secret.name)}
                          className="whitespace-nowrap rounded border border-[#1F2B42] px-2 py-1 text-[13px] text-slate-200 hover:bg-[#1B2840]"
                        >
                          {revealed !== undefined ? t("env.vault.hide") : t("env.vault.reveal")}
                        </button>
                        <button
                          type="button"
                          onClick={() => void removeVaultSecret(secret.name)}
                          className="whitespace-nowrap rounded px-2 py-1 text-[13px] text-rose-300 hover:bg-rose-950/60"
                        >
                          {t("common.delete")}
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          )}

          {tab === "team" && (
            <div className="space-y-4">
              <div className="text-[13px] text-slate-400">{t("env.team.note")}</div>

              {teamError && (
                <div
                  role="alert"
                  className="rounded border border-rose-800 bg-rose-950/50 p-2 text-rose-200"
                >
                  {teamError}
                </div>
              )}

              <div className="space-y-2.5 rounded border border-[#1F2B42] bg-[#141E33]/50 p-3">
                <div className="flex items-center justify-between">
                  <span className="font-semibold text-slate-100">
                    {t("env.team.policyHeading")}
                  </span>
                  <button
                    type="button"
                    onClick={() => void handleSaveTeamPolicy()}
                    className="whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-3 py-1 font-medium text-slate-100 hover:border-[#22D3EE]/60"
                  >
                    {t("env.team.savePolicy")}
                  </button>
                </div>
                {teamSavedMsg && (
                  <div className="font-mono text-[13px] text-emerald-300">{teamSavedMsg}</div>
                )}
                <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                  <label className="flex flex-col gap-1">
                    <span className="text-[13px] text-slate-400">{t("env.team.teamName")}</span>
                    <input
                      type="text"
                      aria-label="Team name"
                      value={policyDraft.teamName}
                      onChange={(e) =>
                        setPolicyDraft({ ...policyDraft, teamName: e.target.value })
                      }
                      className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 text-slate-100"
                    />
                  </label>
                  <label className="flex flex-col gap-1">
                    <span className="text-[13px] text-slate-400">{t("env.team.organization")}</span>
                    <input
                      type="text"
                      aria-label="Team organization"
                      value={policyDraft.organization}
                      onChange={(e) =>
                        setPolicyDraft({ ...policyDraft, organization: e.target.value })
                      }
                      className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 text-slate-100"
                    />
                  </label>
                  <label className="flex flex-col gap-1">
                    <span className="text-[13px] text-slate-400">{t("env.team.aiPolicy")}</span>
                    <select
                      aria-label="Team AI Policy"
                      value={policyDraft.aiPolicy}
                      onChange={(e) =>
                        setPolicyDraft({
                          ...policyDraft,
                          aiPolicy: e.target.value as WorkspaceAiPolicy,
                        })
                      }
                      className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono text-slate-100"
                    >
                      <option value="disabled">disabled</option>
                      <option value="local_only">local_only</option>
                      <option value="cloud_allowed">cloud_allowed</option>
                    </select>
                  </label>
                  <label className="flex items-center gap-2 self-end pb-1 text-slate-200">
                    <input
                      type="checkbox"
                      aria-label="Require confirmation before mutating Production requests"
                      checked={policyDraft.requireProdConfirmation}
                      onChange={(e) =>
                        setPolicyDraft({
                          ...policyDraft,
                          requireProdConfirmation: e.target.checked,
                        })
                      }
                      className="accent-rose-500"
                    />
                    <span>{t("env.team.prodGuard")}</span>
                  </label>
                </div>
                <label className="flex flex-col gap-1">
                  <span className="text-[13px] text-slate-400">{t("env.team.notes")}</span>
                  <textarea
                    aria-label="Shared team notes"
                    rows={2}
                    value={policyDraft.sharedNotes}
                    onChange={(e) =>
                      setPolicyDraft({ ...policyDraft, sharedNotes: e.target.value })
                    }
                    className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] p-2 font-mono text-[13px] text-slate-100"
                  />
                </label>
              </div>

              <div className="space-y-2.5 rounded border border-[#1F2B42] bg-[#141E33]/50 p-3">
                <div className="font-semibold text-slate-100">{t("env.team.exportHeading")}</div>
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <label className="flex items-center gap-2 text-slate-200">
                    <input
                      type="checkbox"
                      aria-label="Include encrypted secrets.vault.enc"
                      checked={includeEncryptedVault}
                      onChange={(e) => setIncludeEncryptedVault(e.target.checked)}
                      className="accent-[#22D3EE]"
                    />
                    <span>{t("env.team.includeVault")}</span>
                  </label>
                  <button
                    type="button"
                    onClick={() => void runExportTeamBundle(includeEncryptedVault)}
                    className="whitespace-nowrap rounded bg-[#22D3EE] px-3 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300"
                  >
                    {t("env.team.exportBtn")}
                  </button>
                </div>
                {lastTeamBundleExport && (
                  <div
                    data-testid="team-bundle-export-result"
                    className="space-y-1.5 rounded border border-emerald-800/60 bg-[#0B1120] p-2.5 font-mono text-[13px]"
                  >
                    <div className="text-emerald-300">
                      {t("env.team.exportSummary", {
                        reqs: lastTeamBundleExport.requestCount,
                        envs: lastTeamBundleExport.environmentCount,
                        redacted: lastTeamBundleExport.redactedSecretCount,
                        vault: lastTeamBundleExport.includesEncryptedVault
                          ? t("env.team.included")
                          : t("env.team.excluded"),
                      })}
                    </div>
                    <pre className="max-h-32 overflow-auto text-[12px] text-slate-300">
                      {lastTeamBundleExport.bundleJson}
                    </pre>
                  </div>
                )}
              </div>

              <div className="space-y-2 rounded border border-[#1F2B42] bg-[#141E33]/50 p-3">
                <div className="font-semibold text-slate-100">{t("env.team.importHeading")}</div>
                <textarea
                  aria-label="Team bundle JSON"
                  rows={3}
                  value={importBundleJson}
                  onChange={(e) => setImportBundleJson(e.target.value)}
                  placeholder={t("env.team.importPlaceholder")}
                  className="radome-input w-full rounded border border-[#1F2B42] bg-[#0B1120] p-2 font-mono text-[13px] text-slate-100"
                />
                <div className="flex items-center justify-between gap-2">
                  <label className="flex items-center gap-2 text-slate-300">
                    <input
                      type="checkbox"
                      checked={overwriteExisting}
                      onChange={(e) => setOverwriteExisting(e.target.checked)}
                      className="accent-[#22D3EE]"
                    />
                    <span>{t("env.team.overwrite")}</span>
                  </label>
                  <button
                    type="button"
                    disabled={!importBundleJson.trim()}
                    onClick={() => void runImportTeamBundle(importBundleJson, overwriteExisting)}
                    className="whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-3 py-1.5 font-medium text-slate-100 hover:border-[#22D3EE]/60 disabled:opacity-40"
                  >
                    {t("env.team.importBtn")}
                  </button>
                </div>
                {lastTeamBundleImport && (
                  <div
                    data-testid="team-bundle-import-result"
                    className="rounded border border-emerald-800/60 bg-emerald-950/30 p-2 font-mono text-[13px] text-emerald-200"
                  >
                    {t("env.team.importSummary", {
                      reqs: lastTeamBundleImport.requestsImported,
                      envs: lastTeamBundleImport.environmentsImported,
                      vault: lastTeamBundleImport.encryptedVaultImported
                        ? t("env.team.vaultImported")
                        : t("env.team.vaultSkipped"),
                    })}
                  </div>
                )}
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
