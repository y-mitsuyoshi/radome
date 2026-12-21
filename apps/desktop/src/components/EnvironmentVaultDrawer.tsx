import { useEffect, useMemo, useState } from "react";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type { EnvironmentLayerName } from "../lib/types";

const ENV_LAYERS: EnvironmentLayerName[] = ["base", "dev", "staging", "prod"];
const DEFAULT_TEAM_VAULT_PATH = ".radome/secrets.vault.enc";

type DrawerTab = "env" | "vault" | "team" | "share";

export function EnvironmentVaultDrawer() {
  const {
    envDrawerOpen,
    setEnvDrawerOpen,
    activeEnv,
    environments,
    setActiveEnv,
    loadEnvironments,
    saveEnvLayer,
    addEnvironment,
    envVariables,
    envDirty,
    envBusy,
    envError,
    addEnvVariable,
    updateEnvVariable,
    removeEnvVariable,
    vaultSecrets,
    revealedSecrets,
    vaultError,
    refreshVaultSecrets,
    saveVaultSecret,
    toggleRevealSecret,
    removeVaultSecret,
    teamVault,
    teamVaultSecrets,
    teamVaultError,
    refreshTeamVault,
    createTeamVault,
    unlockTeamVault,
    lockTeamVault,
    saveTeamVaultSecret,
    removeTeamVaultSecret,
    bundleBusy,
    bundleMessage,
    bundleError,
    exportBundle,
    importBundle,
  } = useWorkspaceStore();

  const [tab, setTab] = useState<DrawerTab>("env");
  const [editLayer, setEditLayer] = useState<EnvironmentLayerName>(activeEnv);
  const [newEnvName, setNewEnvName] = useState("");
  const [newSecretName, setNewSecretName] = useState("");
  const [newSecretValue, setNewSecretValue] = useState("");
  const [teamPassphrase, setTeamPassphrase] = useState("");
  const [newTeamSecretName, setNewTeamSecretName] = useState("");
  const [newTeamSecretValue, setNewTeamSecretValue] = useState("");
  const [exportPath, setExportPath] = useState("");
  const [exportIncludeVault, setExportIncludeVault] = useState(false);
  const [importPath, setImportPath] = useState("");
  const [importIncludeVault, setImportIncludeVault] = useState(false);
  const [importOverwriteVault, setImportOverwriteVault] = useState(false);

  useEffect(() => {
    if (envDrawerOpen) {
      void refreshVaultSecrets();
      void refreshTeamVault();
    }
  }, [envDrawerOpen, refreshVaultSecrets, refreshTeamVault]);

  useEffect(() => {
    setEditLayer(activeEnv);
  }, [activeEnv]);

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

  const layerNames = useMemo(() => {
    const names: string[] = [];
    const add = (rawName: string) => {
      const name = rawName.trim();
      if (name && !names.includes(name)) {
        names.push(name);
      }
    };
    if (environments.length > 0) {
      for (const environment of environments) {
        add(environment.name);
      }
    } else {
      for (const layer of ENV_LAYERS) {
        add(layer);
      }
    }
    add(activeEnv);
    add(editLayer);
    for (const variable of envVariables) {
      add(variable.layer);
    }
    return names;
  }, [environments, activeEnv, editLayer, envVariables]);

  if (!envDrawerOpen) {
    return null;
  }

  const resolvedPreview = new Map<string, { value: string; source: EnvironmentLayerName }>();
  for (const layer of ["base", activeEnv] as EnvironmentLayerName[]) {
    for (const v of envVariables) {
      if (v.enabled && v.layer === layer && v.key.trim()) {
        resolvedPreview.set(v.key.trim(), { value: v.value, source: layer });
      }
    }
  }

  const rowsForLayer = envVariables.filter((v) => v.layer === editLayer);

  const handleAddSecret = async () => {
    if (!newSecretName.trim() || !newSecretValue) {
      return;
    }
    await saveVaultSecret(newSecretName.trim(), newSecretValue);
    setNewSecretName("");
    setNewSecretValue("");
  };

  const handleAddEnvironment = async () => {
    const name = newEnvName.trim();
    if (!name) {
      return;
    }
    await addEnvironment(name);
    if (useWorkspaceStore.getState().envError === null) {
      setNewEnvName("");
      setEditLayer(name);
    }
  };

  const handleCreateTeamVault = async () => {
    if (!teamPassphrase) {
      return;
    }
    await createTeamVault(teamPassphrase);
    setTeamPassphrase("");
  };

  const handleUnlockTeamVault = async () => {
    if (!teamPassphrase) {
      return;
    }
    await unlockTeamVault(teamPassphrase);
    setTeamPassphrase("");
  };

  const handleAddTeamSecret = async () => {
    if (!newTeamSecretName.trim() || !newTeamSecretValue) {
      return;
    }
    await saveTeamVaultSecret(newTeamSecretName.trim(), newTeamSecretValue);
    setNewTeamSecretName("");
    setNewTeamSecretValue("");
  };

  const handleExportBundle = async () => {
    const target = exportPath.trim();
    if (!target) {
      return;
    }
    await exportBundle(target, exportIncludeVault);
  };

  const handleImportBundle = async () => {
    const source = importPath.trim();
    if (!source) {
      return;
    }
    await importBundle(source, importIncludeVault, importOverwriteVault);
  };

  const tabButtonClass = (active: boolean): string =>
    `rounded px-2.5 py-1 ${
      active ? "bg-zinc-800 text-white" : "text-zinc-400 hover:text-zinc-200"
    }`;

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Environments, Vault & Team Sharing"
      className="fixed inset-0 z-40 flex justify-end bg-black/60"
      onClick={() => setEnvDrawerOpen(false)}
    >
      <div
        className="flex h-full w-full max-w-2xl flex-col border-l border-zinc-800 bg-zinc-950 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-zinc-800 px-4 py-3">
          <div>
            <h2 className="text-sm font-semibold text-zinc-100">
              Environments, Vault & Team Sharing
            </h2>
            <p className="text-[11px] text-zinc-400">
              Precedence: base &lt; {activeEnv} &lt; folder override &lt; runtime ephemeral
            </p>
          </div>
          <button
            type="button"
            onClick={() => setEnvDrawerOpen(false)}
            className="rounded px-2 py-1 text-xs text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100"
          >
            Close
          </button>
        </div>

        <div className="flex items-center justify-between border-b border-zinc-800 px-4 py-2 text-xs">
          <div className="flex flex-wrap gap-2">
            <button
              type="button"
              aria-pressed={tab === "env"}
              onClick={() => setTab("env")}
              className={tabButtonClass(tab === "env")}
            >
              Environments
            </button>
            <button
              type="button"
              aria-pressed={tab === "vault"}
              onClick={() => setTab("vault")}
              className={tabButtonClass(tab === "vault")}
            >
              Vault Secrets ({vaultSecrets.length})
            </button>
            <button
              type="button"
              aria-pressed={tab === "team"}
              onClick={() => setTab("team")}
              className={tabButtonClass(tab === "team")}
            >
              Team Vault
            </button>
            <button
              type="button"
              aria-pressed={tab === "share"}
              onClick={() => setTab("share")}
              className={tabButtonClass(tab === "share")}
            >
              Team Share
            </button>
          </div>
        </div>

        <div className="min-h-0 flex-1 overflow-auto p-4 text-xs">
          {tab === "env" ? (
            <div className="space-y-4" aria-busy={envBusy}>
              <div className="grid grid-cols-1 gap-3 rounded border border-zinc-800 bg-zinc-900/40 p-3 sm:grid-cols-2">
                <label className="flex flex-col gap-1">
                  <span className="text-[11px] font-medium text-zinc-300">Active environment</span>
                  <select
                    aria-label="Active environment layer"
                    value={activeEnv}
                    disabled={envBusy}
                    onChange={(e) => void setActiveEnv(e.target.value)}
                    className="rounded border border-zinc-700 bg-zinc-950 px-2 py-1.5 font-mono text-xs text-zinc-100 disabled:opacity-50"
                  >
                    {layerNames.map((layer) => (
                      <option key={layer} value={layer}>
                        {layer}
                      </option>
                    ))}
                  </select>
                </label>
                <div className="flex flex-col gap-1">
                  <span className="text-[11px] font-medium text-zinc-300">Add environment</span>
                  <div className="flex items-center gap-1.5">
                    <input
                      type="text"
                      aria-label="New environment name"
                      value={newEnvName}
                      onChange={(e) => setNewEnvName(e.target.value)}
                      placeholder="e.g. qa"
                      className="min-w-0 flex-1 rounded border border-zinc-800 bg-zinc-900 px-2 py-1.5 font-mono text-xs"
                    />
                    <button
                      type="button"
                      disabled={envBusy || !newEnvName.trim()}
                      onClick={() => void handleAddEnvironment()}
                      className="shrink-0 rounded border border-zinc-700 px-2.5 py-1.5 text-[11px] text-zinc-200 hover:bg-zinc-800 disabled:opacity-40"
                    >
                      Add environment
                    </button>
                  </div>
                </div>
              </div>

              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="text-[11px] text-zinc-400">Edit layer:</span>
                  {layerNames.map((layer) => (
                    <button
                      key={layer}
                      type="button"
                      aria-pressed={editLayer === layer}
                      onClick={() => setEditLayer(layer)}
                      className={`rounded px-2 py-0.5 font-mono text-[11px] ${
                        editLayer === layer
                          ? "bg-indigo-600 text-white"
                          : "bg-zinc-900 text-zinc-400 hover:bg-zinc-800"
                      }`}
                    >
                      {layer}
                    </button>
                  ))}
                </div>
                <button
                  type="button"
                  disabled={envBusy}
                  onClick={() => void loadEnvironments()}
                  className="rounded border border-zinc-700 px-2 py-0.5 text-[11px] text-zinc-300 hover:bg-zinc-800 disabled:opacity-40"
                >
                  Reload
                </button>
              </div>

              {envBusy && (
                <div
                  role="status"
                  className="rounded border border-indigo-900/60 bg-indigo-950/30 p-2 text-[11px] text-indigo-200"
                >
                  Loading or saving environments…
                </div>
              )}

              {envError && (
                <div
                  role="alert"
                  data-testid="env-error"
                  className="rounded border border-rose-900 bg-rose-950/50 p-2 text-rose-200"
                >
                  {envError}
                </div>
              )}

              <div className="space-y-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="font-medium text-zinc-200">
                    Variables for layer:{" "}
                    <span className="font-mono text-indigo-400">{editLayer}</span>
                  </span>
                  <div className="flex flex-wrap items-center gap-2">
                    {envDirty && (
                      <span
                        data-testid="env-dirty-indicator"
                        role="status"
                        className="rounded bg-amber-950 px-1.5 py-0.5 text-[10px] text-amber-300"
                      >
                        Unsaved changes
                      </span>
                    )}
                    <button
                      type="button"
                      disabled={envBusy}
                      onClick={() => addEnvVariable(editLayer)}
                      className="rounded border border-zinc-700 px-2 py-0.5 text-[11px] text-zinc-200 hover:bg-zinc-800 disabled:opacity-40"
                    >
                      + Add Variable
                    </button>
                    <button
                      type="button"
                      data-testid="save-env-layer"
                      disabled={envBusy}
                      onClick={() => void saveEnvLayer(editLayer)}
                      className="rounded bg-indigo-600 px-2.5 py-0.5 text-[11px] font-medium text-white hover:bg-indigo-500 disabled:opacity-40"
                    >
                      Save layer
                    </button>
                  </div>
                </div>
                {rowsForLayer.length === 0 ? (
                  <div className="rounded border border-dashed border-zinc-800 p-3 text-[11px] text-zinc-500">
                    No variables in layer <span className="font-mono">{editLayer}</span> yet. Use
                    “+ Add Variable” then “Save layer”.
                  </div>
                ) : (
                  rowsForLayer.map((v) => (
                    <div key={v.id} className="flex items-center gap-2">
                      <input
                        type="checkbox"
                        aria-label={`Enable env variable ${v.key || v.id}`}
                        checked={v.enabled}
                        disabled={envBusy}
                        onChange={(e) => updateEnvVariable(v.id, { enabled: e.target.checked })}
                        className="accent-indigo-500"
                      />
                      <input
                        type="text"
                        aria-label="Variable key"
                        value={v.key}
                        disabled={envBusy}
                        onChange={(e) => updateEnvVariable(v.id, { key: e.target.value })}
                        placeholder="KEY"
                        className="w-1/3 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono text-xs disabled:opacity-50"
                      />
                      <input
                        type="text"
                        aria-label="Variable value"
                        value={v.value}
                        disabled={envBusy}
                        onChange={(e) => updateEnvVariable(v.id, { value: e.target.value })}
                        placeholder="value"
                        className="flex-1 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono text-xs disabled:opacity-50"
                      />
                      <button
                        type="button"
                        disabled={envBusy}
                        onClick={() => removeEnvVariable(v.id)}
                        className="rounded px-2 py-1 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200 disabled:opacity-40"
                      >
                        Remove
                      </button>
                    </div>
                  ))
                )}
              </div>

              <div className="rounded border border-zinc-800 bg-zinc-900/50 p-3">
                <div className="mb-2 text-[11px] font-semibold uppercase tracking-wide text-zinc-400">
                  Effective Merged Preview ({`{{ env.* }}`})
                </div>
                <div className="space-y-1 font-mono text-[11px]">
                  {Array.from(resolvedPreview.entries()).map(([k, meta]) => (
                    <div key={k} className="flex items-center justify-between gap-2">
                      <span className="text-indigo-300">{k}</span>
                      <span className="truncate text-zinc-200">{meta.value}</span>
                      <span className="shrink-0 rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] text-zinc-400">
                        {meta.source}
                      </span>
                    </div>
                  ))}
                </div>
              </div>
            </div>
          ) : tab === "vault" ? (
            <div className="space-y-4">
              <div className="rounded border border-emerald-900/60 bg-emerald-950/30 p-2.5 text-[11px] text-emerald-200">
                Secrets are stored in Rust-managed encrypted vault / OS keyring — never in Git YAML
                or browser storage. Reference via{" "}
                <code className="font-mono">{`{{ secret.NAME }}`}</code>.
              </div>

              {vaultError && (
                <div
                  role="alert"
                  className="rounded border border-rose-900 bg-rose-950/50 p-2 text-rose-200"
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
                  className="w-1/3 rounded border border-zinc-800 bg-zinc-900 px-2 py-1.5 font-mono text-xs"
                />
                <input
                  type="password"
                  aria-label="New secret value"
                  autoComplete="off"
                  value={newSecretValue}
                  onChange={(e) => setNewSecretValue(e.target.value)}
                  placeholder="Secret value"
                  className="flex-1 rounded border border-zinc-800 bg-zinc-900 px-2 py-1.5 font-mono text-xs"
                />
                <button
                  type="button"
                  onClick={() => void handleAddSecret()}
                  className="rounded bg-indigo-600 px-3 py-1.5 font-medium text-white hover:bg-indigo-500"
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
                      className="flex items-center justify-between gap-2 rounded border border-zinc-800 bg-zinc-900/60 px-3 py-2"
                    >
                      <div className="min-w-0">
                        <div className="font-mono font-semibold text-zinc-100">{secret.name}</div>
                        <div className="truncate font-mono text-[11px] text-zinc-400">
                          {revealed !== undefined ? revealed : secret.maskedPreview}
                        </div>
                      </div>
                      <div className="flex shrink-0 items-center gap-1.5">
                        <button
                          type="button"
                          onClick={() => void toggleRevealSecret(secret.name)}
                          className="rounded border border-zinc-700 px-2 py-1 text-[11px] text-zinc-200 hover:bg-zinc-800"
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
          ) : tab === "team" ? (
            <div className="space-y-4">
              <div className="rounded border border-zinc-800 bg-zinc-900/40 p-3">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="font-semibold text-zinc-200">Team Vault Status</span>
                  <span className="flex items-center gap-1.5 text-[11px]">
                    <span
                      data-testid="team-vault-exists"
                      className={`rounded px-1.5 py-0.5 ${
                        teamVault.exists
                          ? "bg-emerald-950 text-emerald-300"
                          : "bg-zinc-800 text-zinc-400"
                      }`}
                    >
                      {teamVault.exists ? "Vault file exists" : "No vault file"}
                    </span>
                    <span
                      data-testid="team-vault-lock-state"
                      className={`rounded px-1.5 py-0.5 ${
                        teamVault.unlocked
                          ? "bg-emerald-950 text-emerald-300"
                          : "bg-amber-950 text-amber-300"
                      }`}
                    >
                      {teamVault.unlocked ? "Unlocked" : "Locked"}
                    </span>
                  </span>
                </div>
                <div className="mt-2 font-mono text-[11px] text-zinc-400">
                  Path:{" "}
                  <span className="text-zinc-200">
                    {teamVault.path ?? DEFAULT_TEAM_VAULT_PATH}
                  </span>
                </div>
                <p className="mt-2 text-[11px] text-zinc-500">
                  Encrypted with Argon2id + XChaCha20-Poly1305. The passphrase is never stored or
                  displayed; unlocked team secrets resolve via{" "}
                  <code className="font-mono">{`{{ secret.NAME }}`}</code>.
                </p>
              </div>

              <div className="rounded border border-zinc-800 bg-zinc-900/40 p-3">
                <label className="flex flex-col gap-1">
                  <span className="text-[11px] font-medium text-zinc-300">
                    Team vault passphrase
                  </span>
                  <input
                    type="password"
                    aria-label="Team vault passphrase"
                    autoComplete="off"
                    value={teamPassphrase}
                    onChange={(e) => setTeamPassphrase(e.target.value)}
                    placeholder="Enter passphrase"
                    className="rounded border border-zinc-800 bg-zinc-900 px-2 py-1.5 font-mono text-xs"
                  />
                </label>
                <div className="mt-2 flex flex-wrap items-center gap-2">
                  <button
                    type="button"
                    disabled={!teamPassphrase}
                    onClick={() => void handleCreateTeamVault()}
                    className="rounded bg-indigo-600 px-3 py-1 font-medium text-white hover:bg-indigo-500 disabled:opacity-40"
                  >
                    Create
                  </button>
                  <button
                    type="button"
                    disabled={!teamPassphrase}
                    onClick={() => void handleUnlockTeamVault()}
                    className="rounded border border-zinc-700 px-3 py-1 text-zinc-200 hover:bg-zinc-800 disabled:opacity-40"
                  >
                    Unlock
                  </button>
                  <button
                    type="button"
                    disabled={!teamVault.unlocked}
                    onClick={() => void lockTeamVault()}
                    className="rounded border border-zinc-700 px-3 py-1 text-zinc-200 hover:bg-zinc-800 disabled:opacity-40"
                  >
                    Lock
                  </button>
                  <button
                    type="button"
                    onClick={() => void refreshTeamVault()}
                    className="ml-auto rounded border border-zinc-800 px-2 py-1 text-[11px] text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200"
                  >
                    Refresh
                  </button>
                </div>
              </div>

              {teamVaultError && (
                <div
                  role="alert"
                  data-testid="team-vault-error"
                  className="rounded border border-rose-900 bg-rose-950/50 p-2 text-rose-200"
                >
                  {teamVaultError}
                </div>
              )}

              {teamVault.unlocked ? (
                <div className="space-y-3">
                  <div className="flex items-center gap-2">
                    <input
                      type="text"
                      aria-label="New team secret name"
                      value={newTeamSecretName}
                      onChange={(e) => setNewTeamSecretName(e.target.value)}
                      placeholder="TEAM_SECRET_NAME"
                      className="w-1/3 rounded border border-zinc-800 bg-zinc-900 px-2 py-1.5 font-mono text-xs"
                    />
                    <input
                      type="password"
                      aria-label="New team secret value"
                      autoComplete="off"
                      value={newTeamSecretValue}
                      onChange={(e) => setNewTeamSecretValue(e.target.value)}
                      placeholder="Secret value"
                      className="flex-1 rounded border border-zinc-800 bg-zinc-900 px-2 py-1.5 font-mono text-xs"
                    />
                    <button
                      type="button"
                      data-testid="add-team-secret"
                      disabled={!newTeamSecretName.trim() || !newTeamSecretValue}
                      onClick={() => void handleAddTeamSecret()}
                      className="shrink-0 rounded bg-indigo-600 px-3 py-1.5 font-medium text-white hover:bg-indigo-500 disabled:opacity-40"
                    >
                      Add team secret
                    </button>
                  </div>
                  <div className="space-y-2">
                    {teamVaultSecrets.length === 0 ? (
                      <div className="rounded border border-dashed border-zinc-800 p-3 text-[11px] text-zinc-500">
                        No team secrets stored yet. Unlocked team secrets are listed masked here.
                      </div>
                    ) : (
                      teamVaultSecrets.map((secret) => (
                        <div
                          key={secret.name}
                          className="flex items-center justify-between gap-2 rounded border border-zinc-800 bg-zinc-900/60 px-3 py-2"
                        >
                          <div className="min-w-0">
                            <div className="font-mono font-semibold text-zinc-100">
                              {secret.name}
                            </div>
                            <div className="truncate font-mono text-[11px] text-zinc-400">
                              {secret.maskedPreview}
                            </div>
                          </div>
                          <button
                            type="button"
                            aria-label={`Delete team secret ${secret.name}`}
                            onClick={() => void removeTeamVaultSecret(secret.name)}
                            className="shrink-0 rounded px-2 py-1 text-[11px] text-rose-300 hover:bg-rose-950/60"
                          >
                            Delete
                          </button>
                        </div>
                      ))
                    )}
                  </div>
                </div>
              ) : (
                <div className="rounded border border-dashed border-zinc-800 p-3 text-[11px] text-zinc-500">
                  Unlock the team vault to list, add, or remove team secrets. Secret values are
                  never displayed.
                </div>
              )}
            </div>
          ) : (
            <div className="space-y-4" aria-busy={bundleBusy}>
              <div className="rounded border border-zinc-800 bg-zinc-900/40 p-3 text-[11px] text-zinc-400">
                Team bundles are Git-friendly JSON archives of workspace config, collections,
                environments, and specs. The encrypted team vault is embedded only when “include
                vault” is checked; plaintext secrets are never exported.
              </div>

              <div className="space-y-2 rounded border border-zinc-800 bg-zinc-900/40 p-3">
                <div className="font-semibold text-zinc-200">Export team bundle</div>
                <label className="flex flex-col gap-1">
                  <span className="text-[11px] text-zinc-400">Output file path</span>
                  <input
                    type="text"
                    aria-label="Bundle export path"
                    value={exportPath}
                    onChange={(e) => setExportPath(e.target.value)}
                    placeholder="./team-bundle.radome.json"
                    className="rounded border border-zinc-800 bg-zinc-900 px-2 py-1.5 font-mono text-xs"
                  />
                </label>
                <label className="flex items-center gap-2 text-zinc-300">
                  <input
                    type="checkbox"
                    aria-label="Include team vault in export"
                    checked={exportIncludeVault}
                    onChange={(e) => setExportIncludeVault(e.target.checked)}
                    className="accent-indigo-500"
                  />
                  <span>Include encrypted team vault (.radome/secrets.vault.enc)</span>
                </label>
                <button
                  type="button"
                  disabled={bundleBusy || !exportPath.trim()}
                  onClick={() => void handleExportBundle()}
                  className="rounded bg-indigo-600 px-3 py-1.5 font-medium text-white hover:bg-indigo-500 disabled:opacity-40"
                >
                  Export bundle
                </button>
              </div>

              <div className="space-y-2 rounded border border-zinc-800 bg-zinc-900/40 p-3">
                <div className="font-semibold text-zinc-200">Import team bundle</div>
                <label className="flex flex-col gap-1">
                  <span className="text-[11px] text-zinc-400">Input file path</span>
                  <input
                    type="text"
                    aria-label="Bundle import path"
                    value={importPath}
                    onChange={(e) => setImportPath(e.target.value)}
                    placeholder="./team-bundle.radome.json"
                    className="rounded border border-zinc-800 bg-zinc-900 px-2 py-1.5 font-mono text-xs"
                  />
                </label>
                <label className="flex items-center gap-2 text-zinc-300">
                  <input
                    type="checkbox"
                    aria-label="Include team vault from bundle"
                    checked={importIncludeVault}
                    onChange={(e) => setImportIncludeVault(e.target.checked)}
                    className="accent-indigo-500"
                  />
                  <span>Import encrypted team vault from bundle</span>
                </label>
                <label className="flex items-center gap-2 text-zinc-300">
                  <input
                    type="checkbox"
                    aria-label="Overwrite existing team vault"
                    checked={importOverwriteVault}
                    onChange={(e) => setImportOverwriteVault(e.target.checked)}
                    className="accent-indigo-500"
                  />
                  <span>Overwrite existing team vault (imported vault starts locked)</span>
                </label>
                <button
                  type="button"
                  disabled={bundleBusy || !importPath.trim()}
                  onClick={() => void handleImportBundle()}
                  className="rounded bg-indigo-600 px-3 py-1.5 font-medium text-white hover:bg-indigo-500 disabled:opacity-40"
                >
                  Import bundle
                </button>
              </div>

              {bundleBusy && (
                <div
                  role="status"
                  className="rounded border border-indigo-900/60 bg-indigo-950/30 p-2 text-[11px] text-indigo-200"
                >
                  Exporting or importing team bundle…
                </div>
              )}

              {bundleMessage && (
                <div
                  role="status"
                  data-testid="bundle-message"
                  className="rounded border border-emerald-900/60 bg-emerald-950/30 p-2 text-[11px] text-emerald-200"
                >
                  {bundleMessage}
                </div>
              )}

              {bundleError && (
                <div
                  role="alert"
                  data-testid="bundle-error"
                  className="rounded border border-rose-900 bg-rose-950/50 p-2 text-rose-200"
                >
                  {bundleError}
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
