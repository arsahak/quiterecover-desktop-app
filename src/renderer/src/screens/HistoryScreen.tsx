import { ChevronRight, HardDrive } from 'lucide-react'
import type { ScanSession } from '../types'
import { formatDate, formatNumber } from '../lib/format'

interface Props {
  sessions: ScanSession[]
}

export default function HistoryScreen({ sessions }: Props): React.JSX.Element {
  return (
    <div className="screen">
      <div className="screen-scroll">
        <header className="page-header">
          <h1>Scan history</h1>
          <p>Open a past scan to see its results again without scanning the drive from scratch.</p>
        </header>

        <div className="card list-card">
          {sessions.map((s) => (
            <button key={s.id} className="history-row">
              <div className="drive-icon kind-external small">
                <HardDrive size={18} />
              </div>
              <div className="history-main">
                <div className="history-title">{s.driveName}</div>
                <div className="muted small">
                  {s.mode === 'quick' ? 'Quick scan' : 'Deep scan'} · {formatDate(s.date)}
                </div>
              </div>
              <div className="history-stat">
                <div>{formatNumber(s.filesFound)}</div>
                <div className="muted small">found</div>
              </div>
              <div className="history-stat">
                <div>{formatNumber(s.filesRecovered)}</div>
                <div className="muted small">recovered</div>
              </div>
              <ChevronRight size={18} className="muted" />
            </button>
          ))}
        </div>
      </div>
    </div>
  )
}
