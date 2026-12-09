// Sample data for designing the UI. Replaced by the real recovery engine later.
import type { Drive, FileCategory, FoundFile, RecoveryChance, ScanSession } from '../types'

const GB = 1000 ** 3

export function getMockDrives(platform: string): Drive[] {
  const isMac = platform === 'darwin'
  return [
    {
      id: 'internal',
      name: isMac ? 'Macintosh HD' : 'Local Disk',
      mount: isMac ? '/' : 'C:',
      kind: 'internal',
      fileSystem: isMac ? 'APFS' : 'NTFS',
      totalBytes: 494 * GB,
      usedBytes: 312 * GB,
      isSsd: true
    },
    {
      id: 'external',
      name: 'Samsung T7',
      mount: isMac ? '/Volumes/Samsung T7' : 'E:',
      kind: 'external',
      fileSystem: 'exFAT',
      totalBytes: 1000 * GB,
      usedBytes: 641 * GB,
      isSsd: false
    },
    {
      id: 'usb',
      name: 'SanDisk Ultra',
      mount: isMac ? '/Volumes/SANDISK' : 'F:',
      kind: 'usb',
      fileSystem: 'FAT32',
      totalBytes: 64 * GB,
      usedBytes: 22 * GB,
      isSsd: false
    },
    {
      id: 'sd',
      name: 'Canon EOS',
      mount: isMac ? '/Volumes/EOS_DIGITAL' : 'G:',
      kind: 'sd',
      fileSystem: 'exFAT',
      totalBytes: 128 * GB,
      usedBytes: 87 * GB,
      isSsd: false
    }
  ]
}

/** Totals shown while scanning (counts grow toward these). */
export const SCAN_TOTALS: Record<FileCategory, number> = {
  photo: 4210,
  video: 312,
  document: 1870,
  audio: 540,
  archive: 96,
  other: 5455
}

const NAMES: Record<FileCategory, string[]> = {
  photo: [
    'IMG_4021.JPG',
    'IMG_4022.JPG',
    'IMG_4035.HEIC',
    'Wedding_Day_018.jpg',
    'Beach sunset.png',
    'Screenshot 2026-11-02.png',
    'DSC_0912.NEF',
    'Family_Eid_2026.jpg'
  ],
  video: ['MVI_0331.MOV', 'Birthday party.mp4', 'Screen Recording.mov', 'GOPR0045.MP4'],
  document: [
    'Thesis_final_v3.docx',
    'Invoice_March.pdf',
    'Budget 2026.xlsx',
    'Passport scan.pdf',
    'Project proposal.pptx',
    'Notes.txt'
  ],
  audio: ['Voice memo 14.m4a', 'Podcast_ep12.mp3', 'Interview.wav'],
  archive: ['Photos backup.zip', 'Website.tar.gz', 'Old projects.rar'],
  other: ['FILE0042.dat', 'FILE0107.dat', 'database.sqlite', 'setup.dmg']
}

const FOLDERS: Record<FileCategory, string[]> = {
  photo: ['/Pictures/Camera', '/DCIM/100CANON', '/Desktop'],
  video: ['/Movies', '/DCIM/100CANON'],
  document: ['/Documents/University', '/Documents/Work', '/Downloads'],
  audio: ['/Music', '/Documents/Recordings'],
  archive: ['/Downloads', '/Documents/Backups'],
  other: ['/Downloads']
}

const SIZE_RANGE: Record<FileCategory, [number, number]> = {
  photo: [1.2e6, 8e6],
  video: [40e6, 900e6],
  document: [30e3, 6e6],
  audio: [800e3, 25e6],
  archive: [5e6, 400e6],
  other: [10e3, 50e6]
}

const CHANCES: RecoveryChance[] = ['excellent', 'excellent', 'good', 'excellent', 'poor', 'good']

// Small deterministic pseudo-random generator so the list looks the same every time.
function seeded(seed: number): () => number {
  let s = seed
  return () => {
    s = (s * 1664525 + 1013904223) % 2 ** 32
    return s / 2 ** 32
  }
}

function buildFiles(): FoundFile[] {
  const rand = seeded(42)
  const files: FoundFile[] = []
  let id = 0
  for (const category of Object.keys(NAMES) as FileCategory[]) {
    for (const name of NAMES[category]) {
      const [min, max] = SIZE_RANGE[category]
      const lost = rand() < 0.2
      const day = 1 + Math.floor(rand() * 28)
      const month = 1 + Math.floor(rand() * 11)
      files.push({
        id: String(id++),
        name: lost ? `FILE${String(1000 + id).slice(1)}.${name.split('.').pop()}` : name,
        category,
        size: Math.round(min + rand() * (max - min)),
        modified: new Date(Date.UTC(2026, month - 1, day)).toISOString(),
        path: lost ? null : FOLDERS[category][Math.floor(rand() * FOLDERS[category].length)],
        chance: CHANCES[Math.floor(rand() * CHANCES.length)]
      })
    }
  }
  return files
}

export const MOCK_FILES: FoundFile[] = buildFiles()

export const MOCK_HISTORY: ScanSession[] = [
  {
    id: 's1',
    driveName: 'Canon EOS',
    mode: 'deep',
    date: '2026-12-07T15:20:00Z',
    filesFound: 3214,
    filesRecovered: 148
  },
  {
    id: 's2',
    driveName: 'SanDisk Ultra',
    mode: 'quick',
    date: '2026-12-02T09:05:00Z',
    filesFound: 412,
    filesRecovered: 12
  },
  {
    id: 's3',
    driveName: 'Samsung T7',
    mode: 'deep',
    date: '2026-11-21T18:42:00Z',
    filesFound: 18730,
    filesRecovered: 0
  }
]
