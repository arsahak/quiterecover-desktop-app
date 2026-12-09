import { useEffect, useState } from 'react'
import Sidebar, { type Page } from './components/Sidebar'
import RecoverDialog from './components/RecoverDialog'
import SelectDriveScreen from './screens/SelectDriveScreen'
import ScanningScreen from './screens/ScanningScreen'
import ResultsScreen from './screens/ResultsScreen'
import HistoryScreen from './screens/HistoryScreen'
import SettingsScreen from './screens/SettingsScreen'
import UpgradeScreen from './screens/UpgradeScreen'
import { getMockDrives, MOCK_FILES, MOCK_HISTORY } from './mock/data'
import type { FoundFile, ScanMode } from './types'
import { FREE_RECOVERY_LIMIT_BYTES } from './lib/plan'

type RecoverStep = 'select' | 'scanning' | 'results'

const platform = window.api.platform
const drives = getMockDrives(platform)

function App(): React.JSX.Element {
  const [page, setPage] = useState<Page>('recover')
  const [step, setStep] = useState<RecoverStep>('select')
  const [driveId, setDriveId] = useState<string | null>(drives[1].id)
  const [mode, setMode] = useState<ScanMode>('quick')
  const [recovering, setRecovering] = useState<FoundFile[] | null>(null)
  const [serverOnline, setServerOnline] = useState<boolean | null>(null)
  // Sample: the user already recovered 250 MB on the Free plan
  const [freeUsed, setFreeUsed] = useState(250 * 1000 ** 2)
  const freeRemaining = Math.max(FREE_RECOVERY_LIMIT_BYTES - freeUsed, 0)

  useEffect(() => {
    window.api.backendHealth().then((h) => setServerOnline(h.ok))
  }, [])

  const drive = drives.find((d) => d.id === driveId) ?? drives[0]

  return (
    <div className="app-shell">
      <Sidebar page={page} onNavigate={setPage} serverOnline={serverOnline} freeUsed={freeUsed} />

      <main className="main">
        <div className="titlebar drag" />

        {page === 'recover' && step === 'select' && (
          <SelectDriveScreen
            drives={drives}
            selectedId={driveId}
            onSelect={setDriveId}
            mode={mode}
            onModeChange={setMode}
            onStart={() => setStep('scanning')}
          />
        )}
        {page === 'recover' && step === 'scanning' && (
          <ScanningScreen
            drive={drive}
            mode={mode}
            onStop={() => setStep('select')}
            onViewResults={() => setStep('results')}
          />
        )}
        {page === 'recover' && step === 'results' && (
          <ResultsScreen
            drive={drive}
            files={MOCK_FILES}
            onBack={() => setStep('select')}
            onRecover={setRecovering}
            freeRemaining={freeRemaining}
            onUpgrade={() => setPage('upgrade')}
          />
        )}
        {page === 'history' && <HistoryScreen sessions={MOCK_HISTORY} />}
        {page === 'settings' && <SettingsScreen />}
        {page === 'upgrade' && <UpgradeScreen onSignIn={() => setPage('settings')} />}
      </main>

      {recovering && (
        <RecoverDialog
          drive={drive}
          files={recovering}
          platform={platform}
          freeRemaining={freeRemaining}
          onStart={(bytes) => setFreeUsed((used) => used + bytes)}
          onClose={() => setRecovering(null)}
        />
      )}
    </div>
  )
}

export default App
