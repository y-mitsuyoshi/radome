import { useEffect, useState } from "react";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type { EnvironmentLayerName } from "../lib/types";

const ENV_LAYERS: EnvironmentLayerName[] = ["base", "dev", "staging", "prod"];

export function EnvironmentVaultDrawer() {
  const {
    envDrawerOpen,
    setEnvDrawerOpen,
    activeEnv,
    setActiveEnv,
    envVariables,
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
  } = useWorkspaceStore();

  const [tab, setTab] = useState<"env" | "vault">("env");
  const [newSecretName, setNewSecretName] = useState("");
  const [newSecretValue, setNewSecretValue] = useState("");

  useEffect(() => {
    if (envDrawerOpen) {
      void refreshVaultSecrets();
    }
  }, [envDrawerOpen, refreshVaultSecrets]);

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

  const resolvedPreview = new Map<string, { value: string; source: EnvironmentLayerName }>();
  for (const layer of ["base", activeEnv] as EnvironmentLayerName[]) {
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

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Environments and Vault Secrets"
      className="fixed inset-0 z-40 flex justify-end bg-black/60"
      onClick={() => setEnvDrawerOpen(false)}
    >
      <div
        className="flex h-full w-full max-w-xl flex-col border-l border-zinc-800 bg-zinc-950 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-zinc-800 px-4 py-3">
          <div>
            <h2 className="text-sm font-semibold text-zinc-100">Environments & Vault Secrets</h2>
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
          <div className="flex gap-2">
            <button
              type="button"
              aria-pressed={tab === "env"}
              onClick={() => setTab("env")}
              className={`rounded px-2.5 py-1 ${
                tab === "env" ? "bg-zinc-800 text-white" : "text-zinc-400 hover:text-zinc-200"
              }`}
            >
              Environments
            </button>
            <button
              type="button"
              aria-pressed={tab === "vault"}
              onClick={() => setTab("vault")}
              className={`rounded px-2.5 py-1 ${
                tab === "vault" ? "bg-zinc-800 text-white" : "text-zinc-400 hover:text-zinc-200"
              }`}
            >
              Vault Secrets ({vaultSecrets.length})
            </button>
          </div>
          <div className="flex items-center gap-1">
            {ENV_LAYERS.map((layer) => (
              <button
                key={layer}
                type="button"
                aria-pressed={activeEnv === layer}
                onClick={() => setActiveEnv(layer)}
                className={`rounded px-2 py-0.5 font-mono text-[11px] ${
                  activeEnv === layer
                    ? "bg-indigo-600 text-white"
                    : "bg-zinc-900 text-zinc-400 hover:bg-zinc-800"
                }`}
              >
                {layer}
              </button>
            ))}
          </div>
        </div>

        <div className="min-h-0 flex-1 overflow-auto p-4 text-xs">
          {tab === "env" ? (
            <div className="space-y-4">
              <div className="space-y-2">
                <div className="flex items-center justify-between">
                  <span className="font-medium text-zinc-200">
                    Variables for layer: <span className="font-mono text-indigo-400">{activeEnv}</span>
                  </span>
                  <button
                    type="button"
                    onClick={() => addEnvVariable(activeEnv)}
                    className="rounded border border-zinc-700 px-2 py-0.5 text-[11px] text-zinc-200 hover:bg-zinc-800"
                  >
                    + Add Variable
                  </button>
                </div>
                {envVariables
                  .filter((v) => v.layer === activeEnv)
                  .map((v) => (
                    <div key={v.id} className="flex items-center gap-2">
                      <input
                        type="checkbox"
                        aria-label={`Enable env variable ${v.key || v.id}`}
                        checked={v.enabled}
                        onChange={(e) => updateEnvVariable(v.id, { enabled: e.target.checked })}
                        className="accent-indigo-500"
                      />
                      <input
                        type="text"
                        aria-label="Variable key"
                        value={v.key}
                        onChange={(e) => updateEnvVariable(v.id, { key: e.target.value })}
                        placeholder="KEY"
                        className="w-1/3 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono text-xs"
                      />
                      <input
                        type="text"
                        aria-label="Variable value"
                        value={v.value}
                        onChange={(e) => updateEnvVariable(v.id, { value: e.target.value })}
                        placeholder="value"
                        className="flex-1 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono text-xs"
                      />
                      <button
                        type="button"
                        onClick={() => removeEnvVariable(v.id)}
                        className="rounded px-2 py-1 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200"
                      >
                        Remove
                      </button>
                    </div>
                  ))}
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
          ) : (
            <div className="space-y-4">
              <div className="rounded border border-emerald-900/60 bg-emerald-950/30 p-2.5 text-[11px] text-emerald-200">
                Secrets are stored in Rust-managed encrypted vault / OS keyring — never in Git YAML or browser storage. Reference via{" "}
                <code className="font-mono">{`{{ secret.NAME }}`}</code>.
              </div>

              {vaultError && (
                <div role="alert" className="rounded border border-rose-900 bg-rose-950/50 p-2 text-rose-200">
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
          )}
        </div>
      </div>
    </div>
  );
}
