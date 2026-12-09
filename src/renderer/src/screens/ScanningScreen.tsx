import { useEffect, useState } from 'react'
import { CheckCircle2, Pause, Play, Square } from 'lucide-react'
import type { Drive, ScanMode } from '../types'
import { CATEGORIES, CATEGORY_ORDER } from '../lib/categories'
import { formatBytes, formatDuration, formatNumber } from '../lib/format'
import { SCAN_TOTALS } from '../mock/data'

// Demo timing: how long the fake scan takes on screen, and the time it pretends to take.
const TICK_MS = 100
const DEMO_SECONDS: Record<ScanMode, number> = { quick: 6, deep: 14 }
const SHOWN_SECONDS: Record<ScanMode, number> = { quick: 260, deep: 1940 }
const FOUND_SCALE: Record<ScanMode, number> = { quick: 0.18, deep: 1 }

interface Props {
  drive: Drive
  mode: ScanMode
  onStop: () => void
  onViewResults: () => void
}

export default function ScanningScreen({
  drive,
  mode,
  onStop,
  onViewResults
}: Props): React.JSX.Element {
  const totalTicks = (DEMO_SECONDS[mode] * 1000) / TICK_MS
  const [ticks, setTicks] = useState(0)
  const [paused, setPaused] = useState(false)

  const progress = Math.min(ticks / totalTicks, 1)
  const done = progress >= 1

  useEffect(() => {
    if (paused || done) return
    const timer = setInterval(() => setTicks((t) => t + 1), TICK_MS)
    return () => clearInterval(timer)
  }, [paused, done])

  const counts = CATEGORY_ORDER.map((c) => ({
    category: c,
    count: Math.floor(SCAN_TOTALS[c] * FOUND_SCALE[mode] * progress)
  }))
  const totalFound = counts.reduce((sum, c) => sum + c.count, 0)
  const elapsed = SHOWN_SECONDS[mode] * progress
  const remaining = SHOWN_SECONDS[mode] - elapsed

  return (
    <div className="screen">
      <div className="screen-scroll">
        <header className="page-header">
          <div className="eyebrow">{mode === 'quick' ? 'Quick scan' : 'Deep scan'}</div>
          <h1>{done ? 'Scan complete' : `Scanning ${drive.name}…`}</h1>
          <p>
            {done
              ? `We found ${formatNumber(totalFound)} files on ${drive.name}. Review them and choose what to recover.`
              : 'You can look at files found so far while the scan keeps running.'}
          </p>
        </header>

        <section className="card scan-card">
          <div className="scan-top">
            <div className="scan-percent">
              {done ? <CheckCircle2 size={34} className="success-icon" /> : null}
              {Math.round(progress * 100)}
              <span>%</span>
            </div>
            <div className="scan-stats">
              <div>
                <div className="stat-value">{formatNumber(totalFound)}</div>
                <div className="stat-label">Files found</div>
              </div>
              <div>
                <div className="stat-value">{formatDuration(elapsed)}</div>
                <div className="stat-label">Elapsed</div>
              </div>
              <div>
                <div className="stat-value">{done ? '—' : formatDuration(remaining)}</div>
                <div className="stat-label">Time left</div>
              </div>
            </div>
          </div>

          <div className={`progress ${paused ? 'paused' : ''} ${done ? 'done' : ''}`}>
            <div className="progress-fill" style={{ width: `${progress * 100}%` }} />
          </div>
          <div className="scan-caption muted small">
            <span>
              {paused ? 'Paused · ' : ''}
              {formatBytes(drive.totalBytes * progress)} of {formatBytes(drive.totalBytes)} scanned
            </span>
            <span>
              {drive.name} · {drive.fileSystem}
            </span>
          </div>
        </section>

        <section className="section">
          <h2 className="section-title">{done ? 'Found' : 'Found so far'}</h2>
          <div className="category-grid">
            {counts.map(({ category, count }) => {
              const { label, icon: Icon, color } = CATEGORIES[category]
              return (
                <div key={category} className="category-card">
                  <div
                    className="category-icon"
                    style={{ color, background: `color-mix(in srgb, ${color} 14%, transparent)` }}
                  >
                    <Icon size={18} />
                  </div>
                  <div>
                    <div className="category-count">{formatNumber(count)}</div>
                    <div className="muted small">{label}</div>
                  </div>
                </div>
              )
            })}
          </div>
        </section>
      </div>

      <footer className="action-bar">
        {done ? (
          <>
            <button className="btn btn-ghost" onClick={onStop}>
              New scan
            </button>
            <button className="btn btn-primary btn-lg" onClick={onViewResults}>
              View results
            </button>
          </>
        ) : (
          <>
            <div className="action-group">
              <button className="btn btn-secondary" onClick={() => setPaused((p) => !p)}>
                {paused ? <Play size={16} /> : <Pause size={16} />}
                {paused ? 'Resume' : 'Pause'}
              </button>
              <button className="btn btn-danger-ghost" onClick={onStop}>
                <Square size={14} />
                Stop scan
              </button>
            </div>
            <button className="btn btn-primary btn-lg" onClick={onViewResults}>
              View files found so far
            </button>
          </>
        )}
      </footer>
    </div>
  )
}
