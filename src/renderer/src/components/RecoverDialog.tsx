import { useEffect, useState } from 'react'
import { AlertTriangle, CheckCircle2, FolderOpen, X } from 'lucide-react'
import type { Drive, FoundFile } from '../types'
import { formatBytes, formatNumber } from '../lib/format'

type Phase = 'confirm' | 'recovering'

interface Props {
  drive: Drive
  files: FoundFile[]
  platform: string
  /** Bytes the Free plan can still recover */
  freeRemaining: number
  /** Called when recovery starts, with the total size */
  onStart: (bytes: number) => void
  onClose: () => void
}

export default function RecoverDialog({
  drive,
  files,
  platform,
  freeRemaining,
  onStart,
  onClose
}: Props): React.JSX.Element {
  const isMac = platform === 'darwin'
  const [phase, setPhase] = useState<Phase>('confirm')
  const [progress, setProgress] = useState(0)
  const done = phase === 'recovering' && progress >= 1
  const running = phase === 'recovering' && !done
  const [keepFolders, setKeepFolders] = useState(true)

  const destination = isMac ? '~/Desktop/QuiteRecover' : 'C:\\Users\\You\\Desktop\\QuiteRecover'
  // The desktop folder lives on the internal drive. Saving there while recovering
  // from the internal drive can overwrite the very files we are trying to get back.
  const sameDrive = drive.kind === 'internal'
  const totalSize = files.reduce((sum, f) => sum + f.size, 0)

  useEffect(() => {
    if (!running) return
    const timer = setInterval(() => setProgress((p) => Math.min(p + 0.04, 1)), 80)
    return () => clearInterval(timer)
  }, [running])

  const recoveredCount = Math.round(files.length * progress)

  return (
    <div className="dialog-backdrop" onClick={running ? undefined : onClose}>
      <div className="dialog" onClick={(e) => e.stopPropagation()}>
        {!running && (
          <button className="btn btn-icon btn-ghost dialog-close" onClick={onClose} title="Close">
            <X size={18} />
          </button>
        )}

        {phase === 'confirm' && (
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
              <span className="truncate">{destination}</span>
              <button className="btn btn-secondary btn-sm">Change…</button>
            </div>

            {sameDrive && (
              <div className="notice notice-warning">
                <AlertTriangle size={16} />
                <div>
                  <strong>Choose a different drive.</strong> This folder is on {drive.name}, the
                  drive you are recovering from. Saving here can overwrite files you still want
                  back. Use an external drive or USB stick instead.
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

            <div className="dialog-actions">
              <button className="btn btn-ghost" onClick={onClose}>
                Cancel
              </button>
              <button
                className="btn btn-primary"
                onClick={() => {
                  onStart(totalSize)
                  setPhase('recovering')
                }}
              >
                Recover
              </button>
            </div>
          </>
        )}

        {running && (
          <>
            <h2>Recovering files…</h2>
            <p className="muted">
              {formatNumber(recoveredCount)} of {formatNumber(files.length)} files ·{' '}
              {formatBytes(totalSize * progress)} of {formatBytes(totalSize)}
            </p>
            <div className="progress">
              <div className="progress-fill" style={{ width: `${progress * 100}%` }} />
            </div>
            <p className="muted small">Please keep the drive connected until this finishes.</p>
          </>
        )}

        {done && (
          <div className="dialog-done">
            <CheckCircle2 size={44} className="success-icon" />
            <h2>{formatNumber(files.length)} files recovered</h2>
            <p className="muted">They are saved in {destination}</p>
            <div className="dialog-actions center">
              <button className="btn btn-secondary">
                {isMac ? 'Show in Finder' : 'Show in Explorer'}
              </button>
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
