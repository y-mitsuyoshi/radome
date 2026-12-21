import { useEffect } from "react";
import { useI18n } from "../lib/useI18n";
import { useRadomeStore } from "../store/useRadomeStore";

export function ProductionConfirmModal() {
  const { pendingProdConfirm, confirmProdSend, cancelProdSend } = useRadomeStore();
  const { t } = useI18n();

  useEffect(() => {
    if (!pendingProdConfirm) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        cancelProdSend();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [pendingProdConfirm, cancelProdSend]);

  if (!pendingProdConfirm) {
    return null;
  }

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={t("prod.modalAria")}
      data-testid="production-confirm-modal"
      className="fixed inset-0 z-50 flex items-center justify-center bg-[#0B1120]/80 p-4"
      onClick={cancelProdSend}
    >
      <div
        className="radome-surface-panel w-full max-w-md overflow-hidden rounded-lg border border-rose-700/80 bg-[var(--radome-surface)] text-[var(--radome-text)] shadow-xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="border-b border-rose-800/70 bg-rose-950/70 px-4 py-3">
          <div className="flex items-center gap-2 text-sm font-semibold text-rose-100">
            <span className="rounded bg-rose-600 px-1.5 py-0.5 font-mono text-[10px] font-bold uppercase text-white">
              {t("prod.badge")}
            </span>
            <span>{t("prod.modalTitle")}</span>
          </div>
        </div>
        <div className="space-y-3 p-4 text-xs">
          <p className="text-[var(--radome-muted)]">
            {t("prod.modalBody", { env: pendingProdConfirm.envName })}
          </p>
          <div className="rounded border border-[var(--radome-border)] bg-[var(--radome-canvas)] p-2.5 font-mono text-[11px]">
            <span className="mr-2 font-bold text-rose-400">{pendingProdConfirm.method}</span>
            <span className="break-all text-[var(--radome-text)]">{pendingProdConfirm.url}</span>
          </div>
          <div className="flex justify-end gap-2 pt-2">
            <button
              type="button"
              onClick={cancelProdSend}
              className="rounded border border-[var(--radome-border)] px-3 py-1.5 text-[var(--radome-text)] hover:bg-[var(--radome-elevated)]"
            >
              {t("common.cancel")}
            </button>
            <button
              type="button"
              onClick={() => void confirmProdSend()}
              className="rounded bg-rose-600 px-3.5 py-1.5 font-semibold text-white hover:bg-rose-500"
            >
              {t("prod.modalConfirm")}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
