import { useEffect, useState } from 'react'
import { AlertTriangle, CheckCircle2, FolderOpen, Info, X } from 'lucide-react'
import type { FoundFile, RecoveryCheck, RecoveryStatus } from '../types'
import { formatBytes, formatNumber } from '../lib/format'
import { engine, errorMessage } from '../lib/engine'

interface Props {
  scanId: string
  /** Name of what was scanned, e.g. the drive name */
  sourceName: string
  files: FoundFile[]
  platform: string
  /** Bytes the Free plan can still recover */
  freeRemaining: number
  /** Called once when recovery ends, with what was actually saved */
  onRecovered: (count: number, bytes: number) => void
  onClose: () => void
}

export default function RecoverDialog({
  scanId,
  sourceName,
  files,
  platform,
  freeRemaining,
  onRecovered,
  onClose
}: Props): React.JSX.Element {
  const isMac = platform === 'darwin'
  const [destination, setDestination] = useState<string | null>(null)
  // The check result belongs to one destination; a stale one is ignored.
  const [checked, setChecked] = useState<{ dest: string; result: RecoveryCheck } | null>(null)
  const [keepFolders, setKeepFolders] = useState(true)
  const [allowSameDrive, setAllowSameDrive] = useState(false)
  const [status, setStatus] = useState<RecoveryStatus | null>(null)
  const [error, setError] = useState<string | null>(null)

  const check = checked && checked.dest === destination ? checked.result : null
  const totalSize = files.reduce((sum, f) => sum + f.size, 0)
  const running = status?.state === 'running'
  const finished = status !== null && !running
  const notEnoughSpace = check?.freeBytes != null && check.freeBytes < check.neededBytes
  const blocked = !destination || !check || notEnoughSpace || (check?.sameDrive && !allowSameDrive)

  // Default: a QuiteRecover folder on the Desktop.
  useEffect(() => {
    window.api.paths().then((p) => setDestination(`${p.desktop}${p.separator}QuiteRecover`))
  }, [])

  // Check the destination whenever it changes.
  useEffect(() => {
    if (!destination) return
    engine
      .checkRecovery(
        scanId,
        files.map((f) => f.id),
        destination
      )
      .then((result) => setChecked({ dest: destination, result }))
      .catch((err) => setError(errorMessage(err)))
  }, [destination, scanId, files])

  // Follow the recovery while it runs.
  useEffect(() => {
    if (!status || status.state !== 'running') return
    const timer = setInterval(() => {
      engine
        .recovery(status.id)
        .then((s) => {
          setStatus(s)
          if (s.state !== 'running') {
            // Files are copied in order, so the first `filesDone` were attempted.
            const failedIds = new Set(s.failed.map((f) => f.fileId))
            const saved = files.slice(0, s.filesDone).filter((f) => !failedIds.has(f.id))
            onRecovered(
              saved.length,
              saved.reduce((sum, f) => sum + f.size, 0)
            )
          }
        })
        .catch((err) => setError(errorMessage(err)))
    }, 300)
    return () => clearInterval(timer)
  }, [status, files, onRecovered])

  const chooseFolder = async (): Promise<void> => {
    const path = await window.api.chooseFolder('Choose where to save the recovered files')
    if (path) {
      setDestination(path)
      setAllowSameDrive(false)
    }
  }

  const start = async (): Promise<void> => {
    if (!destination) return
    setError(null)
    try {
      setStatus(
        await engine.startRecovery({
          scanId,
          fileIds: files.map((f) => f.id),
          destination,
          keepFolders,
          allowSameDrive
        })
      )
    } catch (err) {
      setError(errorMessage(err))
    }
  }

  const progress = status && status.bytesTotal > 0 ? status.bytesDone / status.bytesTotal : 0
  const saved = status ? status.filesDone - status.failed.length : 0

  return (
    <div className="dialog-backdrop" onClick={running ? undefined : onClose}>
      <div className="dialog" onClick={(e) => e.stopPropagation()}>
        {!running && (
          <button className="btn btn-icon btn-ghost dialog-close" onClick={onClose} title="Close">
            <X size={18} />
          </button>
        )}

        {!status && (
          <>
            <h2>Recover {formatNumber(files.length)} files</h2>
            <p className="muted">{formatBytes(totalSize)} will be saved to the folder below.</p>
            <p className="free-usage small">
              Free plan: this uses {formatBytes(totalSize)} of your {formatBytes(freeRemaining)}{' '}
              free recovery.
            </p>

            <label className="field-label">Save to</label>
            <div className="path-field">
              <FolderOpen size={16} />
              <span className="truncate" title={destination ?? ''}>
                {destination ?? '…'}
              </span>
              <button className="btn btn-secondary btn-sm" onClick={chooseFolder}>
                Change…
              </button>
            </div>

            {check?.sameDrive && (
              <div className="notice notice-warning">
                <AlertTriangle size={16} />
                <div>
                  <strong>Choose a different drive.</strong> This folder is on the same drive as the
                  files ({sourceName}). Saving here can overwrite files you still want back. Use an
                  external drive or USB stick instead.
                  <label className="checkbox-row compact">
                    <input
                      type="checkbox"
                      checked={allowSameDrive}
                      onChange={(e) => setAllowSameDrive(e.target.checked)}
                    />
                    Save here anyway
                  </label>
                </div>
              </div>
            )}
            {notEnoughSpace && check && (
              <div className="notice notice-warning">
                <AlertTriangle size={16} />
                <div>
                  <strong>Not enough space.</strong> The files need {formatBytes(check.neededBytes)}{' '}
                  but only {formatBytes(check.freeBytes ?? 0)} is free there.
                </div>
              </div>
            )}

            <label className="checkbox-row">
              <input
                type="checkbox"
                checked={keepFolders}
                onChange={(e) => setKeepFolders(e.target.checked)}
              />
              Keep the original folder structure
            </label>

            {error && (
              <div className="notice notice-warning">
                <AlertTriangle size={16} />
                <div>{error}</div>
              </div>
            )}

            <div className="dialog-actions">
              <button className="btn btn-ghost" onClick={onClose}>
                Cancel
              </button>
              <button className="btn btn-primary" disabled={blocked} onClick={start}>
                Recover
              </button>
            </div>
          </>
        )}

        {status && running && (
          <>
            <h2>Recovering files…</h2>
            <p className="muted">
              {formatNumber(status.filesDone)} of {formatNumber(status.filesTotal)} files ·{' '}
              {formatBytes(status.bytesDone)} of {formatBytes(status.bytesTotal)}
            </p>
            <div className="progress">
              <div className="progress-fill" style={{ width: `${progress * 100}%` }} />
            </div>
            <p className="muted small">Please keep the drive connected until this finishes.</p>
            <div className="dialog-actions">
              <button
                className="btn btn-ghost"
                onClick={() => engine.cancelRecovery(status.id).then(setStatus)}
              >
                Stop
              </button>
            </div>
          </>
        )}

        {status && finished && (
          <div className="dialog-done">
            {status.state === 'failed' ? (
              <AlertTriangle size={44} className="danger-icon" />
            ) : (
              <CheckCircle2 size={44} className="success-icon" />
            )}
            <h2>
              {status.state === 'failed'
                ? 'Recovery failed'
                : `${formatNumber(saved)} ${saved === 1 ? 'file' : 'files'} recovered`}
            </h2>
            <p className="muted">
              {status.error ?? `They are saved in ${status.destination}`}
              {status.state === 'cancelled' && ' (stopped early)'}
            </p>
            {status.failed.length > 0 && (
              <div className="notice notice-warning failed-list">
                <AlertTriangle size={16} />
                <div>
                  <strong>{formatNumber(status.failed.length)} could not be recovered:</strong>
                  <ul>
                    {status.failed.slice(0, 5).map((f) => (
                      <li key={f.fileId}>
                        {f.name} — {f.error}
                      </li>
                    ))}
                  </ul>
                </div>
              </div>
            )}
            {status.damaged.length > 0 && (
              <div className="notice notice-info failed-list">
                <Info size={16} />
                <div>
                  <strong>
                    {formatNumber(status.damaged.length)}{' '}
                    {status.damaged.length === 1 ? 'file has' : 'files have'} damaged parts:
                  </strong>{' '}
                  the drive could not read some of their sectors, so those parts are left empty.
                  They may open only partly.
                  <ul>
                    {status.damaged.slice(0, 5).map((f) => (
                      <li key={f.fileId}>
                        {f.name} — {formatBytes(f.missingBytes)} missing
                      </li>
                    ))}
                  </ul>
                </div>
              </div>
            )}
            <div className="dialog-actions center">
              {status.state !== 'failed' && (
                <button
                  className="btn btn-secondary"
                  onClick={() => window.api.openFolder(status.destination)}
                >
                  {isMac ? 'Show in Finder' : 'Show in Explorer'}
                </button>
              )}
              <button className="btn btn-primary" onClick={onClose}>
                Done
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  )
}
