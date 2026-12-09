import { useState } from 'react'
import { LogIn, Monitor, Moon, Sun, type LucideIcon } from 'lucide-react'
import { setThemePreference, useThemePreference, type ThemePreference } from '../lib/theme'

const THEMES: { id: ThemePreference; label: string; icon: LucideIcon }[] = [
  { id: 'system', label: 'System', icon: Monitor },
  { id: 'light', label: 'Light', icon: Sun },
  { id: 'dark', label: 'Dark', icon: Moon }
]

function Toggle({
  checked,
  onChange
}: {
  checked: boolean
  onChange: (value: boolean) => void
}): React.JSX.Element {
  return (
    <button
      role="switch"
      aria-checked={checked}
      className={`toggle ${checked ? 'on' : ''}`}
      onClick={() => onChange(!checked)}
    >
      <span className="toggle-knob" />
    </button>
  )
}

export default function SettingsScreen(): React.JSX.Element {
  const [hideTiny, setHideTiny] = useState(true)
  const [onlyGood, setOnlyGood] = useState(false)
  const [saveSession, setSaveSession] = useState(true)
  const theme = useThemePreference()

  return (
    <div className="screen">
      <div className="screen-scroll">
        <header className="page-header">
          <h1>Settings</h1>
        </header>

        <section className="section">
          <h2 className="section-title">Appearance</h2>
          <div className="card settings-card">
            <div className="setting-row">
              <div>
                <div className="setting-title">Theme</div>
                <div className="muted small">
                  System follows your {window.api.platform === 'darwin' ? 'Mac' : 'Windows'} light
                  or dark setting.
                </div>
              </div>
              <div className="segmented">
                {THEMES.map(({ id, label, icon: Icon }) => (
                  <button
                    key={id}
                    className={theme === id ? 'active' : ''}
                    onClick={() => setThemePreference(id)}
                  >
                    <Icon size={14} />
                    {label}
                  </button>
                ))}
              </div>
            </div>
          </div>
        </section>

        <section className="section">
          <h2 className="section-title">Account</h2>
          <div className="card settings-card">
            <div className="setting-row">
              <div>
                <div className="setting-title">Not signed in</div>
                <div className="muted small">
                  Sign in to activate your QuiteRecover Pro license.
                </div>
              </div>
              <button className="btn btn-primary btn-sm">
                <LogIn size={15} />
                Sign in
              </button>
            </div>
          </div>
        </section>

        <section className="section">
          <h2 className="section-title">Scanning</h2>
          <div className="card settings-card">
            <div className="setting-row">
              <div>
                <div className="setting-title">Hide very small files</div>
                <div className="muted small">
                  Skip files under 10 KB, like icons and cache files.
                </div>
              </div>
              <Toggle checked={hideTiny} onChange={setHideTiny} />
            </div>
            <div className="setting-row">
              <div>
                <div className="setting-title">Only show files that can be recovered well</div>
                <div className="muted small">Hide files with a poor recovery chance.</div>
              </div>
              <Toggle checked={onlyGood} onChange={setOnlyGood} />
            </div>
            <div className="setting-row">
              <div>
                <div className="setting-title">Save scan results</div>
                <div className="muted small">
                  Lets you reopen a scan from history without scanning again.
                </div>
              </div>
              <Toggle checked={saveSession} onChange={setSaveSession} />
            </div>
          </div>
        </section>

        <section className="section">
          <h2 className="section-title">About</h2>
          <div className="card settings-card">
            <div className="setting-row">
              <div>
                <div className="setting-title">QuiteRecover</div>
                <div className="muted small">Version 1.0.0</div>
              </div>
              <button className="btn btn-secondary btn-sm">Check for updates</button>
            </div>
          </div>
        </section>
      </div>
    </div>
  )
}
