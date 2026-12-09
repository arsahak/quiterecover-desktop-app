import {
  CheckCircle2,
  Download,
  FolderOpen,
  HardDrive,
  Info,
  MemoryStick,
  Monitor,
  ShieldCheck,
  Trash2,
  Usb,
  Zap,
  Layers,
  type LucideIcon
} from 'lucide-react'
import type { Drive, DriveKind, ScanMode } from '../types'
import { formatBytes } from '../lib/format'

const KIND: Record<DriveKind, { label: string; icon: LucideIcon }> = {
  internal: { label: 'Internal drive', icon: HardDrive },
  external: { label: 'External drive', icon: HardDrive },
  usb: { label: 'USB flash drive', icon: Usb },
  sd: { label: 'SD card', icon: MemoryStick }
}

const QUICK_LOCATIONS: { label: string; icon: LucideIcon }[] = [
  { label: 'Trash', icon: Trash2 },
  { label: 'Desktop', icon: Monitor },
  { label: 'Downloads', icon: Download },
  { label: 'Choose folder…', icon: FolderOpen }
]

interface Props {
  drives: Drive[]
  selectedId: string | null
  onSelect: (id: string) => void
  mode: ScanMode
  onModeChange: (mode: ScanMode) => void
  onStart: () => void
}

export default function SelectDriveScreen({
  drives,
  selectedId,
  onSelect,
  mode,
  onModeChange,
  onStart
}: Props): React.JSX.Element {
  const selected = drives.find((d) => d.id === selectedId)

  return (
    <div className="screen">
      <div className="screen-scroll">
        <header className="page-header">
          <h1>Where did you lose your files?</h1>
          <p>
            Choose a drive to scan. <ShieldCheck size={14} className="inline-icon" /> QuiteRecover
            only reads from it and never changes anything on it.
          </p>
        </header>

        <section className="section">
          <h2 className="section-title">Drives</h2>
          <div className="drive-grid">
            {drives.map((drive) => {
              const { label, icon: Icon } = KIND[drive.kind]
              const usedPct = (drive.usedBytes / drive.totalBytes) * 100
              const isSelected = drive.id === selectedId
              return (
                <button
                  key={drive.id}
                  className={`drive-card ${isSelected ? 'selected' : ''}`}
                  onClick={() => onSelect(drive.id)}
                >
                  <div className={`drive-icon kind-${drive.kind}`}>
                    <Icon size={22} />
                  </div>
                  <div className="drive-body">
                    <div className="drive-name">
                      {drive.name}
                      <span className="tag">{drive.fileSystem}</span>
                    </div>
                    <div className="muted small truncate">
                      {label} · {drive.mount}
                    </div>
                    <div className="capacity">
                      <div className="capacity-fill" style={{ width: `${usedPct}%` }} />
                    </div>
                    <div className="muted small">
                      {formatBytes(drive.usedBytes)} used of {formatBytes(drive.totalBytes)}
                    </div>
                  </div>
                  {isSelected && <CheckCircle2 className="drive-check" size={20} />}
                </button>
              )
            })}
          </div>
        </section>

        <section className="section">
          <h2 className="section-title">Quick locations</h2>
          <div className="location-row">
            {QUICK_LOCATIONS.map(({ label, icon: Icon }) => (
              <button key={label} className="location-chip">
                <Icon size={16} />
                {label}
              </button>
            ))}
          </div>
        </section>

        {selected?.isSsd && (
          <div className="notice notice-info">
            <Info size={16} />
            <div>
              <strong>{selected.name} is an SSD.</strong> SSDs erase deleted files on their own
              after a while, so files deleted long ago may not be found. Stop using the drive to
              improve your chances.
            </div>
          </div>
        )}
      </div>

      <footer className="action-bar">
        <div className="mode-picker">
          <button
            className={`mode-option ${mode === 'quick' ? 'active' : ''}`}
            onClick={() => onModeChange('quick')}
          >
            <Zap size={18} />
            <div>
              <div className="mode-title">Quick scan</div>
              <div className="muted small">A few minutes · recently deleted files</div>
            </div>
          </button>
          <button
            className={`mode-option ${mode === 'deep' ? 'active' : ''}`}
            onClick={() => onModeChange('deep')}
          >
            <Layers size={18} />
            <div>
              <div className="mode-title">Deep scan</div>
              <div className="muted small">Longer · formatted or corrupted drives</div>
            </div>
          </button>
        </div>
        <button className="btn btn-primary btn-lg" disabled={!selected} onClick={onStart}>
          Start scan
        </button>
      </footer>
    </div>
  )
}
