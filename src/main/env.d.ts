/// <reference types="electron-vite/node" />

interface ImportMetaEnv {
  /** Cloud backend server URL (from .env). */
  readonly MAIN_VITE_BACKEND_URL?: string
}

interface ImportMeta {
  readonly env: ImportMetaEnv
}
