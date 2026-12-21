import { useEffect, useState } from "react";
import { isProductionEnvName } from "../lib/responseUtils";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type { TeamPolicyDto, WorkspaceAiPolicy } from "../lib/types";

type DrawerTab = "env" | "vault" | "team";

function envPillClasses(name: string, isProd: boolean, active: boolean): string {
  const lower = name.toLowerCase();
  if (isProd || isProductionEnvName(name)) {
    return active
      ? "bg-rose-600 text-white ring-1 ring-rose-400"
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
    : "bg-[#131D33] text-slate-300 hover:bg-[#1E293B]";
}

export function EnvironmentVaultDrawer() {
  const {
    envDrawerOpen,
    setEnvDrawerOpen,
    activeEnv,
    setActiveEnv,
    environments,
    envVariables,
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

  const [tab, setTab] = useState<DrawerTab>("env");
  const [newEnvName, setNewEnvName] = useState("");
  const [newEnvProd, setNewEnvProd] = useState(false);
  const [envSaveStatus, setEnvSaveStatus] = useState<string | null>(null);

  // Vault state
  const [newSecretName, setNewSecretName] = useState("");
  const [newSecretValue, setNewSecretValue] = useState("");
  const [vaultPassphrase, setVaultPassphrase] = useState("");
  const [showRotate, setShowRotate] = useState(false);
  const [currentPass, setCurrentPass] = useState("");
  const [nextPass, setNextPass] = useState("");
  const [vaultStatusMsg, setVaultStatusMsg] = useState<string | null>(null);

  // Team state
  const [policyDraft, setPolicyDraft] = useState<TeamPolicyDto>(teamPolicy);
  const [includeEncryptedVault, setIncludeEncryptedVault] = useState(true);
  const [importBundleJson, setImportBundleJson] = useState("");
  const [overwriteExisting, setOverwriteExisting] = useState(false);
  const [teamSavedMsg, setTeamSavedMsg] = useState<string | null>(null);

  useEffect(() => {
    setPolicyDraft(teamPolicy);
  }, [teamPolicy]);

  useEffect(() => {
    if (envDrawerOpen) {
      void refreshVaultSecrets();
      void refreshVaultStatus();
      void refreshTeamPolicy();
    }
  }, [envDrawerOpen, refreshVaultSecrets, refreshVaultStatus, refreshTeamPolicy]);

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
  for (const layer of ["base", activeEnv]) {
    for (const v of envVariables) {
      if (v.enabled && v.layer === layer && v.key.trim()) {
        resolvedPreview.set(v.key.trim(), { value: v.value, source: layer });
      }
    }
  }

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
    setEnvSaveStatus(`Saved environments/${activeEnv}.yaml`);
    setTimeout(() => setEnvSaveStatus(null), 2000);
  };

  const handleUnlockVault = async () => {
    if (!vaultPassphrase.trim()) return;
    const ok = await unlockOrInitVault(vaultPassphrase);
    if (ok) {
      setVaultPassphrase("");
      setVaultStatusMsg("Encrypted vault unlocked.");
    }
  };

  const handleRotatePassphrase = async () => {
    const ok = await rotateVaultPassphrase(currentPass, nextPass);
    if (ok) {
      setCurrentPass("");
      setNextPass("");
      setShowRotate(false);
      setVaultStatusMsg("Vault passphrase rotated & re-encrypted.");
    }
  };

  const handleSaveTeamPolicy = async () => {
    await updateTeamPolicy(policyDraft);
    setTeamSavedMsg("Saved .radome/team-policy.yaml");
    setTimeout(() => setTeamSavedMsg(null), 2000);
  };

  const isVaultUnlocked = vaultStatus ? vaultStatus.unlocked : true;

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Environments and Vault Secrets"
      className="fixed inset-0 z-40 flex justify-end bg-[#0B1120]/70 backdrop-blur-xs"
      onClick={() => setEnvDrawerOpen(false)}
    >
      <div
        className="flex h-full w-full max-w-2xl flex-col border-l border-[#24324E] bg-[#0F172A] text-slate-100 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[#24324E] bg-[#131D33] px-4 py-3">
          <div>
            <h2 className="text-sm font-semibold text-slate-100">
              Environments, Encrypted Vault &amp; Team Sharing
            </h2>
            <p className="text-[11px] text-slate-400">
              Precedence: base &lt; {activeEnv} &lt; folder override &lt; runtime ephemeral
            </p>
          </div>
          <button
            type="button"
            onClick={() => setEnvDrawerOpen(false)}
            className="rounded border border-[#24324E] px-2.5 py-1 text-xs text-slate-300 hover:bg-[#1E293B]"
          >
            Close
          </button>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[#24324E] px-4 py-2 text-xs">
          <div className="flex gap-1.5">
            <button
              type="button"
              aria-pressed={tab === "env"}
              onClick={() => setTab("env")}
              className={`rounded px-2.5 py-1 font-medium ${
                tab === "env"
                  ? "bg-[#22D3EE]/20 text-[#22D3EE] ring-1 ring-[#22D3EE]/50"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              Environments ({environments.length})
            </button>
            <button
              type="button"
              aria-pressed={tab === "vault"}
              onClick={() => setTab("vault")}
              className={`rounded px-2.5 py-1 font-medium ${
                tab === "vault"
                  ? "bg-[#22D3EE]/20 text-[#22D3EE] ring-1 ring-[#22D3EE]/50"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              Vault Secrets ({vaultSecrets.length})
            </button>
            <button
              type="button"
              aria-pressed={tab === "team"}
              onClick={() => setTab("team")}
              className={`rounded px-2.5 py-1 font-medium ${
                tab === "team"
                  ? "bg-[#6366F1]/25 text-indigo-200 ring-1 ring-[#6366F1]/50"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              Team &amp; Sharing
            </button>
          </div>
          <div className="flex flex-wrap items-center gap-1">
            {environments.map((env) => (
              <button
                key={env.name}
                type="button"
                aria-pressed={activeEnv === env.name}
                onClick={() => setActiveEnv(env.name)}
                className={`rounded px-2 py-0.5 font-mono text-[11px] ${envPillClasses(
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
              {/* Create new custom environment */}
              <div className="flex flex-wrap items-center gap-2 rounded-lg border border-[#24324E] bg-[#131D33]/60 p-2.5">
                <input
                  type="text"
                  aria-label="New environment name"
                  value={newEnvName}
                  onChange={(e) => setNewEnvName(e.target.value)}
                  placeholder="New env name (e.g. qa, eu-prod)"
                  className="min-w-0 flex-1 rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 font-mono text-xs text-slate-100"
                />
                <label className="flex items-center gap-1.5 text-[11px] text-rose-300">
                  <input
                    type="checkbox"
                    aria-label="Mark new environment as production"
                    checked={newEnvProd}
                    onChange={(e) => setNewEnvProd(e.target.checked)}
                    className="accent-rose-500"
                  />
                  Production
                </label>
                <button
                  type="button"
                  onClick={() => void handleCreateEnv()}
                  className="rounded bg-[#22D3EE] px-2.5 py-1 font-semibold text-[#0B1120] hover:bg-cyan-300"
                >
                  + Create Env
                </button>
              </div>

              <div className="space-y-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <span className="font-medium text-slate-200">
                      Layer:{" "}
                      <span className="font-mono text-[#22D3EE]">{activeEnv}</span>
                    </span>
                    <label className="flex items-center gap-1 rounded border border-[#24324E] bg-[#0B1120] px-2 py-0.5 text-[11px] text-slate-300">
                      <input
                        type="checkbox"
                        aria-label="Toggle production guard for environment"
                        checked={activeIsProd}
                        onChange={() => void toggleEnvironmentProduction(activeEnv)}
                        className="accent-rose-500"
                      />
                      <span>isProduction</span>
                    </label>
                  </div>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => addEnvVariable(activeEnv)}
                      className="rounded border border-[#24324E] px-2 py-0.5 text-[11px] text-slate-200 hover:bg-[#1E293B]"
                    >
                      + Add Variable
                    </button>
                    <button
                      type="button"
                      onClick={() => void handlePersistEnv()}
                      className="rounded bg-[#6366F1] px-2.5 py-0.5 text-[11px] font-medium text-white hover:bg-indigo-500"
                    >
                      Save YAML
                    </button>
                    {activeEnv !== "base" && (
                      <button
                        type="button"
                        onClick={() => void removeEnvironment(activeEnv)}
                        className="rounded px-2 py-0.5 text-[11px] text-rose-300 hover:bg-rose-950/60"
                      >
                        Delete Env
                      </button>
                    )}
                  </div>
                </div>
                {envSaveStatus && (
                  <div className="font-mono text-[11px] text-emerald-300">{envSaveStatus}</div>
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
                        className="w-1/3 rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 font-mono text-xs text-slate-100"
                      />
                      <input
                        type="text"
                        aria-label="Variable value"
                        value={v.value}
                        onChange={(e) => updateEnvVariable(v.id, { value: e.target.value })}
                        placeholder="value"
                        className="flex-1 rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 font-mono text-xs text-slate-100"
                      />
                      <button
                        type="button"
                        onClick={() => removeEnvVariable(v.id)}
                        className="rounded px-2 py-1 text-slate-400 hover:bg-[#1E293B] hover:text-slate-200"
                      >
                        Remove
                      </button>
                    </div>
                  ))}
              </div>

              <div className="rounded-lg border border-[#24324E] bg-[#0B1120]/70 p-3">
                <div className="mb-2 text-[11px] font-semibold uppercase tracking-wide text-slate-400">
                  Effective Merged Preview ({`{{ env.* }}`})
                </div>
                <div className="space-y-1 font-mono text-[11px]">
                  {Array.from(resolvedPreview.entries()).map(([k, meta]) => (
                    <div key={k} className="flex items-center justify-between gap-2">
                      <span className="text-[#22D3EE]">{k}</span>
                      <span className="truncate text-slate-200">{meta.value}</span>
                      <span className="shrink-0 rounded bg-[#131D33] px-1.5 py-0.5 text-[10px] text-slate-400">
                        {meta.source}
                      </span>
                    </div>
                  ))}
                </div>
              </div>
            </div>
          )}

          {tab === "vault" && (
            <div className="space-y-4">
              {/* Encrypted Vault Status & Passphrase Controls */}
              <div
                data-testid="vault-status-card"
                className={`space-y-2.5 rounded-lg border p-3 ${
                  isVaultUnlocked
                    ? "border-emerald-800/70 bg-emerald-950/25"
                    : "border-amber-700/70 bg-amber-950/25"
                }`}
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <span
                      data-testid="vault-lock-state"
                      className={`rounded-full px-2 py-0.5 font-mono text-[10px] font-bold uppercase ${
                        isVaultUnlocked
                          ? "bg-emerald-500/20 text-emerald-300 ring-1 ring-emerald-500/50"
                          : "bg-amber-500/20 text-amber-300 ring-1 ring-amber-500/50"
                      }`}
                    >
                      {isVaultUnlocked ? "Unlocked" : "Locked"}
                    </span>
                    <span className="font-mono text-[11px] text-slate-200">
                      {vaultStatus?.vaultPath ?? ".radome/secrets.vault.enc"}
                    </span>
                  </div>
                  <span className="rounded bg-[#131D33] px-2 py-0.5 font-mono text-[10px] text-cyan-300">
                    {vaultStatus?.kdfSummary ?? "Argon2id + XChaCha20-Poly1305"}
                  </span>
                </div>

                <div className="text-[11px] text-slate-300">
                  Secrets are encrypted at rest with Argon2id + XChaCha20-Poly1305 and zeroized on lock — never written to plaintext Git YAML or browser storage. Reference via{" "}
                  <code className="font-mono text-cyan-300">{`{{ secret.NAME }}`}</code>.
                </div>

                <div className="flex flex-wrap items-center gap-2">
                  {!isVaultUnlocked ? (
                    <>
                      <input
                        type="password"
                        aria-label="Vault passphrase"
                        value={vaultPassphrase}
                        onChange={(e) => setVaultPassphrase(e.target.value)}
                        placeholder={
                          vaultStatus?.exists
                            ? "Enter passphrase to unlock vault..."
                            : "Create passphrase to initialize vault..."
                        }
                        className="min-w-0 flex-1 rounded border border-[#24324E] bg-[#0B1120] px-2.5 py-1.5 font-mono text-xs text-slate-100"
                      />
                      <button
                        type="button"
                        onClick={() => void handleUnlockVault()}
                        className="rounded bg-[#22D3EE] px-3 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300"
                      >
                        {vaultStatus?.exists ? "Unlock Vault" : "Initialize Vault"}
                      </button>
                    </>
                  ) : (
                    <>
                      <button
                        type="button"
                        onClick={() => void lockVault()}
                        className="rounded border border-amber-700/80 bg-amber-950/50 px-3 py-1 font-medium text-amber-200 hover:bg-amber-900/50"
                      >
                        Lock Vault
                      </button>
                      <button
                        type="button"
                        onClick={() => setShowRotate((v) => !v)}
                        className="rounded border border-[#24324E] bg-[#131D33] px-3 py-1 text-slate-200 hover:bg-[#1E293B]"
                      >
                        Rotate Passphrase
                      </button>
                    </>
                  )}
                </div>

                {showRotate && isVaultUnlocked && (
                  <div className="grid grid-cols-1 gap-2 rounded border border-[#24324E] bg-[#0B1120] p-2.5 sm:grid-cols-3">
                    <input
                      type="password"
                      aria-label="Current vault passphrase"
                      value={currentPass}
                      onChange={(e) => setCurrentPass(e.target.value)}
                      placeholder="Current passphrase"
                      className="rounded border border-[#24324E] bg-[#131D33] px-2 py-1 font-mono"
                    />
                    <input
                      type="password"
                      aria-label="New vault passphrase"
                      value={nextPass}
                      onChange={(e) => setNextPass(e.target.value)}
                      placeholder="New passphrase (8+ chars)"
                      className="rounded border border-[#24324E] bg-[#131D33] px-2 py-1 font-mono"
                    />
                    <button
                      type="button"
                      onClick={() => void handleRotatePassphrase()}
                      className="rounded bg-[#6366F1] px-2.5 py-1 font-medium text-white hover:bg-indigo-500"
                    >
                      Re-Encrypt Vault
                    </button>
                  </div>
                )}

                {vaultStatusMsg && (
                  <div className="font-mono text-[11px] text-emerald-300">{vaultStatusMsg}</div>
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
                  placeholder="SECRET_NAME"
                  className="w-1/3 rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono text-xs text-slate-100"
                />
                <input
                  type="password"
                  aria-label="New secret value"
                  value={newSecretValue}
                  onChange={(e) => setNewSecretValue(e.target.value)}
                  placeholder="Secret value"
                  className="flex-1 rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono text-xs text-slate-100"
                />
                <button
                  type="button"
                  onClick={() => void handleAddSecret()}
                  className="rounded bg-[#22D3EE] px-3 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300"
                >
                  Save
                </button>
              </div>

              <div className="space-y-2">
                {vaultSecrets.map((secret) => {
                  const revealed = revealedSecrets[secret.name];
                  return (
                    <div
                      key={secret.name}
                      className="flex items-center justify-between gap-2 rounded-lg border border-[#24324E] bg-[#131D33]/70 px-3 py-2"
                    >
                      <div className="min-w-0">
                        <div className="font-mono font-semibold text-slate-100">{secret.name}</div>
                        <div className="truncate font-mono text-[11px] text-slate-400">
                          {revealed !== undefined ? revealed : secret.maskedPreview}
                        </div>
                      </div>
                      <div className="flex shrink-0 items-center gap-1.5">
                        <button
                          type="button"
                          onClick={() => void toggleRevealSecret(secret.name)}
                          className="rounded border border-[#24324E] px-2 py-1 text-[11px] text-slate-200 hover:bg-[#1E293B]"
                        >
                          {revealed !== undefined ? "Hide" : "Reveal"}
                        </button>
                        <button
                          type="button"
                          onClick={() => void removeVaultSecret(secret.name)}
                          className="rounded px-2 py-1 text-[11px] text-rose-300 hover:bg-rose-950/60"
                        >
                          Delete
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
              <div className="rounded-lg border border-cyan-800/60 bg-cyan-950/25 p-3 text-[11px] text-cyan-100">
                <strong>Zero Plaintext Secrets Guarantee:</strong> Team bundles export workspace YAML, `.radome/team-policy.yaml`, collections, and environments with `$secret:` placeholders only — optionally attaching the already-encrypted `.radome/secrets.vault.enc` ciphertext.
              </div>

              {teamError && (
                <div
                  role="alert"
                  className="rounded border border-rose-800 bg-rose-950/50 p-2 text-rose-200"
                >
                  {teamError}
                </div>
              )}

              {/* Team Policy Editor */}
              <div className="space-y-2.5 rounded-lg border border-[#24324E] bg-[#131D33]/60 p-3">
                <div className="flex items-center justify-between">
                  <span className="font-semibold text-slate-100">
                    Team Policy (`.radome/team-policy.yaml`)
                  </span>
                  <button
                    type="button"
                    onClick={() => void handleSaveTeamPolicy()}
                    className="rounded bg-[#6366F1] px-3 py-1 font-medium text-white hover:bg-indigo-500"
                  >
                    Save Policy
                  </button>
                </div>
                {teamSavedMsg && (
                  <div className="font-mono text-[11px] text-emerald-300">{teamSavedMsg}</div>
                )}
                <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                  <label className="flex flex-col gap-1">
                    <span className="text-[11px] text-slate-400">Team Name</span>
                    <input
                      type="text"
                      aria-label="Team name"
                      value={policyDraft.teamName}
                      onChange={(e) =>
                        setPolicyDraft({ ...policyDraft, teamName: e.target.value })
                      }
                      className="rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 text-slate-100"
                    />
                  </label>
                  <label className="flex flex-col gap-1">
                    <span className="text-[11px] text-slate-400">Organization</span>
                    <input
                      type="text"
                      aria-label="Team organization"
                      value={policyDraft.organization}
                      onChange={(e) =>
                        setPolicyDraft({ ...policyDraft, organization: e.target.value })
                      }
                      className="rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 text-slate-100"
                    />
                  </label>
                  <label className="flex flex-col gap-1">
                    <span className="text-[11px] text-slate-400">AI Policy Floor</span>
                    <select
                      aria-label="Team AI Policy"
                      value={policyDraft.aiPolicy}
                      onChange={(e) =>
                        setPolicyDraft({
                          ...policyDraft,
                          aiPolicy: e.target.value as WorkspaceAiPolicy,
                        })
                      }
                      className="rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 font-mono text-slate-100"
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
                    <span>Require Production Confirmation Guard</span>
                  </label>
                </div>
                <label className="flex flex-col gap-1">
                  <span className="text-[11px] text-slate-400">Shared Team Notes</span>
                  <textarea
                    aria-label="Shared team notes"
                    rows={2}
                    value={policyDraft.sharedNotes}
                    onChange={(e) =>
                      setPolicyDraft({ ...policyDraft, sharedNotes: e.target.value })
                    }
                    className="rounded border border-[#24324E] bg-[#0B1120] p-2 font-mono text-[11px] text-slate-100"
                  />
                </label>
              </div>

              {/* Export Team Bundle */}
              <div className="space-y-2.5 rounded-lg border border-[#24324E] bg-[#131D33]/60 p-3">
                <div className="font-semibold text-slate-100">Export Shareable Team Bundle</div>
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <label className="flex items-center gap-2 text-slate-200">
                    <input
                      type="checkbox"
                      aria-label="Include encrypted secrets.vault.enc"
                      checked={includeEncryptedVault}
                      onChange={(e) => setIncludeEncryptedVault(e.target.checked)}
                      className="accent-[#22D3EE]"
                    />
                    <span>Include encrypted `secrets.vault.enc` (ciphertext only)</span>
                  </label>
                  <button
                    type="button"
                    onClick={() => void runExportTeamBundle(includeEncryptedVault)}
                    className="rounded bg-[#22D3EE] px-3 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300"
                  >
                    Export Team Bundle
                  </button>
                </div>
                {lastTeamBundleExport && (
                  <div
                    data-testid="team-bundle-export-result"
                    className="space-y-1.5 rounded border border-emerald-800/60 bg-[#0B1120] p-2.5 font-mono text-[11px]"
                  >
                    <div className="text-emerald-300">
                      Exported {lastTeamBundleExport.requestCount} req(s),{" "}
                      {lastTeamBundleExport.environmentCount} env(s),{" "}
                      {lastTeamBundleExport.redactedSecretCount} secret(s) redacted | Encrypted Vault:{" "}
                      {lastTeamBundleExport.includesEncryptedVault ? "INCLUDED" : "EXCLUDED"}
                    </div>
                    <pre className="max-h-32 overflow-auto text-[10px] text-slate-300">
                      {lastTeamBundleExport.bundleJson}
                    </pre>
                  </div>
                )}
              </div>

              {/* Import Team Bundle */}
              <div className="space-y-2 rounded-lg border border-[#24324E] bg-[#131D33]/60 p-3">
                <div className="font-semibold text-slate-100">Import Team Bundle</div>
                <textarea
                  aria-label="Team bundle JSON"
                  rows={3}
                  value={importBundleJson}
                  onChange={(e) => setImportBundleJson(e.target.value)}
                  placeholder="Paste exported Radome Team Bundle JSON..."
                  className="w-full rounded border border-[#24324E] bg-[#0B1120] p-2 font-mono text-[11px] text-slate-100"
                />
                <div className="flex items-center justify-between gap-2">
                  <label className="flex items-center gap-2 text-slate-300">
                    <input
                      type="checkbox"
                      checked={overwriteExisting}
                      onChange={(e) => setOverwriteExisting(e.target.checked)}
                      className="accent-[#6366F1]"
                    />
                    <span>Overwrite existing files</span>
                  </label>
                  <button
                    type="button"
                    disabled={!importBundleJson.trim()}
                    onClick={() => void runImportTeamBundle(importBundleJson, overwriteExisting)}
                    className="rounded bg-[#6366F1] px-3 py-1.5 font-medium text-white hover:bg-indigo-500 disabled:opacity-40"
                  >
                    Import Team Bundle
                  </button>
                </div>
                {lastTeamBundleImport && (
                  <div
                    data-testid="team-bundle-import-result"
                    className="rounded border border-emerald-800/60 bg-emerald-950/30 p-2 font-mono text-[11px] text-emerald-200"
                  >
                    Imported {lastTeamBundleImport.requestsImported} req(s),{" "}
                    {lastTeamBundleImport.environmentsImported} env(s), vault:{" "}
                    {lastTeamBundleImport.encryptedVaultImported ? "imported" : "skipped"}.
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
