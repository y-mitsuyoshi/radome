import { useEffect, useState } from "react";
import { useI18n } from "../lib/useI18n";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type { HeaderItemDto } from "../lib/types";

interface VarPair {
  id: string;
  key: string;
  value: string;
}

export function FolderSettingsModal() {
  const { folderSettingsTarget, setFolderSettingsTarget, saveFolderMetadata } = useWorkspaceStore();
  const { t } = useI18n();

  const [name, setName] = useState("");
  const [headers, setHeaders] = useState<Array<HeaderItemDto & { id: string }>>([]);
  const [authScheme, setAuthScheme] = useState("none");
  const [authParam1, setAuthParam1] = useState("");
  const [authParam2, setAuthParam2] = useState("");
  const [apiKeyIn, setApiKeyIn] = useState<"header" | "query" | "cookie">("header");
  const [vars, setVars] = useState<VarPair[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!folderSettingsTarget) return;
    setName(folderSettingsTarget.name);
    setHeaders(
      (folderSettingsTarget.headers ?? []).map((h, i) => ({
        ...h,
        id: `fh-${i}-${Date.now()}`,
      })),
    );
    const scheme = folderSettingsTarget.auth?.scheme ?? "none";
    setAuthScheme(scheme);
    const params = folderSettingsTarget.auth?.params ?? {};
    if (scheme === "bearer") {
      setAuthParam1(params.token ?? "");
      setAuthParam2("");
      setApiKeyIn("header");
    } else if (scheme === "basic") {
      setAuthParam1(params.username ?? "");
      setAuthParam2(params.password ?? "");
      setApiKeyIn("header");
    } else if (scheme === "api_key") {
      setAuthParam1(params.name ?? "X-Api-Key");
      setAuthParam2(params.value ?? "");
      setApiKeyIn(
        (params.in as "header" | "query" | "cookie") === "query" || params.in === "cookie"
          ? (params.in as "header" | "query" | "cookie")
          : "header",
      );
    } else {
      setAuthParam1("");
      setAuthParam2("");
      setApiKeyIn("header");
    }
    setVars(
      Object.entries(folderSettingsTarget.variables ?? {}).map(([k, v], i) => ({
        id: `fv-${i}-${Date.now()}`,
        key: k,
        value: v,
      })),
    );
    setError(null);
  }, [folderSettingsTarget]);

  useEffect(() => {
    if (!folderSettingsTarget) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setFolderSettingsTarget(null);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [folderSettingsTarget, setFolderSettingsTarget]);

  if (!folderSettingsTarget) {
    return null;
  }

  const handleSave = async () => {
    const relPath = folderSettingsTarget.relativePath ?? folderSettingsTarget.name;
    setBusy(true);
    setError(null);
    try {
      const cleanHeaders: HeaderItemDto[] = headers
        .filter((h) => h.name.trim())
        .map((h) => ({ name: h.name.trim(), value: h.value, enabled: h.enabled }));
      const variables: Record<string, string> = {};
      for (const pair of vars) {
        if (pair.key.trim()) {
          variables[pair.key.trim()] = pair.value;
        }
      }
      let auth: { scheme: string; params: Record<string, string> } | undefined;
      if (authScheme === "bearer") {
        auth = { scheme: "bearer", params: { token: authParam1 } };
      } else if (authScheme === "basic") {
        auth = { scheme: "basic", params: { username: authParam1, password: authParam2 } };
      } else if (authScheme === "api_key") {
        auth = {
          scheme: "api_key",
          params: { name: authParam1 || "X-Api-Key", value: authParam2, in: apiKeyIn },
        };
      } else {
        auth = { scheme: "none", params: {} };
      }

      await saveFolderMetadata({
        relativePath: relPath,
        name: name.trim() || folderSettingsTarget.name,
        headers: cleanHeaders,
        auth,
        variables,
      });
      setFolderSettingsTarget(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={t("folderModal.aria")}
      data-testid="folder-settings-modal"
      className="fixed inset-0 z-50 flex items-center justify-center bg-[#0B1120]/75 p-4"
      onClick={() => setFolderSettingsTarget(null)}
    >
      <div
        className="radome-surface-panel flex w-full max-w-xl flex-col overflow-hidden rounded-lg border border-[#1F2B42] bg-[#0F1626] text-xs text-slate-100 shadow-xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[#1F2B42] px-4 py-3">
          <div>
            <h2 className="text-sm font-semibold text-slate-100">{t("folderModal.title")}</h2>
            <div className="font-mono text-[12px] text-slate-400">
              {folderSettingsTarget.relativePath ?? folderSettingsTarget.name}
            </div>
          </div>
          <button
            type="button"
            onClick={() => setFolderSettingsTarget(null)}
            className="rounded border border-[#1F2B42] px-2.5 py-1 text-xs text-slate-300 hover:bg-[#141E33]"
          >
            {t("common.close")}
          </button>
        </div>

        <div className="max-h-[70vh] space-y-4 overflow-auto p-4">
          {error && (
            <div role="alert" className="rounded border border-rose-800 bg-rose-950/60 p-2 text-rose-200">
              {error}
            </div>
          )}

          <label className="flex flex-col gap-1">
            <span className="text-slate-400">{t("folderModal.nameLabel")}</span>
            <input
              type="text"
              aria-label="Folder display name"
              value={name}
              onChange={(e) => setName(e.target.value)}
              className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 text-slate-100"
            />
          </label>

          {/* Inherited Headers */}
          <div className="space-y-1.5">
            <div className="flex items-center justify-between">
              <span className="font-semibold text-slate-200">{t("folderModal.headersHeading")}</span>
              <button
                type="button"
                onClick={() =>
                  setHeaders((prev) => [
                    ...prev,
                    { id: `fh-${Date.now()}-${prev.length}`, name: "", value: "", enabled: true },
                  ])
                }
                className="rounded border border-[#1F2B42] px-2 py-0.5 text-slate-300 hover:bg-[#141E33]"
              >
                {t("folderModal.addHeader")}
              </button>
            </div>
            {headers.map((h) => (
              <div key={h.id} className="flex items-center gap-1.5">
                <input
                  type="checkbox"
                  checked={h.enabled}
                  onChange={(e) =>
                    setHeaders((prev) =>
                      prev.map((item) =>
                        item.id === h.id ? { ...item, enabled: e.target.checked } : item,
                      ),
                    )
                  }
                  className="accent-[#22D3EE]"
                />
                <input
                  type="text"
                  aria-label="Folder header name"
                  value={h.name}
                  onChange={(e) =>
                    setHeaders((prev) =>
                      prev.map((item) => (item.id === h.id ? { ...item, name: e.target.value } : item)),
                    )
                  }
                  placeholder={t("req.headers.namePlaceholder")}
                  className="radome-input w-1/3 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono"
                />
                <input
                  type="text"
                  aria-label="Folder header value"
                  value={h.value}
                  onChange={(e) =>
                    setHeaders((prev) =>
                      prev.map((item) => (item.id === h.id ? { ...item, value: e.target.value } : item)),
                    )
                  }
                  placeholder={t("req.headers.valuePlaceholder")}
                  className="radome-input flex-1 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono"
                />
                <button
                  type="button"
                  onClick={() => setHeaders((prev) => prev.filter((item) => item.id !== h.id))}
                  className="rounded px-1.5 py-1 text-slate-400 hover:bg-[#141E33]"
                >
                  ×
                </button>
              </div>
            ))}
          </div>

          {/* Inherited Auth */}
          <div className="space-y-2 rounded border border-[#1F2B42] bg-[#141E33]/40 p-3">
            <div className="flex items-center justify-between gap-2">
              <span className="font-semibold text-slate-200">{t("folderModal.authHeading")}</span>
              <select
                aria-label={t("folderModal.authScheme")}
                value={authScheme}
                onChange={(e) => {
                  setAuthScheme(e.target.value);
                  setAuthParam1("");
                  setAuthParam2("");
                }}
                className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1"
              >
                <option value="none">{t("folderModal.authNone")}</option>
                <option value="bearer">{t("folderModal.authBearer")}</option>
                <option value="basic">{t("folderModal.authBasic")}</option>
                <option value="api_key">{t("folderModal.authApiKey")}</option>
              </select>
            </div>
            {authScheme === "bearer" && (
              <input
                type="text"
                aria-label="Folder bearer token"
                value={authParam1}
                onChange={(e) => setAuthParam1(e.target.value)}
                placeholder="{{ secret.API_TOKEN }}"
                className="radome-input w-full rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono"
              />
            )}
            {authScheme === "basic" && (
              <div className="grid grid-cols-2 gap-2">
                <input
                  type="text"
                  aria-label="Folder basic username"
                  value={authParam1}
                  onChange={(e) => setAuthParam1(e.target.value)}
                  placeholder={t("req.auth.usernamePlaceholder")}
                  className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono"
                />
                <input
                  type="password"
                  aria-label="Folder basic password"
                  value={authParam2}
                  onChange={(e) => setAuthParam2(e.target.value)}
                  placeholder="{{ secret.PASSWORD }}"
                  className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono"
                />
              </div>
            )}
            {authScheme === "api_key" && (
              <div className="grid grid-cols-2 gap-2">
                <input
                  type="text"
                  aria-label="Folder API key name"
                  value={authParam1}
                  onChange={(e) => setAuthParam1(e.target.value)}
                  placeholder="X-Api-Key"
                  className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono"
                />
                <input
                  type="text"
                  aria-label="Folder API key value"
                  value={authParam2}
                  onChange={(e) => setAuthParam2(e.target.value)}
                  placeholder="{{ secret.API_KEY }}"
                  className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono"
                />
                <select
                  aria-label={t("folder.apiKeyIn")}
                  value={apiKeyIn}
                  onChange={(e) => setApiKeyIn(e.target.value as "header" | "query" | "cookie")}
                  className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono"
                >
                  <option value="header">{t("folder.apiKeyInHeader")}</option>
                  <option value="query">{t("folder.apiKeyInQuery")}</option>
                  <option value="cookie">{t("folder.apiKeyInCookie")}</option>
                </select>
              </div>
            )}
          </div>

          {/* Folder Variables */}
          <div className="space-y-1.5">
            <div className="flex items-center justify-between">
              <span className="font-semibold text-slate-200">{t("folderModal.varsHeading")}</span>
              <button
                type="button"
                onClick={() =>
                  setVars((prev) => [
                    ...prev,
                    { id: `fv-${Date.now()}-${prev.length}`, key: "", value: "" },
                  ])
                }
                className="rounded border border-[#1F2B42] px-2 py-0.5 text-slate-300 hover:bg-[#141E33]"
              >
                {t("folderModal.addVar")}
              </button>
            </div>
            {vars.map((pair) => (
              <div key={pair.id} className="flex items-center gap-1.5">
                <input
                  type="text"
                  aria-label="Folder variable key"
                  value={pair.key}
                  onChange={(e) =>
                    setVars((prev) =>
                      prev.map((item) => (item.id === pair.id ? { ...item, key: e.target.value } : item)),
                    )
                  }
                  placeholder="KEY"
                  className="radome-input w-1/3 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono"
                />
                <input
                  type="text"
                  aria-label="Folder variable value"
                  value={pair.value}
                  onChange={(e) =>
                    setVars((prev) =>
                      prev.map((item) =>
                        item.id === pair.id ? { ...item, value: e.target.value } : item,
                      ),
                    )
                  }
                  placeholder="value"
                  className="radome-input flex-1 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono"
                />
                <button
                  type="button"
                  onClick={() => setVars((prev) => prev.filter((item) => item.id !== pair.id))}
                  className="rounded px-1.5 py-1 text-slate-400 hover:bg-[#141E33]"
                >
                  ×
                </button>
              </div>
            ))}
          </div>
        </div>

        <div className="flex justify-end gap-2 border-t border-[#1F2B42] px-4 py-3">
          <button
            type="button"
            onClick={() => setFolderSettingsTarget(null)}
            className="rounded border border-[#1F2B42] px-3 py-1.5 text-slate-300 hover:bg-[#141E33]"
          >
            {t("common.cancel")}
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleSave()}
            className="rounded bg-[#22D3EE] px-3 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300 disabled:opacity-50"
          >
            {t("folderModal.saveBtn")}
          </button>
        </div>
      </div>
    </div>
  );
}
