import { useRadomeStore } from "../store/useRadomeStore";

export function ProductionConfirmModal() {
  const { pendingProdConfirm, confirmProdSend, cancelProdSend } = useRadomeStore();

  if (!pendingProdConfirm) {
    return null;
  }

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Production Environment Confirmation"
      data-testid="production-confirm-modal"
      className="fixed inset-0 z-50 flex items-center justify-center bg-[#0B1120]/80 p-4 backdrop-blur-sm"
      onClick={cancelProdSend}
    >
      <div
        className="w-full max-w-md overflow-hidden rounded-xl border border-rose-600/80 bg-[#0F172A] shadow-2xl shadow-rose-950/60"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="border-b border-rose-800/70 bg-rose-950/60 px-4 py-3">
          <div className="flex items-center gap-2 text-sm font-bold text-rose-200">
            <span className="rounded bg-rose-600 px-1.5 py-0.5 font-mono text-[10px] uppercase text-white">
              PRODUCTION
            </span>
            <span>Confirm Mutating Request</span>
          </div>
        </div>
        <div className="space-y-3 p-4 text-xs text-slate-200">
          <p className="text-slate-300">
            Active environment{" "}
            <span className="font-mono font-semibold text-rose-300">
              {pendingProdConfirm.envName}
            </span>{" "}
            is protected by team policy (<code className="font-mono">requireProdConfirmation</code>).
            Review target before sending:
          </p>
          <div className="rounded border border-[#24324E] bg-[#0B1120] p-2.5 font-mono text-[11px]">
            <span className="mr-2 font-bold text-rose-400">{pendingProdConfirm.method}</span>
            <span className="break-all text-slate-100">{pendingProdConfirm.url}</span>
          </div>
          <div className="flex justify-end gap-2 pt-2">
            <button
              type="button"
              onClick={cancelProdSend}
              className="rounded border border-[#24324E] px-3 py-1.5 text-slate-300 hover:bg-[#1E293B]"
            >
              Cancel
            </button>
            <button
              type="button"
              onClick={() => void confirmProdSend()}
              className="rounded bg-rose-600 px-3.5 py-1.5 font-semibold text-white hover:bg-rose-500"
            >
              Confirm &amp; Send to Production
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
