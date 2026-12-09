import {
  AlertTriangle,
  CheckCircle2,
  Download,
  FileText,
  FolderOpen,
  HardDrive,
  Info,
  KeyRound,
  Layers,
  Loader2,
  MemoryStick,
  Monitor,
  RefreshCw,
  ShieldCheck,
  Trash2,
  Usb,
  Zap,
  type LucideIcon
} from 'lucide-react'
import type { Drive, DriveKind, Location, ScanMode } from '../types'
import { formatBytes } from '../lib/format'

const KIND: Record<DriveKind, { label: string; icon: LucideIcon }> = {
  internal: { label: 'Internal drive', icon: HardDrive },
  external: { label: 'External drive', icon: HardDrive },
  usb: { label: 'USB flash drive', icon: Usb },
  sd: { label: 'SD card', icon: MemoryStick }
}

const LOCATION_ICON: Record<string, LucideIcon> = {
  trash: Trash2,
  desktop: Monitor,
  downloads: Download,
  documents: FileText
}

const isMac = window.api.platform === 'darwin'

interface Props {
  /** null while loading */
  drives: Drive[] | null
  drivesError: string | null
  onRetry: () => void
  locations: Location[]
  selectedId: string | null
  onSelect: (id: string) => void
  mode: ScanMode
  onModeChange: (mode: ScanMode) => void
  startError: string | null
  onStart: () => void
  onScanLocation: (locationId: string) => void
  onScanFolder: () => void
}

export default function SelectDriveScreen({
  drives,
  drivesError,
  onRetry,
  locations,
  selectedId,
  onSelect,
  mode,
  onModeChange,
  startError,
  onStart,
  onScanLocation,
  onScanFolder
}: Props): React.JSX.Element {
  const selected = drives?.find((d) => d.id === selectedId)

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
          <h2 className="section-title section-title-row">
            Drives
            <button
              className="btn btn-ghost btn-sm"
              onClick={onRetry}
              title="Look for drives again"
            >
              <RefreshCw size={13} />
              Refresh
            </button>
          </h2>

          {drivesError && (
            <div className="notice notice-warning">
              <AlertTriangle size={16} />
              <div>
                <strong>Drives could not be listed.</strong> {drivesError}
              </div>
            </div>
          )}

          {drives === null && !drivesError && (
            <div className="empty">
              <Loader2 size={22} className="spin" />
              Looking for drives…
            </div>
          )}

          {drives && (
            <div className="drive-grid">
              {drives.map((drive) => {
                const { label, icon: Icon } = KIND[drive.kind]
                const usedPct =
                  drive.totalBytes > 0 ? (drive.usedBytes / drive.totalBytes) * 100 : 0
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
                        <span className="truncate">{drive.name}</span>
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
          )}
          {drives && drives.length === 0 && (
            <div className="empty">
              <Usb size={22} />
              No drives found. Connect the USB drive or memory card you want to recover from.
            </div>
          )}
        </section>

        <section className="section">
          <h2 className="section-title">Quick locations</h2>
          <div className="location-row">
            {locations.map((loc) => {
              const Icon = LOCATION_ICON[loc.id] ?? FolderOpen
              return (
                <button
                  key={loc.id}
                  className="location-chip"
                  onClick={() => onScanLocation(loc.id)}
                  title={loc.path ? `Find files deleted from ${loc.path}` : `Scan the ${loc.label}`}
                >
                  <Icon size={16} />
                  {loc.label}
                </button>
              )
            })}
            <button className="location-chip" onClick={onScanFolder}>
              <FolderOpen size={16} />
              Choose folder…
            </button>
          </div>
        </section>

        {startError && (
          <div className="notice notice-warning">
            <AlertTriangle size={16} />
            <div>
              <strong>The scan could not start.</strong> {startError}
            </div>
          </div>
        )}

        {selected && <DriveNotes drive={selected} mode={mode} />}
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

/** What the user should know about the selected drive before scanning it. */
function DriveNotes({ drive, mode }: { drive: Drive; mode: ScanMode }): React.JSX.Element | null {
  const internalApfs = drive.kind === 'internal' && drive.fileSystem === 'APFS'

  if (internalApfs) {
    return (
      <div className="notice notice-info">
        <Info size={16} />
        <div>
          <strong>Your Mac&apos;s internal drive is encrypted.</strong> macOS erases deleted files
          on it right away, so QuiteRecover can only bring back files that are still in the Trash.
          For USB drives, memory cards and external drives, a scan finds much more.
        </div>
      </div>
    )
  }
  return (
    <>
      {drive.rawAccess === 'askPassword' && (
        <div className="notice notice-info">
          <KeyRound size={16} />
          <div>
            <strong>macOS will ask for your password.</strong> To read {drive.name} directly,
            QuiteRecover needs permission once per scan. It still only reads the drive.
          </div>
        </div>
      )}
      {drive.rawAccess === 'needsAdmin' && (
        <div className="notice notice-warning">
          <AlertTriangle size={16} />
          <div>
            <strong>Run QuiteRecover as administrator.</strong> Windows only lets administrators
            read a whole drive. Without it, the scan can only check the Recycle Bin.
          </div>
        </div>
      )}
      {mode === 'quick' && drive.quickScan === 'trashOnly' && drive.rawAccess !== 'needsAdmin' && (
        <div className="notice notice-info">
          <Info size={16} />
          <div>
            <strong>Use a deep scan for this drive.</strong> On {drive.fileSystem} drives a quick
            scan only checks the {isMac ? 'Trash' : 'Recycle Bin'}. A deep scan searches the whole
            drive.
          </div>
        </div>
      )}
      {drive.isSsd && (
        <div className="notice notice-info">
          <Info size={16} />
          <div>
            <strong>{drive.name} is an SSD.</strong> SSDs erase deleted files on their own after a
            while, so files deleted long ago may not be found. Stop using the drive to improve your
            chances.
          </div>
        </div>
      )}
    </>
  )
}
