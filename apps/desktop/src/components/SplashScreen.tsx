import { useEffect, useState } from "react";
import { useI18n } from "../lib/useI18n";

export interface SplashScreenProps {
  ready: boolean;
  /** Skip splash in automated tests unless explicitly testing SplashScreen itself. */
  skip?: boolean;
}

export function SplashScreen({
  ready,
  skip = import.meta.env.MODE === "test",
}: SplashScreenProps) {
  const { t } = useI18n();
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
      aria-label={t("splash.aria")}
      data-testid="radome-splash-screen"
      data-fading={fading ? "true" : "false"}
      className={`fixed inset-0 z-50 flex flex-col items-center justify-center bg-[#0B1120] transition-opacity duration-300 ${
        fading ? "pointer-events-none opacity-0" : "opacity-100"
      }`}
    >
      <div className="flex flex-col items-center gap-4">
        <img
          src="/radome-icon-512.png"
          alt="Radome"
          width={64}
          height={64}
          className="h-16 w-16 rounded-2xl border border-[#1F2B42]"
        />
        <span className="text-base font-semibold tracking-tight text-slate-100">Radome</span>
        <div className="h-0.5 w-32 overflow-hidden rounded-full bg-[#141E33]">
          <div
            className={`h-full bg-[#22D3EE] transition-all duration-300 ${
              ready ? "w-full" : "w-1/2"
            }`}
          />
        </div>
      </div>
    </div>
  );
}
