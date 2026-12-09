import { useMemo, useState } from 'react'
import {
  AlertTriangle,
  ArrowLeft,
  FileQuestion,
  FolderClosed,
  LayoutList,
  Search,
  Trash2,
  type LucideIcon
} from 'lucide-react'
import type { Drive, FileCategory, FoundFile, RecoveryChance } from '../types'
import { CATEGORIES, CATEGORY_ORDER } from '../lib/categories'
import { formatBytes, formatDate, formatNumber } from '../lib/format'

type SourceFilter = 'all' | 'named' | 'lost'

const SOURCES: { id: SourceFilter; label: string; icon: LucideIcon }[] = [
  { id: 'all', label: 'All locations', icon: LayoutList },
  { id: 'named', label: 'Deleted files', icon: Trash2 },
  { id: 'lost', label: 'Lost files (no name)', icon: FileQuestion }
]

const CHANCE_LABEL: Record<RecoveryChance, string> = {
  excellent: 'Excellent',
  good: 'Good',
  poor: 'Poor'
}

interface Props {
  drive: Drive
  files: FoundFile[]
  onBack: () => void
  onRecover: (files: FoundFile[]) => void
  /** Bytes the Free plan can still recover */
  freeRemaining: number
  onUpgrade: () => void
}

export default function ResultsScreen({
  drive,
  files,
  onBack,
  onRecover,
  freeRemaining,
  onUpgrade
}: Props): React.JSX.Element {
  const [category, setCategory] = useState<FileCategory | 'all'>('all')
  const [source, setSource] = useState<SourceFilter>('all')
  const [query, setQuery] = useState('')
  const [checked, setChecked] = useState<Set<string>>(new Set())
  const [previewId, setPreviewId] = useState<string | null>(files[0]?.id ?? null)

  const visible = useMemo(() => {
    const q = query.trim().toLowerCase()
    return files.filter(
      (f) =>
        (category === 'all' || f.category === category) &&
        (source === 'all' || (source === 'lost' ? f.path === null : f.path !== null)) &&
        (q === '' || f.name.toLowerCase().includes(q))
    )
  }, [files, category, source, query])

  const countBy = (c: FileCategory): number => files.filter((f) => f.category === c).length
  const selectedFiles = files.filter((f) => checked.has(f.id))
  const selectedSize = selectedFiles.reduce((sum, f) => sum + f.size, 0)
  const overLimit = selectedSize > freeRemaining
  const allVisibleChecked = visible.length > 0 && visible.every((f) => checked.has(f.id))
  const preview = files.find((f) => f.id === previewId) ?? null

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
            {drive.name} · {formatNumber(files.length)} files found
          </span>
        </div>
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
              <span className="count">{files.length}</span>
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
                  <span className="count">{countBy(c)}</span>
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
              </button>
            ))}
          </div>
        </aside>

        {/* File list */}
        <section className="file-list">
          <div className="file-row file-head">
            <input type="checkbox" checked={allVisibleChecked} onChange={toggleAll} />
            <span>Name</span>
            <span>Size</span>
            <span>Modified</span>
            <span>Chance</span>
          </div>
          <div className="file-rows">
            {visible.map((f) => {
              const { icon: Icon, color } = CATEGORIES[f.category]
              return (
                <div
                  key={f.id}
                  className={`file-row ${previewId === f.id ? 'active' : ''} ${checked.has(f.id) ? 'checked' : ''}`}
                  onClick={() => setPreviewId(f.id)}
                >
                  <input
                    type="checkbox"
                    checked={checked.has(f.id)}
                    onChange={() => toggle(f.id)}
                    onClick={(e) => e.stopPropagation()}
                  />
                  <span className="file-name">
                    <Icon size={16} style={{ color }} />
                    <span className="truncate">{f.name}</span>
                  </span>
                  <span className="muted">{formatBytes(f.size)}</span>
                  <span className="muted">{formatDate(f.modified)}</span>
                  <span>
                    <span className={`chance chance-${f.chance}`}>{CHANCE_LABEL[f.chance]}</span>
                  </span>
                </div>
              )
            })}
            {visible.length === 0 && (
              <div className="empty">
                <Search size={22} />
                No files match your filters.
              </div>
            )}
          </div>
        </section>

        {/* Preview */}
        <aside className="preview">
          {preview ? (
            <PreviewPanel file={preview} />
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

function PreviewPanel({ file }: { file: FoundFile }): React.JSX.Element {
  const { label, icon: Icon, color } = CATEGORIES[file.category]
  return (
    <>
      <div
        className="preview-thumb"
        style={{
          color,
          background: `linear-gradient(135deg, color-mix(in srgb, ${color} 22%, transparent), color-mix(in srgb, ${color} 4%, transparent))`
        }}
      >
        <Icon size={44} strokeWidth={1.5} />
      </div>
      <h3 className="preview-name">{file.name}</h3>
      <span className={`chance chance-${file.chance}`}>{CHANCE_LABEL[file.chance]} chance</span>

      <dl className="details">
        <dt>Type</dt>
        <dd>{label.replace(/s$/, '')}</dd>
        <dt>Size</dt>
        <dd>{formatBytes(file.size)}</dd>
        <dt>Modified</dt>
        <dd>{formatDate(file.modified)}</dd>
        <dt>Location</dt>
        <dd>{file.path ?? 'Unknown (name and folder were lost)'}</dd>
      </dl>

      {file.chance === 'poor' && (
        <p className="muted small">
          Part of this file was overwritten. It may open with errors or not at all.
        </p>
      )}
    </>
  )
}
