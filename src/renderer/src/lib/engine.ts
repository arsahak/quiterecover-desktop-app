// Typed client for the local recovery engine. Requests go through the main
// process (window.api.engine), which adds the engine's secret token.

import { useEffect, useRef, useState } from 'react'
import type {
  Drive,
  FoundFile,
  Location,
  RecoveryCheck,
  RecoveryStatus,
  ScanMode,
  ScanStatus,
  ScanTarget
} from '../types'

export class EngineError extends Error {
  constructor(
    public code: string,
    message: string,
    public status: number
  ) {
    super(message)
  }
}

async function call<T>(
  method: 'GET' | 'POST' | 'DELETE',
  path: string,
  body?: unknown
): Promise<T> {
  const res = await window.api.engine.request(method, path, body)
  if (!res.ok) {
    const err = (res.data as { error?: { code?: string; message?: string } } | null)?.error
    throw new EngineError(
      err?.code ?? 'engine_unavailable',
      err?.message ?? 'The recovery engine is not responding.',
      res.status
    )
  }
  return res.data as T
}

export const engine = {
  drives: () => call<{ drives: Drive[] }>('GET', '/drives').then((r) => r.drives),
  locations: () => call<{ locations: Location[] }>('GET', '/locations').then((r) => r.locations),

  startScan: (target: ScanTarget, mode: ScanMode) =>
    call<ScanStatus>('POST', '/scans', { target, mode }),
  scans: () => call<{ scans: ScanStatus[] }>('GET', '/scans').then((r) => r.scans),
  scan: (id: string) => call<ScanStatus>('GET', `/scans/${id}`),
  pause: (id: string) => call<ScanStatus>('POST', `/scans/${id}/pause`),
  resume: (id: string) => call<ScanStatus>('POST', `/scans/${id}/resume`),
  cancel: (id: string) => call<ScanStatus>('POST', `/scans/${id}/cancel`),
  files: (id: string, offset: number) =>
    call<{ files: FoundFile[]; total: number; offset: number }>(
      'GET',
      `/scans/${id}/files?offset=${offset}&limit=5000`
    ),

  /** File content for the preview panel. */
  async preview(scanId: string, fileId: string): Promise<{ bytes: Uint8Array; type: string }> {
    const r = await window.api.engine.bytes(`/scans/${scanId}/files/${fileId}/content`)
    if (!r.ok || !r.bytes)
      throw new EngineError('preview', r.error ?? 'Preview not available', r.status)
    return { bytes: r.bytes, type: r.contentType }
  },

  /** A small image for a photo in the file list (Exif thumbnail, or the photo if small). */
  async thumbnail(scanId: string, fileId: string): Promise<{ bytes: Uint8Array; type: string }> {
    const r = await window.api.engine.bytes(`/scans/${scanId}/files/${fileId}/thumbnail`)
    if (!r.ok || !r.bytes) throw new EngineError('thumbnail', r.error ?? 'No thumbnail', r.status)
    return { bytes: r.bytes, type: r.contentType }
  },

  checkRecovery: (scanId: string, fileIds: string[], destination: string) =>
    call<RecoveryCheck>('POST', '/recoveries/check', { scanId, fileIds, destination }),
  startRecovery: (req: {
    scanId: string
    fileIds: string[]
    destination: string
    keepFolders: boolean
    allowSameDrive: boolean
  }) => call<RecoveryStatus>('POST', '/recoveries', req),
  recovery: (id: string) => call<RecoveryStatus>('GET', `/recoveries/${id}`),
  cancelRecovery: (id: string) => call<RecoveryStatus>('POST', `/recoveries/${id}/cancel`)
}

export function errorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err)
}

const isActive = (s: ScanStatus | null): boolean => s?.state === 'running' || s?.state === 'paused'

/** Live status of a scan: polled twice a second while it runs. */
export function useScanStatus(scanId: string | null): [ScanStatus | null, (s: ScanStatus) => void] {
  const [status, setStatus] = useState<ScanStatus | null>(null)
  // Only ever return the status of the scan that was asked for.
  const current = status?.id === scanId ? status : null
  const active = isActive(current)

  useEffect(() => {
    if (!scanId) return
    let stop = false
    const tick = (): void => {
      engine
        .scan(scanId)
        .then((s) => !stop && setStatus(s))
        .catch(() => {})
    }
    tick()
    const timer = active ? setInterval(tick, 500) : undefined
    return () => {
      stop = true
      if (timer) clearInterval(timer)
    }
  }, [scanId, active])

  return [current, setStatus]
}

/** Files found by a scan. Fetches only the new ones while the scan keeps running. */
export function useScanFiles(scanId: string | null, running: boolean): FoundFile[] {
  const [state, setState] = useState<{ id: string | null; files: FoundFile[] }>({
    id: null,
    files: []
  })
  // How many files of which scan are loaded, read synchronously by the loader.
  const loaded = useRef<{ id: string | null; count: number }>({ id: null, count: 0 })

  useEffect(() => {
    if (!scanId) return
    if (loaded.current.id !== scanId) loaded.current = { id: scanId, count: 0 }
    let stop = false
    let busy = false
    const load = async (): Promise<void> => {
      // Overlapping loads would fetch the same page twice.
      if (busy) return
      busy = true
      try {
        for (;;) {
          const page = await engine.files(scanId, loaded.current.count)
          if (stop || loaded.current.id !== scanId) return
          if (page.files.length === 0) break
          const first = loaded.current.count === 0
          loaded.current.count += page.files.length
          setState((prev) => ({
            id: scanId,
            files: first || prev.id !== scanId ? page.files : prev.files.concat(page.files)
          }))
          if (loaded.current.count >= page.total) break
        }
      } catch {
        // The engine restarted or the scan was removed; keep what we have.
      } finally {
        busy = false
      }
    }
    void load()
    const timer = running ? setInterval(load, 1500) : undefined
    return () => {
      stop = true
      if (timer) clearInterval(timer)
    }
  }, [scanId, running])

  return state.id === scanId ? state.files : []
}
