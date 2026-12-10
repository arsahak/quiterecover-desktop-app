// Shapes of the data the local recovery engine (engine/) sends. Keep in sync with
// engine/src/model.rs, drives.rs, scan.rs and recover.rs.

export type DriveKind = 'internal' | 'external' | 'usb' | 'sd'

/** ok: readable now · askPassword: macOS asks for the admin password when the scan starts ·
 *  needsAdmin: Windows, app must run as administrator · unsupported: not possible */
export type RawAccess = 'ok' | 'askPassword' | 'needsAdmin' | 'unsupported'

export interface Drive {
  id: string
  name: string
  /** Mount point or drive letter, e.g. "/" or "E:\" */
  mount: string
  kind: DriveKind
  fileSystem: string
  totalBytes: number
  usedBytes: number
  isSsd: boolean
  rawAccess: RawAccess
  /** full: quick scan reads the file system · trashOnly: it only checks the Trash */
  quickScan: 'full' | 'trashOnly'
}

export interface Location {
  id: string
  label: string
  path: string | null
}

export type ScanMode = 'quick' | 'deep'

export type ScanTarget =
  | { type: 'drive'; driveId: string }
  | { type: 'location'; locationId: string }
  | { type: 'folder'; path: string }

export type FileCategory = 'photo' | 'video' | 'document' | 'audio' | 'archive' | 'other'

export type RecoveryChance = 'excellent' | 'good' | 'poor'

/** trash: still in the Trash · filesystem: deleted, name known · carved: found by content, name lost */
export type FoundVia = 'trash' | 'filesystem' | 'carved'

export interface FoundFile {
  id: string
  name: string
  category: FileCategory
  size: number
  modified: string | null
  /** Original folder, or null when only the file content was found (no name/folder) */
  path: string | null
  chance: RecoveryChance
  foundVia: FoundVia
  previewable: boolean
}

export interface EngineWarning {
  code:
    | 'full_disk_access'
    | 'needs_admin'
    | 'permission_denied'
    | 'quick_limited'
    | 'encrypted_drive'
    | 'read_errors'
    | 'fake_capacity'
    | 'disconnected'
    | string
  message: string
}

export type ScanState = 'running' | 'paused' | 'done' | 'cancelled' | 'failed'
export type ScanPhase = 'starting' | 'permission' | 'trash' | 'fileSystem' | 'deepScan' | 'finished'

export interface ScanStatus {
  id: string
  label: string
  driveId: string | null
  mode: ScanMode
  state: ScanState
  phase: ScanPhase
  progress: number
  bytesScanned: number
  bytesTotal: number
  filesFound: number
  counts: Record<FileCategory, number>
  elapsedSecs: number
  etaSecs: number | null
  /** Read speed during the deep scan. */
  bytesPerSec: number | null
  /** The deep scan is going back over areas the drive was slow or failed to read. */
  retrying: boolean
  /** Bytes the deep scan has left to read again. */
  retryBytes: number
  startedAt: string
  warnings: EngineWarning[]
  error: string | null
}

export interface RecoveryCheck {
  sameDrive: boolean
  neededBytes: number
  freeBytes: number | null
}

export interface RecoveryStatus {
  id: string
  scanId: string
  state: 'running' | 'done' | 'cancelled' | 'failed'
  destination: string
  filesTotal: number
  filesDone: number
  bytesTotal: number
  bytesDone: number
  failed: { fileId: string; name: string; error: string }[]
  /** Recovered, but with parts the drive could not read (left empty). */
  damaged: { fileId: string; name: string; missingBytes: number }[]
  error: string | null
}
