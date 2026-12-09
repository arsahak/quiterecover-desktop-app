import { contextBridge, ipcRenderer } from 'electron'
import { electronAPI } from '@electron-toolkit/preload'

export type BackendHealth = { ok: boolean; data?: unknown; error?: string }

export interface EngineResponse {
  ok: boolean
  status: number
  data: unknown
}

export interface EngineBytes {
  ok: boolean
  status: number
  contentType: string
  bytes: Uint8Array | null
  error?: string
}

export interface AppPaths {
  desktop: string
  home: string
  separator: string
}

// Safe API exposed to the React UI as `window.api`
const api = {
  platform: process.platform,
  backendHealth: (): Promise<BackendHealth> => ipcRenderer.invoke('backend:health'),
  setTheme: (theme: 'system' | 'light' | 'dark'): void => ipcRenderer.send('theme:set', theme),

  /** The local recovery engine. Use `lib/engine.ts` instead of calling this directly. */
  engine: {
    request: (
      method: 'GET' | 'POST' | 'DELETE',
      path: string,
      body?: unknown
    ): Promise<EngineResponse> => ipcRenderer.invoke('engine:request', method, path, body),
    bytes: (path: string): Promise<EngineBytes> => ipcRenderer.invoke('engine:bytes', path)
  },

  /** Native folder picker. Resolves to null when the user cancels. */
  chooseFolder: (title?: string): Promise<string | null> =>
    ipcRenderer.invoke('dialog:chooseFolder', title),
  /** Opens a folder in Finder / File Explorer. Resolves to an error message, or "" on success. */
  openFolder: (path: string): Promise<string> => ipcRenderer.invoke('shell:openFolder', path),
  /** macOS: opens System Settings › Privacy & Security › Full Disk Access. */
  openFullDiskAccess: (): Promise<void> => ipcRenderer.invoke('shell:openFullDiskAccess'),
  paths: (): Promise<AppPaths> => ipcRenderer.invoke('app:paths')
}

export type Api = typeof api

// Use `contextBridge` APIs to expose Electron APIs to
// renderer only if context isolation is enabled, otherwise
// just add to the DOM global.
if (process.contextIsolated) {
  try {
    contextBridge.exposeInMainWorld('electron', electronAPI)
    contextBridge.exposeInMainWorld('api', api)
  } catch (error) {
    console.error(error)
  }
} else {
  // @ts-ignore (define in dts)
  window.electron = electronAPI
  // @ts-ignore (define in dts)
  window.api = api
}
