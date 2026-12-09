import { Archive, File, FileText, Film, Image, Music, type LucideIcon } from 'lucide-react'
import type { FileCategory } from '../types'

export interface CategoryInfo {
  label: string
  icon: LucideIcon
  /** CSS color variable name */
  color: string
}

export const CATEGORIES: Record<FileCategory, CategoryInfo> = {
  photo: { label: 'Photos', icon: Image, color: 'var(--cat-photo)' },
  video: { label: 'Videos', icon: Film, color: 'var(--cat-video)' },
  document: { label: 'Documents', icon: FileText, color: 'var(--cat-document)' },
  audio: { label: 'Audio', icon: Music, color: 'var(--cat-audio)' },
  archive: { label: 'Archives', icon: Archive, color: 'var(--cat-archive)' },
  other: { label: 'Other', icon: File, color: 'var(--cat-other)' }
}

export const CATEGORY_ORDER: FileCategory[] = [
  'photo',
  'video',
  'document',
  'audio',
  'archive',
  'other'
]
