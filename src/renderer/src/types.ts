export type DriveKind = 'internal' | 'external' | 'usb' | 'sd'

export interface Drive {
  id: string
  name: string
  /** Mount point or drive letter, e.g. "/" or "C:" */
  mount: string
  kind: DriveKind
  fileSystem: string
  totalBytes: number
  usedBytes: number
  isSsd: boolean
}

export type ScanMode = 'quick' | 'deep'

export type FileCategory = 'photo' | 'video' | 'document' | 'audio' | 'archive' | 'other'

export type RecoveryChance = 'excellent' | 'good' | 'poor'

export interface FoundFile {
  id: string
  name: string
  category: FileCategory
  size: number
  modified: string
  /** Original folder, or null when only the file content was found (no name/folder) */
  path: string | null
  chance: RecoveryChance
}

export interface ScanSession {
  id: string
  driveName: string
  mode: ScanMode
  date: string
  filesFound: number
  filesRecovered: number
}
