// Starts the Rust recovery engine (engine/) as a child process and forwards the
// renderer's requests to it. The engine listens on 127.0.0.1 and only accepts
// requests that carry the random token created here, so no other program or
// web page can use it.

import { app } from 'electron'
import { spawn, type ChildProcess } from 'child_process'
import { randomBytes } from 'crypto'
import { existsSync } from 'fs'
import { join } from 'path'
import { createInterface } from 'readline'

const BIN = process.platform === 'win32' ? 'quiterecover-engine.exe' : 'quiterecover-engine'
const TOKEN = randomBytes(32).toString('hex')

let child: ChildProcess | null = null
let ready: Promise<number> | null = null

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

function enginePath(): string {
  if (app.isPackaged) return join(process.resourcesPath, 'engine', BIN)
  // Development: built by `npm run engine:build`.
  return join(app.getAppPath(), 'engine', 'target', 'debug', BIN)
}

function start(): Promise<number> {
  if (ready) return ready
  ready = new Promise<number>((resolve, reject) => {
    const bin = enginePath()
    if (!existsSync(bin)) {
      reject(new Error(`Recovery engine not found at ${bin}. Run "npm run engine:build".`))
      return
    }
    const proc = spawn(bin, [], {
      env: {
        ...process.env,
        QR_ENGINE_TOKEN: TOKEN,
        QR_ENGINE_PORT: '0',
        // The engine quits when this pipe closes, even if the app crashes.
        QR_ENGINE_WATCH_STDIN: '1'
      },
      stdio: ['pipe', 'pipe', 'pipe'],
      windowsHide: true
    })
    child = proc
    const timer = setTimeout(() => reject(new Error('The recovery engine did not start')), 20_000)

    createInterface({ input: proc.stdout! }).on('line', (line) => {
      const m = /^QR_ENGINE_READY (.+)$/.exec(line)
      if (m) {
        clearTimeout(timer)
        resolve(JSON.parse(m[1]).port as number)
      }
    })
    proc.stderr?.on('data', (d: Buffer) => process.stderr.write(`[engine] ${d}`))

    const reset = (err: Error): void => {
      clearTimeout(timer)
      child = null
      ready = null // the next request starts a fresh engine
      reject(err)
    }
    proc.on('exit', (code) => reset(new Error(`The recovery engine stopped (code ${code})`)))
    proc.on('error', reset)
  })
  // Don't keep a failed start around: let the next request try again.
  ready.catch(() => {
    ready = null
  })
  return ready
}

export function startEngine(): void {
  start().catch((err) => console.error('[engine]', err.message))
}

export function stopEngine(): void {
  child?.stdin?.end()
  child?.kill()
  child = null
  ready = null
}

const METHODS = new Set(['GET', 'POST', 'DELETE'])

function checkPath(path: unknown): path is string {
  return typeof path === 'string' && path.startsWith('/') && !path.startsWith('//')
}

function unavailable(err: unknown): EngineResponse {
  const message = err instanceof Error ? err.message : String(err)
  return { ok: false, status: 0, data: { error: { code: 'engine_unavailable', message } } }
}

export async function engineRequest(
  method: unknown,
  path: unknown,
  body?: unknown
): Promise<EngineResponse> {
  if (typeof method !== 'string' || !METHODS.has(method) || !checkPath(path)) {
    return {
      ok: false,
      status: 400,
      data: { error: { code: 'bad_request', message: 'Bad engine request' } }
    }
  }
  try {
    const port = await start()
    const res = await fetch(`http://127.0.0.1:${port}${path}`, {
      method,
      headers: {
        'x-engine-token': TOKEN,
        ...(body !== undefined ? { 'content-type': 'application/json' } : {})
      },
      body: body !== undefined ? JSON.stringify(body) : undefined
    })
    const type = res.headers.get('content-type') ?? ''
    const data = type.includes('application/json') ? await res.json() : null
    return { ok: res.ok, status: res.status, data }
  } catch (err) {
    return unavailable(err)
  }
}

/** File content for the preview panel. */
export async function engineBytes(path: unknown): Promise<EngineBytes> {
  if (!checkPath(path)) {
    return { ok: false, status: 400, contentType: '', bytes: null, error: 'Bad engine request' }
  }
  try {
    const port = await start()
    const res = await fetch(`http://127.0.0.1:${port}${path}`, {
      headers: { 'x-engine-token': TOKEN }
    })
    const contentType = res.headers.get('content-type') ?? ''
    if (!res.ok) {
      const data = contentType.includes('json') ? await res.json() : null
      return {
        ok: false,
        status: res.status,
        contentType,
        bytes: null,
        error: data?.error?.message
      }
    }
    return {
      ok: true,
      status: res.status,
      contentType,
      bytes: new Uint8Array(await res.arrayBuffer())
    }
  } catch (err) {
    return { ok: false, status: 0, contentType: '', bytes: null, error: String(err) }
  }
}
