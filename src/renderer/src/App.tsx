import { useEffect, useState } from 'react'
import type { BackendHealth } from '../../preload'

const PLATFORM_NAMES: Record<string, string> = {
  darwin: 'macOS',
  win32: 'Windows',
  linux: 'Linux'
}

function App(): React.JSX.Element {
  const [health, setHealth] = useState<BackendHealth | null>(null)

  const checkBackend = async (): Promise<void> => {
    setHealth(null)
    setHealth(await window.api.backendHealth())
  }

  useEffect(() => {
    window.api.backendHealth().then(setHealth)
  }, [])

  return (
    <main className="app">
      <h1>Data Recovery</h1>
      <p className="subtitle">
        Running on {PLATFORM_NAMES[window.api.platform] ?? window.api.platform}
      </p>

      <section className="card">
        <h2>Backend server</h2>
        {health === null && <p className="status">Checking…</p>}
        {health?.ok && <p className="status ok">● Connected</p>}
        {health && !health.ok && (
          <p className="status error">● Not reachable{health.error ? `: ${health.error}` : ''}</p>
        )}
        <button onClick={checkBackend}>Check again</button>
      </section>
    </main>
  )
}

export default App
