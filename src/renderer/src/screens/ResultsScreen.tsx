import { useEffect, useMemo, useState } from 'react'
import {
  AlertTriangle,
  ArrowLeft,
  FileQuestion,
  FolderClosed,
  LayoutList,
  Loader2,
  Search,
  Trash2,
  Undo2,
  type LucideIcon
} from 'lucide-react'
import type { FileCategory, FoundFile, FoundVia, RecoveryChance, ScanStatus } from '../types'
import { CATEGORIES, CATEGORY_ORDER } from '../lib/categories'
import { formatBytes, formatDate, formatNumber } from '../lib/format'
import { engine, errorMessage } from '../lib/engine'
import { WarningNotice } from '../components/WarningNotice'
import { FileThumb } from '../components/FileThumb'

type SourceFilter = 'all' | FoundVia
type SortKey = 'found' | 'name' | 'size' | 'modified'

const isMac = window.api.platform === 'darwin'

const SOURCES: { id: SourceFilter; label: string; icon: LucideIcon }[] = [
  { id: 'all', label: 'All locations', icon: LayoutList },
  { id: 'trash', label: isMac ? 'In the Trash' : 'In the Recycle Bin', icon: Trash2 },
  { id: 'filesystem', label: 'Deleted files', icon: Undo2 },
  { id: 'carved', label: 'Lost files (no name)', icon: FileQuestion }
]

const CHANCE_LABEL: Record<RecoveryChance, string> = {
  excellent: 'Excellent',
  good: 'Good',
  poor: 'Poor'
}

/** Rows drawn at once; more appear with "Show more". Keeps huge scans fast. */
const PAGE = 400

interface Props {
  scan: ScanStatus
  files: FoundFile[]
  onBack: () => void
  onRecover: (files: FoundFile[]) => void
  /** Bytes the Free plan can still recover */
  freeRemaining: number
  onUpgrade: () => void
}

