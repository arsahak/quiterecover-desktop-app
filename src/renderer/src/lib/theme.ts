import { useSyncExternalStore } from 'react'

export type ThemePreference = 'system' | 'light' | 'dark'
export type ResolvedTheme = 'light' | 'dark'

const STORAGE_KEY = 'quiterecover.theme'
const darkQuery = window.matchMedia('(prefers-color-scheme: dark)')
const listeners = new Set<() => void>()

export function getThemePreference(): ThemePreference {
  const saved = localStorage.getItem(STORAGE_KEY)
  return saved === 'light' || saved === 'dark' ? saved : 'system'
}

function getResolvedTheme(): ResolvedTheme {
  return document.documentElement.dataset.theme === 'light' ? 'light' : 'dark'
}

function render(pref: ThemePreference): void {
  const dark = pref === 'dark' || (pref === 'system' && darkQuery.matches)
  document.documentElement.dataset.theme = dark ? 'dark' : 'light'
  listeners.forEach((listener) => listener())
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

/** Applies the theme to the page and to native parts of the window (title bar, menus). */
export function setThemePreference(pref: ThemePreference): void {
  localStorage.setItem(STORAGE_KEY, pref)
  window.api.setTheme(pref)
  render(pref)
}

/** Call once at startup. Follows the OS setting live when the preference is "system". */
export function initTheme(): void {
  const pref = getThemePreference()
  window.api.setTheme(pref)
  render(pref)
  darkQuery.addEventListener('change', () => render(getThemePreference()))
}

/** The saved choice: system, light or dark. Updates everywhere when it changes. */
export function useThemePreference(): ThemePreference {
  return useSyncExternalStore(subscribe, getThemePreference)
}

/** What is actually on screen right now: light or dark. */
export function useResolvedTheme(): ResolvedTheme {
  return useSyncExternalStore(subscribe, getResolvedTheme)
}
