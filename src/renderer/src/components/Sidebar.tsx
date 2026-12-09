import { Crown, History, Moon, ScanSearch, Settings, Sun, type LucideIcon } from 'lucide-react'
import { setThemePreference, useResolvedTheme } from '../lib/theme'
import { FREE_RECOVERY_LIMIT_BYTES } from '../lib/plan'
import { formatBytes } from '../lib/format'
import logoMark from '../assets/logo/company-icon.png'

export type Page = 'recover' | 'history' | 'settings' | 'upgrade'

interface NavItem {
  id: Page
  label: string
  icon: LucideIcon
}

const NAV: NavItem[] = [
  { id: 'recover', label: 'Recover files', icon: ScanSearch },
  { id: 'history', label: 'Scan history', icon: History },
  { id: 'settings', label: 'Settings', icon: Settings }
]

interface Props {
  page: Page
  onNavigate: (page: Page) => void
  serverOnline: boolean | null
  /** Bytes already recovered on the Free plan */
  freeUsed: number
}

export default function Sidebar({
  page,
  onNavigate,
  serverOnline,
  freeUsed
}: Props): React.JSX.Element {
  const theme = useResolvedTheme()
  const nextTheme = theme === 'dark' ? 'light' : 'dark'

  return (
    <aside className="sidebar">
      <div className="brand drag">
        <img className="brand-mark" src={logoMark} alt="" />
        <span className="brand-name">QuiteRecover</span>
      </div>

      <nav className="nav">
        {NAV.map(({ id, label, icon: Icon }) => (
          <button
            key={id}
            className={`nav-item ${page === id ? 'active' : ''}`}
            onClick={() => onNavigate(id)}
          >
            <Icon size={17} />
            {label}
          </button>
        ))}
      </nav>

      <div className="sidebar-footer">
        {page !== 'upgrade' && (
          <div className="plan-card">
            <div className="plan-title">
              <Crown size={15} />
              Free plan
            </div>
            <div className="usage">
              <div className="usage-bar">
                <div
                  className="usage-fill"
                  style={{
                    width: `${Math.min((freeUsed / FREE_RECOVERY_LIMIT_BYTES) * 100, 100)}%`
                  }}
                />
              </div>
              <div className="usage-text">
                {formatBytes(Math.min(freeUsed, FREE_RECOVERY_LIMIT_BYTES))} of{' '}
                {formatBytes(FREE_RECOVERY_LIMIT_BYTES)} used
              </div>
            </div>
            <button
              className="btn btn-primary btn-block btn-sm"
              onClick={() => onNavigate('upgrade')}
            >
              Upgrade to Pro
            </button>
          </div>
        )}

        <div className="sidebar-bottom">
          <div className="server-status">
            <span
              className={`dot ${serverOnline === null ? 'pending' : serverOnline ? 'ok' : 'error'}`}
            />
            {serverOnline === null ? 'Connecting…' : serverOnline ? 'Online' : 'Offline'}
          </div>
          <button
            className="theme-toggle"
            onClick={() => setThemePreference(nextTheme)}
            title={`Switch to ${nextTheme} mode`}
            aria-label={`Switch to ${nextTheme} mode`}
          >
            {theme === 'dark' ? <Sun size={15} /> : <Moon size={15} />}
          </button>
        </div>
      </div>
    </aside>
  )
}
