import { useEffect, useRef, useState } from 'react'
import type { FoundFile } from '../types'
import { CATEGORIES } from '../lib/categories'
import { engine } from '../lib/engine'

/** Image types the app can draw. (HEIC and RAW photos keep their icon.) */
const DRAWABLE = new Set(['jpg', 'jpeg', 'png', 'gif', 'webp', 'bmp', 'avif'])
/** Drawn at twice the shown size, for sharp Retina screens. */
const PIXELS = 64
/** Thumbnails loaded at the same time, so scrolling stays smooth. */
const PARALLEL = 3
const CACHE_MAX = 800

/** scan:file → small image URL, or null when the photo has none. */
const cache = new Map<string, string | null>()
const loading = new Map<string, Promise<string | null>>()
let running = 0
const waiting: (() => void)[] = []

function canHaveThumb(file: FoundFile): boolean {
  const ext = file.name.split('.').pop()?.toLowerCase() ?? ''
  return file.category === 'photo' && file.size > 0 && DRAWABLE.has(ext)
}

async function inTurn<T>(job: () => Promise<T>): Promise<T> {
  if (running >= PARALLEL) await new Promise<void>((go) => waiting.push(go))
  running++
  try {
    return await job()
  } finally {
    running--
    waiting.shift()?.()
  }
}

/** Shrinks the image to a small square, cropped to fill it. */
async function shrink(bytes: Uint8Array, type: string): Promise<string> {
  const image = await createImageBitmap(new Blob([bytes as BlobPart], { type }))
  const side = Math.min(image.width, image.height)
  const canvas = new OffscreenCanvas(PIXELS, PIXELS)
  const ctx = canvas.getContext('2d')
  if (!ctx) throw new Error('no canvas')
  ctx.drawImage(
    image,
    (image.width - side) / 2,
    (image.height - side) / 2,
    side,
    side,
    0,
    0,
    PIXELS,
    PIXELS
  )
  image.close()
  const blob = await canvas.convertToBlob({ type: 'image/jpeg', quality: 0.85 })
  return URL.createObjectURL(blob)
}

function remember(key: string, url: string | null): void {
  cache.set(key, url)
  if (cache.size > CACHE_MAX) {
    const [oldKey, oldUrl] = cache.entries().next().value as [string, string | null]
    cache.delete(oldKey)
    if (oldUrl) URL.revokeObjectURL(oldUrl)
  }
}

function load(scanId: string, fileId: string): Promise<string | null> {
  const key = `${scanId}:${fileId}`
  let p = loading.get(key)
  if (!p) {
    p = inTurn(async () => {
      try {
        const { bytes, type } = await engine.thumbnail(scanId, fileId)
        return await shrink(bytes, type)
      } catch {
        return null // No thumbnail, or a damaged photo: keep the icon.
      }
    }).then((url) => {
      remember(key, url)
      loading.delete(key)
      return url
    })
    loading.set(key, p)
  }
  return p
}

/** The file's icon, replaced by a small picture for photos once the row is on screen. */
export function FileThumb({
  scanId,
  file
}: {
  scanId: string
  file: FoundFile
}): React.JSX.Element {
  const { icon: Icon, color } = CATEGORIES[file.category]
  const key = `${scanId}:${file.id}`
  const wanted = canHaveThumb(file)
  const [url, setUrl] = useState<string | null>(() => cache.get(key) ?? null)
  const ref = useRef<HTMLSpanElement>(null)

  useEffect(() => {
    const el = ref.current
    if (!wanted || cache.has(key) || !el) return
    let cancelled = false
    const seen = new IntersectionObserver(
      (entries) => {
        if (!entries.some((e) => e.isIntersecting)) return
        seen.disconnect()
        load(scanId, file.id).then((u) => {
          if (!cancelled) setUrl(u)
        })
      },
      { rootMargin: '300px' }
    )
    seen.observe(el)
    return () => {
      cancelled = true
      seen.disconnect()
    }
  }, [key, wanted, scanId, file.id])

  return (
    <span ref={ref} className={`file-thumb ${url ? 'has-image' : ''}`}>
      {url ? <img src={url} alt="" draggable={false} /> : <Icon size={16} style={{ color }} />}
    </span>
  )
}