export default function ResultsScreen({
  scan,
  files,
  onBack,
  onRecover,
  freeRemaining,
  onUpgrade
}: Props): React.JSX.Element {
  const [category, setCategory] = useState<FileCategory | 'all'>('all')
  const [source, setSource] = useState<SourceFilter>('all')
  const [query, setQuery] = useState('')
  const [sort, setSort] = useState<SortKey>('found')
  // How many rows to draw, per filter combination: changing a filter starts over.
  const filterKey = `${category}|${source}|${query}|${sort}`
  const [more, setMore] = useState<{ key: string; rows: number }>({ key: '', rows: PAGE })
  const shown = more.key === filterKey ? more.rows : PAGE
  const [checked, setChecked] = useState<Set<string>>(new Set())
  const [previewId, setPreviewId] = useState<string | null>(null)
  const running = scan.state === 'running' || scan.state === 'paused'

  const visible = useMemo(() => {
    const q = query.trim().toLowerCase()
    const list = files.filter(
      (f) =>
        (category === 'all' || f.category === category) &&
        (source === 'all' || f.foundVia === source) &&
        (q === '' || f.name.toLowerCase().includes(q) || (f.path ?? '').toLowerCase().includes(q))
    )
    if (sort === 'name') list.sort((a, b) => a.name.localeCompare(b.name))
    if (sort === 'size') list.sort((a, b) => b.size - a.size)
    if (sort === 'modified') list.sort((a, b) => (b.modified ?? '').localeCompare(a.modified ?? ''))
    return list
  }, [files, category, source, query, sort])

  const counts = useMemo(() => {
    const c: Record<string, number> = {}
    for (const f of files) {
      c[f.category] = (c[f.category] ?? 0) + 1
      c[f.foundVia] = (c[f.foundVia] ?? 0) + 1
    }
    return c
  }, [files])

  const selectedFiles = useMemo(() => files.filter((f) => checked.has(f.id)), [files, checked])
  const selectedSize = selectedFiles.reduce((sum, f) => sum + f.size, 0)
  const overLimit = selectedSize > freeRemaining
  const allVisibleChecked = visible.length > 0 && visible.every((f) => checked.has(f.id))
  const preview = files.find((f) => f.id === previewId) ?? visible[0] ?? null

  const toggle = (id: string): void => {
    setChecked((prev) => {
      const next = new Set(prev)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  }

  const toggleAll = (): void => {
    setChecked((prev) => {
      const next = new Set(prev)
      for (const f of visible) {
        if (allVisibleChecked) next.delete(f.id)
        else next.add(f.id)
      }
      return next
    })
  }

  return (
    <div className="screen">
      <header className="results-header">
        <button className="btn btn-icon btn-ghost" onClick={onBack} title="Back">
          <ArrowLeft size={18} />
        </button>
        <div className="results-title">
          <h1>Scan results</h1>
          <span className="muted small">
            {scan.label} · {formatNumber(files.length)} files found
            {running && (
              <>
                {' '}
                · <Loader2 size={12} className="spin inline-icon" /> still scanning (
                {Math.round(scan.progress * 100)}%)
              </>
            )}
          </span>
        </div>
        <select
          className="sort-select"
          value={sort}
          onChange={(e) => setSort(e.target.value as SortKey)}
          title="Sort files"
        >
          <option value="found">Order found</option>
          <option value="name">Name</option>
          <option value="size">Largest first</option>
          <option value="modified">Newest first</option>
        </select>
        <div className="search">
          <Search size={15} />
          <input
            placeholder="Search files"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        </div>
      </header>

      <div className="results-body">
        {/* Filters */}
        <aside className="filters">
          <div className="filter-group">
            <div className="filter-heading">File type</div>
            <button
              className={`filter-item ${category === 'all' ? 'active' : ''}`}
              onClick={() => setCategory('all')}
            >
              <FolderClosed size={16} />
              <span>All files</span>
              <span className="count">{formatNumber(files.length)}</span>
            </button>
            {CATEGORY_ORDER.map((c) => {
              const { label, icon: Icon, color } = CATEGORIES[c]
              return (
                <button
                  key={c}
                  className={`filter-item ${category === c ? 'active' : ''}`}
                  onClick={() => setCategory(c)}
                >
                  <Icon size={16} style={{ color }} />
                  <span>{label}</span>
                  <span className="count">{formatNumber(counts[c] ?? 0)}</span>
                </button>
              )
            })}
          </div>

          <div className="filter-group">
            <div className="filter-heading">Found as</div>
            {SOURCES.map(({ id, label, icon: Icon }) => (
              <button
                key={id}
                className={`filter-item ${source === id ? 'active' : ''}`}
                onClick={() => setSource(id)}
              >
                <Icon size={16} />
                <span>{label}</span>
                {id !== 'all' && <span className="count">{formatNumber(counts[id] ?? 0)}</span>}
              </button>
            ))}
          </div>
        </aside>

        {/* File list */}
        <section className="file-list">
          {scan.warnings.length > 0 && (
            <div className="results-notices">
              {scan.warnings.map((w) => (
                <WarningNotice key={w.code} warning={w} />
              ))}
            </div>
          )}
          <div className="file-row file-head">
            <input type="checkbox" checked={allVisibleChecked} onChange={toggleAll} />
            <span>Name</span>
            <span>Size</span>
            <span>Modified</span>
            <span>Chance</span>
          </div>
          <div className="file-rows">
            {visible.slice(0, shown).map((f) => {
              return (
                <div
                  key={f.id}
                  className={`file-row ${preview?.id === f.id ? 'active' : ''} ${checked.has(f.id) ? 'checked' : ''}`}
                  onClick={() => setPreviewId(f.id)}
                >
                  <input
                    type="checkbox"
                    checked={checked.has(f.id)}
                    onChange={() => toggle(f.id)}
                    onClick={(e) => e.stopPropagation()}
                  />
                  <span className="file-name" title={f.path ? `${f.path}/${f.name}` : f.name}>
                    <FileThumb scanId={scan.id} file={f} />
                    <span className="truncate">{f.name}</span>
                  </span>
                  <span className="muted">{formatBytes(f.size)}</span>
                  <span className="muted">{f.modified ? formatDate(f.modified) : '—'}</span>
                  <span>
                    <span className={`chance chance-${f.chance}`}>{CHANCE_LABEL[f.chance]}</span>
                  </span>
                </div>
              )
            })}
            {visible.length > shown && (
              <div className="show-more">
                <button
                  className="btn btn-secondary btn-sm"
                  onClick={() => setMore({ key: filterKey, rows: shown + PAGE })}
                >
                  Show more ({formatNumber(visible.length - shown)} left)
                </button>
              </div>
            )}
            {visible.length === 0 && (
              <div className="empty">
                {running ? <Loader2 size={22} className="spin" /> : <Search size={22} />}
                {running && files.length === 0
                  ? 'Looking for files…'
                  : 'No files match your filters.'}
              </div>
            )}
          </div>
        </section>

        {/* Preview */}
        <aside className="preview">
          {preview ? (
            <PreviewPanel scanId={scan.id} file={preview} />
          ) : (
            <div className="empty">Select a file to preview it.</div>
          )}
        </aside>
      </div>

      <footer className="action-bar">
        <div className="muted">
          {checked.size === 0 ? (
            'Select the files you want to recover'
          ) : (
            <>
              <strong className="text">{formatNumber(checked.size)} selected</strong> ·{' '}
              {formatBytes(selectedSize)}
            </>
          )}
        </div>
        <div className="action-group align-center">
          {overLimit ? (
            <span className="limit-warning">
              <AlertTriangle size={15} />
              {formatBytes(selectedSize - freeRemaining)} over your free limit
            </span>
          ) : (
            <span className="muted small">{formatBytes(freeRemaining)} free recovery left</span>
          )}
          {overLimit ? (
            <button className="btn btn-primary btn-lg" onClick={onUpgrade}>
              Upgrade to recover
            </button>
          ) : (
            <button
              className="btn btn-primary btn-lg"
              disabled={checked.size === 0}
              onClick={() => onRecover(selectedFiles)}
            >
              Recover{checked.size > 0 ? ` ${formatNumber(checked.size)} files` : ''}
            </button>
          )}
        </div>
      </footer>
    </div>
  )
}

type PreviewKind = 'image' | 'video' | 'audio' | 'text' | null

function previewKind(f: FoundFile): PreviewKind {
  if (!f.previewable) return null
  const ext = f.name.split('.').pop()?.toLowerCase() ?? ''
  if (['jpg', 'jpeg', 'png', 'gif', 'webp', 'bmp', 'avif'].includes(ext)) return 'image'
  if (['mp4', 'm4v', 'mov', 'webm'].includes(ext)) return 'video'
  if (['mp3', 'wav', 'm4a', 'ogg', 'flac'].includes(ext)) return 'audio'
  if (['txt', 'csv', 'md'].includes(ext)) return 'text'
  return null
}

function FilePreview({ scanId, file }: { scanId: string; file: FoundFile }): React.JSX.Element {
  const kind = previewKind(file)
  const { icon: Icon, color } = CATEGORIES[file.category]
  // Mounted once per file (key = file id), so state starts fresh for each one.
  const [url, setUrl] = useState<string | null>(null)
  const [text, setText] = useState<string | null>(null)
  const [state, setState] = useState<'idle' | 'loading' | 'error'>(kind ? 'loading' : 'idle')

  useEffect(() => {
    if (!kind) return
    let cancelled = false
    let made: string | null = null
    engine
      .preview(scanId, file.id)
      .then(({ bytes, type }) => {
        if (cancelled) return
        if (kind === 'text') {
          setText(new TextDecoder().decode(bytes.subarray(0, 8000)))
          setUrl('text')
        } else {
          made = URL.createObjectURL(new Blob([bytes as BlobPart], { type }))
          setUrl(made)
        }
        setState('idle')
      })
      .catch((err) => {
        console.warn('preview failed', errorMessage(err))
        if (!cancelled) setState('error')
      })
    return () => {
      cancelled = true
      if (made) URL.revokeObjectURL(made)
    }
  }, [scanId, file.id, kind])

  const fallback = (
    <div
      className="preview-thumb"
      style={{
        color,
        background: `linear-gradient(135deg, color-mix(in srgb, ${color} 22%, transparent), color-mix(in srgb, ${color} 4%, transparent))`
      }}
    >
      {state === 'loading' ? (
        <Loader2 size={32} className="spin" />
      ) : (
        <Icon size={44} strokeWidth={1.5} />
      )}
    </div>
  )

  if (!url) return fallback
  if (kind === 'image')
    return (
      <div className="preview-thumb preview-media">
        <img src={url} alt="" onError={() => setUrl(null)} />
      </div>
    )
  if (kind === 'video')
    return (
      <div className="preview-thumb preview-media">
        <video src={url} controls onError={() => setUrl(null)} />
      </div>
    )
  if (kind === 'audio')
    return (
      <>
        {fallback}
        <audio className="preview-audio" src={url} controls />
      </>
    )
  if (kind === 'text') return <pre className="preview-text">{text}</pre>
  return fallback
}

function PreviewPanel({ scanId, file }: { scanId: string; file: FoundFile }): React.JSX.Element {
  const { label } = CATEGORIES[file.category]
  return (
    <>
      <FilePreview key={file.id} scanId={scanId} file={file} />
      <h3 className="preview-name">{file.name}</h3>
      <span className={`chance chance-${file.chance}`}>{CHANCE_LABEL[file.chance]} chance</span>

      <dl className="details">
        <dt>Type</dt>
        <dd>{label.replace(/s$/, '')}</dd>
        <dt>Size</dt>
        <dd>{formatBytes(file.size)}</dd>
        <dt>Modified</dt>
        <dd>{file.modified ? formatDate(file.modified) : 'Unknown'}</dd>
        <dt>Location</dt>
        <dd>{file.path ?? 'Unknown (name and folder were lost)'}</dd>
        <dt>Found</dt>
        <dd>
          {file.foundVia === 'trash'
            ? isMac
              ? 'In the Trash'
              : 'In the Recycle Bin'
            : file.foundVia === 'filesystem'
              ? 'Deleted entry in the file system'
              : 'By its content (deep scan)'}
        </dd>
      </dl>

      {file.chance === 'poor' && (
        <p className="muted small">
          Part of this file was overwritten. It may open with errors or not at all.
        </p>
      )}
      {file.foundVia === 'carved' && file.chance !== 'poor' && (
        <p className="muted small">
          The original name was lost, so it gets a new one. The content is intact.
        </p>
      )}
    </>
  )
}
