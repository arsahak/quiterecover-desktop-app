import { contextBridge, ipcRenderer } from 'electron'
import { electronAPI } from '@electron-toolkit/preload'

export type BackendHealth = { ok: boolean; data?: unknown; error?: string }

// Safe API exposed to the React UI as `window.api`
const api = {
  platform: process.platform,
  backendHealth: (): Promise<BackendHealth> => ipcRenderer.invoke('backend:health'),
  setTheme: (theme: 'system' | 'light' | 'dark'): void => ipcRenderer.send('theme:set', theme)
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
