import { useEffect, useState } from "react";

export interface SplashScreenProps {
  ready: boolean;
  statusText?: string;
  version?: string;
  /** Skip splash in automated tests unless explicitly testing SplashScreen itself. */
  skip?: boolean;
}

export function SplashScreen({
  ready,
  statusText = "Initializing encrypted vault & workspace...",
  version = "v0.1.0",
  skip = import.meta.env.MODE === "test",
}: SplashScreenProps) {
  const [fading, setFading] = useState(false);
  const [dismissed, setDismissed] = useState(skip);

  useEffect(() => {
    if (skip) {
      setDismissed(true);
      return;
    }
    if (!ready) {
      setFading(false);
      setDismissed(false);
      return;
    }
    const startFade = setTimeout(() => setFading(true), 220);
    const hideTimer = setTimeout(() => setDismissed(true), 560);
    return () => {
      clearTimeout(startFade);
      clearTimeout(hideTimer);
    };
  }, [ready, skip]);

  if (dismissed) {
    return null;
  }

  return (
    <div
      role="status"
      aria-label="Radome Startup Splash"
      data-testid="radome-splash-screen"
      data-fading={fading ? "true" : "false"}
      className={`fixed inset-0 z-50 flex flex-col items-center justify-center transition-opacity duration-300 ${
        fading ? "pointer-events-none opacity-0" : "opacity-100"
      }`}
      style={{
        background:
          "radial-gradient(circle at 50% 38%, rgba(34, 211, 238, 0.14), rgba(99, 102, 241, 0.12) 34%, #131E34 62%, #0B1120 100%)",
      }}
    >
      <div className="relative flex flex-col items-center gap-5 px-6 text-center">
        <div
          aria-hidden="true"
          className="radome-splash-glow absolute -top-6 h-40 w-40 rounded-full blur-3xl"
          style={{
            background:
              "radial-gradient(circle, rgba(34,211,238,0.35) 0%, rgba(99,102,241,0.28) 60%, transparent 100%)",
          }}
        />
        <img
          src="/radome-icon-512.png"
          alt="Radome Logo"
          width={112}
          height={112}
          className="relative h-28 w-28 rounded-3xl border border-[#24324E] shadow-2xl shadow-cyan-950/60"
        />
        <div className="relative space-y-1.5">
          <div className="flex items-center justify-center gap-2">
            <span className="bg-gradient-to-r from-cyan-300 via-sky-200 to-indigo-300 bg-clip-text text-2xl font-bold tracking-tight text-transparent">
              Radome
            </span>
            <span className="rounded-full border border-[#24324E] bg-[#131D33] px-2 py-0.5 font-mono text-[10px] font-medium text-cyan-300">
              {version}
            </span>
          </div>
          <p className="text-xs font-medium tracking-wide text-slate-300">
            Local-First Geodesic API Workbench
          </p>
          <p
            data-testid="splash-status-text"
            className="pt-1 font-mono text-[11px] text-cyan-300/90"
          >
            {statusText}
          </p>
        </div>
        <div className="relative h-1 w-48 overflow-hidden rounded-full bg-[#131D33] ring-1 ring-[#24324E]">
          <div
            className={`h-full rounded-full bg-gradient-to-r from-[#22D3EE] to-[#6366F1] transition-all duration-300 ${
              ready ? "w-full" : "w-2/3 animate-pulse"
            }`}
          />
        </div>
      </div>
    </div>
  );
}
