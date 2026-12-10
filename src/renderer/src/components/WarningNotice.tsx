import { AlertTriangle, Info } from 'lucide-react'
import type { EngineWarning } from '../types'

const SERIOUS = [
  'full_disk_access',
  'needs_admin',
  'permission_denied',
  'fake_capacity',
  'disconnected'
]

/** A warning from the engine, with an action button where one helps. */
export function WarningNotice({ warning }: { warning: EngineWarning }): React.JSX.Element {
  const serious = SERIOUS.includes(warning.code)
  return (
    <div className={`notice ${serious ? 'notice-warning' : 'notice-info'}`}>
      {serious ? <AlertTriangle size={16} /> : <Info size={16} />}
      <div>
        {warning.message}
        {warning.code === 'full_disk_access' && (
          <div className="notice-actions">
            <button
              className="btn btn-secondary btn-sm"
              onClick={() => window.api.openFullDiskAccess()}
            >
              Open System Settings
            </button>
          </div>
        )}
      </div>
    </div>
  )
}
