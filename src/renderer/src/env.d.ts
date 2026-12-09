/// <reference types="vite/client" />

interface ImportMetaEnv {
  /** Free plan recovery limit in GB (from .env). */
  readonly RENDERER_VITE_FREE_LIMIT_GB?: string
}

interface ImportMeta {
  readonly env: ImportMetaEnv
}
