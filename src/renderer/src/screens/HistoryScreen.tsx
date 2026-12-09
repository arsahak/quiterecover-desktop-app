import { ChevronRight, FolderOpen, HardDrive, History } from 'lucide-react'
import type { ScanStatus } from '../types'
import { formatDate, formatNumber } from '../lib/format'

interface Props {
  sessions: ScanStatus[]
  /** Files recovered per scan id */
  recovered: Record<string, number>
  onOpen: (scanId: string) => void
}

const STATE_LABEL: Record<ScanStatus['state'], string> = {
  running: 'Running',
  paused: 'Paused',
  done: '',
  cancelled: 'Stopped',
  failed: 'Failed'
}

export default function HistoryScreen({ sessions, recovered, onOpen }: Props): React.JSX.Element {
  return (
    <div className="screen">
      <div className="screen-scroll">
        <header className="page-header">
          <h1>Scan history</h1>
          <p>
            Open a scan from this session to see its results again without scanning the drive from
            scratch. Scans are kept until you quit QuiteRecover.
          </p>
        </header>

        {sessions.length === 0 ? (
          <div className="empty">
            <History size={22} />
            No scans yet. Scans you run appear here.
          </div>
        ) : (
          <div className="card list-card">
            {sessions.map((s) => (
              <button key={s.id} className="history-row" onClick={() => onOpen(s.id)}>
                <div className="drive-icon kind-external small">
                  {s.driveId ? <HardDrive size={18} /> : <FolderOpen size={18} />}
                </div>
                <div className="history-main">
                  <div className="history-title">{s.label}</div>
                  <div className="muted small">
                    {s.mode === 'quick' ? 'Quick scan' : 'Deep scan'} · {formatDate(s.startedAt)}
                    {STATE_LABEL[s.state] && ` · ${STATE_LABEL[s.state]}`}
                  </div>
                </div>
                <div className="history-stat">
                  <div>{formatNumber(s.filesFound)}</div>
                  <div className="muted small">found</div>
                </div>
                <div className="history-stat">
                  <div>{formatNumber(recovered[s.id] ?? 0)}</div>
                  <div className="muted small">recovered</div>
                </div>
                <ChevronRight size={18} className="muted" />
              </button>
            ))}
          </div>
        )}
      </div>
    </div>
  )
}
