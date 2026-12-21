import { useEffect } from "react";
import { useI18n } from "../lib/useI18n";
import { useWorkspaceStore } from "../store/useWorkspaceStore";

export function SettingsModal() {
  const {
    settingsModalOpen,
    setSettingsModalOpen,
    setMigrationModalOpen,
    theme,
    setTheme,
  } = useWorkspaceStore();
  const { locale, setLocale, t } = useI18n();

  useEffect(() => {
    if (!settingsModalOpen) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setSettingsModalOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [settingsModalOpen, setSettingsModalOpen]);

  if (!settingsModalOpen) {
    return null;
  }

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={t("settings.aria")}
      data-testid="settings-modal"
      className="fixed inset-0 z-50 flex items-center justify-center bg-[#0B1120]/75 p-4"
      onClick={() => setSettingsModalOpen(false)}
    >
      <div
        className="radome-surface-panel w-full max-w-lg overflow-hidden rounded-lg border border-[var(--radome-border)] bg-[var(--radome-surface)] text-[var(--radome-text)] shadow-xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[var(--radome-border)] px-5 py-3">
          <h2 className="text-sm font-semibold text-[var(--radome-text)]">{t("settings.title")}</h2>
          <button
            type="button"
            onClick={() => setSettingsModalOpen(false)}
            className="rounded border border-[var(--radome-border)] px-2.5 py-1 text-xs text-[var(--radome-text)] hover:bg-[var(--radome-elevated)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#22D3EE]/50"
          >
            {t("common.close")}
          </button>
        </div>

        <div className="divide-y divide-[var(--radome-border)] text-xs">
          {/* Language */}
          <div className="flex items-center justify-between gap-4 px-5 py-4">
            <div className="min-w-0">
              <div className="font-medium text-[var(--radome-text)]">
                {t("settings.section.language")}
              </div>
              <div className="mt-0.5 text-[11px] text-[var(--radome-muted)]">
                {t("settings.language.desc")}
              </div>
            </div>
            <div
              role="group"
              aria-label={t("settings.section.language")}
              className="inline-flex shrink-0 rounded border border-[var(--radome-border)] bg-[var(--radome-canvas)] p-0.5"
            >
              <button
                type="button"
                data-testid="locale-btn-ja"
                aria-pressed={locale === "ja"}
                onClick={() => setLocale("ja")}
                className={`whitespace-nowrap rounded px-3 py-1 text-xs font-medium transition-colors ${
                  locale === "ja"
                    ? "bg-[#22D3EE] text-[#0B1120]"
                    : "text-[var(--radome-muted)] hover:text-[var(--radome-text)]"
                }`}
              >
                日本語
              </button>
              <button
                type="button"
                data-testid="locale-btn-en"
                aria-pressed={locale === "en"}
                onClick={() => setLocale("en")}
                className={`whitespace-nowrap rounded px-3 py-1 text-xs font-medium transition-colors ${
                  locale === "en"
                    ? "bg-[#22D3EE] text-[#0B1120]"
                    : "text-[var(--radome-muted)] hover:text-[var(--radome-text)]"
                }`}
              >
                English
              </button>
            </div>
          </div>

          {/* Appearance */}
          <div className="flex items-center justify-between gap-4 px-5 py-4">
            <div className="min-w-0">
              <div className="font-medium text-[var(--radome-text)]">
                {t("settings.section.appearance")}
              </div>
              <div className="mt-0.5 text-[11px] text-[var(--radome-muted)]">
                {t("settings.appearance.desc")}
              </div>
            </div>
            <div
              role="group"
              aria-label={t("settings.section.appearance")}
              className="inline-flex shrink-0 rounded border border-[var(--radome-border)] bg-[var(--radome-canvas)] p-0.5"
            >
              <button
                type="button"
                data-testid="theme-btn-dark"
                aria-pressed={theme === "dark"}
                onClick={() => setTheme("dark")}
                className={`whitespace-nowrap rounded px-3 py-1 text-xs font-medium transition-colors ${
                  theme === "dark"
                    ? "bg-[#22D3EE] text-[#0B1120]"
                    : "text-[var(--radome-muted)] hover:text-[var(--radome-text)]"
                }`}
              >
                {t("common.dark")}
              </button>
              <button
                type="button"
                data-testid="theme-btn-light"
                aria-pressed={theme === "light"}
                onClick={() => setTheme("light")}
                className={`whitespace-nowrap rounded px-3 py-1 text-xs font-medium transition-colors ${
                  theme === "light"
                    ? "bg-[#22D3EE] text-[#0B1120]"
                    : "text-[var(--radome-muted)] hover:text-[var(--radome-text)]"
                }`}
              >
                {t("common.light")}
              </button>
            </div>
          </div>

          {/* Data Migration */}
          <div className="space-y-2.5 px-5 py-4">
            <div className="font-medium text-[var(--radome-text)]">
              {t("settings.section.migration")}
            </div>
            <div className="radome-surface-elevated flex items-center justify-between gap-4 rounded border border-[var(--radome-border)] bg-[var(--radome-elevated)] p-3">
              <div className="min-w-0">
                <div className="font-medium text-[var(--radome-text)]">
                  {t("settings.migration.title")}
                </div>
                <div className="mt-0.5 text-[11px] text-[var(--radome-muted)]">
                  {t("settings.migration.desc")}
                </div>
              </div>
              <button
                type="button"
                data-testid="settings-open-migration-btn"
                onClick={() => {
                  setSettingsModalOpen(false);
                  setMigrationModalOpen(true);
                }}
                className="shrink-0 whitespace-nowrap rounded border border-[var(--radome-border)] bg-[var(--radome-surface)] px-3 py-1.5 font-medium text-[var(--radome-text)] hover:border-[#22D3EE] hover:text-[var(--radome-accent)]"
              >
                {t("settings.migration.action")}
              </button>
            </div>
          </div>

          {/* About */}
          <div className="space-y-2.5 px-5 py-4">
            <div className="font-medium text-[var(--radome-text)]">
              {t("settings.section.about")}
            </div>
            <div className="flex items-center gap-3">
              <img
                src="/radome-icon.png"
                alt="Radome"
                width={28}
                height={28}
                className="h-7 w-7 rounded border border-[var(--radome-border)]"
              />
              <div className="text-sm font-semibold text-[var(--radome-text)]">Radome</div>
            </div>
            <div className="grid grid-cols-2 gap-y-1.5 pt-1 text-[11px]">
              <span className="text-[var(--radome-muted)]">{t("settings.about.version")}</span>
              <span className="font-mono text-[var(--radome-text)]">v0.1.0</span>
              <span className="text-[var(--radome-muted)]">{t("settings.about.license")}</span>
              <span className="font-mono text-[var(--radome-text)]">MIT / Apache-2.0</span>
              <span className="text-[var(--radome-muted)]">{t("settings.about.telemetry")}</span>
              <span className="text-[var(--radome-text)]">{t("settings.about.telemetryValue")}</span>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
