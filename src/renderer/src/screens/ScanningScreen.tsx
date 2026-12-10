import { useState } from 'react'
import { AlertTriangle, CheckCircle2, KeyRound, Pause, Play, Square, XCircle } from 'lucide-react'
import type { Drive, ScanPhase, ScanStatus } from '../types'
import { CATEGORIES, CATEGORY_ORDER } from '../lib/categories'
import { formatBytes, formatDuration, formatNumber } from '../lib/format'
import { engine, errorMessage } from '../lib/engine'
import { WarningNotice } from '../components/WarningNotice'

const isMac = window.api.platform === 'darwin'

const PHASE_TEXT: Record<ScanPhase, string> = {
  starting: 'Starting…',
  permission: 'Waiting for permission to read the drive…',
  trash: `Checking the ${isMac ? 'Trash' : 'Recycle Bin'}…`,
  fileSystem: 'Looking for deleted files and folders…',
  deepScan: 'Searching the whole drive…',
  finished: ''
}

interface Props {
  scan: ScanStatus
  drive: Drive | null
  onUpdate: (s: ScanStatus) => void
  onNewScan: () => void
  onViewResults: () => void
}

export default function ScanningScreen({
  scan,
  drive,
  onUpdate,
  onNewScan,
  onViewResults
}: Props): React.JSX.Element {
  const [actionError, setActionError] = useState<string | null>(null)
  const paused = scan.state === 'paused'
  const finished = !(scan.state === 'running' || paused)
  const done = scan.state === 'done'

  const act = async (fn: (id: string) => Promise<ScanStatus>): Promise<void> => {
    try {
      onUpdate(await fn(scan.id))
      setActionError(null)
    } catch (err) {
      setActionError(errorMessage(err))
    }
  }

  const title = done
    ? 'Scan complete'
    : scan.state === 'cancelled'
      ? 'Scan stopped'
      : scan.state === 'failed'
        ? 'Scan failed'
        : `Scanning ${scan.label}…`

  const where = `${scan.driveId ? 'on' : 'in'} ${scan.label}`
  const live = !(finished || paused)
  const caption =
    scan.bytesTotal > 0
      ? live && scan.retrying
        ? `Reading again the parts the drive was slow or failed to read · ${formatBytes(scan.retryBytes)} left`
        : `${formatBytes(scan.bytesScanned)} of ${formatBytes(scan.bytesTotal)} scanned` +
          (live && scan.bytesPerSec ? ` · ${formatBytes(scan.bytesPerSec)}/s` : '') +
          (live && scan.retryBytes > 0
            ? ` · ${formatBytes(scan.retryBytes)} to read again at the end`
            : '')
      : PHASE_TEXT[scan.phase]

  return (
    <div className="screen">
      <div className="screen-scroll">
        <header className="page-header">
          <div className="eyebrow">{scan.mode === 'quick' ? 'Quick scan' : 'Deep scan'}</div>
          <h1>{title}</h1>
          <p>
            {finished
              ? scan.filesFound > 0
                ? `We found ${formatNumber(scan.filesFound)} files ${where}. Review them and choose what to recover.`
                : `No deleted files were found ${where}.`
              : 'You can look at files found so far while the scan keeps running.'}
          </p>
        </header>

        <section className="card scan-card">
          <div className="scan-top">
            <div className="scan-percent">
              {done ? <CheckCircle2 size={34} className="success-icon" /> : null}
              {scan.state === 'failed' ? <XCircle size={34} className="danger-icon" /> : null}
              {Math.round(scan.progress * 100)}
              <span>%</span>
            </div>
            <div className="scan-stats">
              <div>
                <div className="stat-value">{formatNumber(scan.filesFound)}</div>
                <div className="stat-label">Files found</div>
              </div>
              <div>
                <div className="stat-value">{formatDuration(scan.elapsedSecs)}</div>
                <div className="stat-label">Elapsed</div>
              </div>
              <div>
                <div className="stat-value">
                  {finished || scan.etaSecs === null ? '—' : formatDuration(scan.etaSecs)}
                </div>
                <div className="stat-label">Time left</div>
              </div>
            </div>
          </div>

          <div className={`progress ${paused ? 'paused' : ''} ${finished ? 'done' : ''}`}>
            <div className="progress-fill" style={{ width: `${scan.progress * 100}%` }} />
          </div>
          <div className="scan-caption muted small">
            <span>
              {paused ? 'Paused · ' : ''}
              {finished ? (scan.bytesTotal > 0 ? caption : '') : caption}
            </span>
            {drive && (
              <span>
                {drive.name} · {drive.fileSystem}
              </span>
            )}
          </div>
        </section>

        {scan.phase === 'permission' && !finished && (
          <div className="notice notice-info">
            <KeyRound size={16} />
            <div>
              <strong>Allow QuiteRecover to read the drive.</strong>{' '}
              {isMac
                ? 'Enter your Mac password in the window that just opened. QuiteRecover only reads the drive and never changes it.'
                : 'Confirm the Windows prompt to continue.'}
            </div>
          </div>
        )}

        {scan.warnings.map((w) => (
          <WarningNotice key={w.code} warning={w} />
        ))}
        {scan.error && (
          <div className="notice notice-warning">
            <AlertTriangle size={16} />
            <div>{scan.error}</div>
          </div>
        )}
        {actionError && (
          <div className="notice notice-warning">
            <AlertTriangle size={16} />
            <div>{actionError}</div>
          </div>
        )}

        <section className="section">
          <h2 className="section-title">{finished ? 'Found' : 'Found so far'}</h2>
          <div className="category-grid">
            {CATEGORY_ORDER.map((category) => {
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
                    <div className="category-count">{formatNumber(scan.counts[category] ?? 0)}</div>
                    <div className="muted small">{label}</div>
                  </div>
                </div>
              )
            })}
          </div>
        </section>
      </div>

      <footer className="action-bar">
        {finished ? (
          <>
            <button className="btn btn-ghost" onClick={onNewScan}>
              New scan
            </button>
            <button
              className="btn btn-primary btn-lg"
              disabled={scan.filesFound === 0}
              onClick={onViewResults}
            >
              View results
            </button>
          </>
        ) : (
          <>
            <div className="action-group">
              <button
                className="btn btn-secondary"
                onClick={() => act(paused ? engine.resume : engine.pause)}
              >
                {paused ? <Play size={16} /> : <Pause size={16} />}
                {paused ? 'Resume' : 'Pause'}
              </button>
              <button className="btn btn-danger-ghost" onClick={() => act(engine.cancel)}>
                <Square size={14} />
                Stop scan
              </button>
            </div>
            <button
              className="btn btn-primary btn-lg"
              disabled={scan.filesFound === 0}
              onClick={onViewResults}
            >
              View files found so far
            </button>
          </>
        )}
      </footer>
    </div>
  )
}
