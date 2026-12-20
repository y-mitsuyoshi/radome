/// <reference types="vite/client" />

interface ImportMetaEnv {
  readonly VITE_RADOME_MOCK?: string;
}

interface ImportMeta {
  readonly env: ImportMetaEnv;
}
