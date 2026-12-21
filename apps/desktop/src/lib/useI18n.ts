import { useCallback } from "react";
import { translate, type Locale, type TranslationKey } from "./i18n";
import { useWorkspaceStore } from "../store/useWorkspaceStore";

export function useI18n(): {
  locale: Locale;
  setLocale: (locale: Locale) => void;
  t: (key: TranslationKey, params?: Record<string, string | number>) => string;
} {
  const locale = useWorkspaceStore((state) => state.locale);
  const setLocale = useWorkspaceStore((state) => state.setLocale);
  const t = useCallback(
    (key: TranslationKey, params?: Record<string, string | number>) =>
      translate(locale, key, params),
    [locale],
  );
  return { locale, setLocale, t };
}
