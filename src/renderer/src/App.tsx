import { useCallback, useEffect, useState } from 'react'
import Sidebar, { type Page } from './components/Sidebar'
import RecoverDialog from './components/RecoverDialog'
import SelectDriveScreen from './screens/SelectDriveScreen'
import ScanningScreen from './screens/ScanningScreen'
import ResultsScreen from './screens/ResultsScreen'
import HistoryScreen from './screens/HistoryScreen'
import SettingsScreen from './screens/SettingsScreen'
import UpgradeScreen from './screens/UpgradeScreen'
import type { Drive, FoundFile, Location, ScanMode, ScanStatus, ScanTarget } from './types'
import { FREE_RECOVERY_LIMIT_BYTES } from './lib/plan'
import { engine, errorMessage, useScanFiles, useScanStatus } from './lib/engine'

type RecoverStep = 'select' | 'scanning' | 'results'

const platform = window.api.platform
const DRIVE_REFRESH_MS = 4000

function App(): React.JSX.Element {
  const [page, setPage] = useState<Page>('recover')
  const [step, setStep] = useState<RecoverStep>('select')

  const [drives, setDrives] = useState<Drive[] | null>(null)
  const [drivesError, setDrivesError] = useState<string | null>(null)
  const [locations, setLocations] = useState<Location[]>([])
  const [driveId, setDriveId] = useState<string | null>(null)
  const [mode, setMode] = useState<ScanMode>('quick')

  const [scanId, setScanId] = useState<string | null>(null)
  const [startError, setStartError] = useState<string | null>(null)
  const [scan, setScan] = useScanStatus(scanId)
  const running = scan?.state === 'running' || scan?.state === 'paused'
  const files = useScanFiles(step === 'results' ? scanId : null, running)

  const [history, setHistory] = useState<ScanStatus[]>([])
  const [recoveredByScan, setRecoveredByScan] = useState<Record<string, number>>({})
  const [recovering, setRecovering] = useState<FoundFile[] | null>(null)
  const [serverOnline, setServerOnline] = useState<boolean | null>(null)
  const [freeUsed, setFreeUsed] = useState(0)
  const freeRemaining = Math.max(FREE_RECOVERY_LIMIT_BYTES - freeUsed, 0)

  useEffect(() => {
    window.api.backendHealth().then((h) => setServerOnline(h.ok))
    engine
      .locations()
      .then(setLocations)
      .catch(() => {})
  }, [])

  const applyDrives = useCallback((list: Drive[]) => {
    setDrives(list)
    setDrivesError(null)
    // Keep the selection if the drive is still there; otherwise pick a removable one.
    setDriveId((cur) =>
      cur && list.some((d) => d.id === cur)
        ? cur
        : ((list.find((d) => d.kind !== 'internal') ?? list[0])?.id ?? null)
    )
  }, [])

  const loadDrives = useCallback(() => {
    engine
      .drives()
      .then(applyDrives)
      .catch((err) => setDrivesError(errorMessage(err)))
  }, [applyDrives])

  // Notice drives being plugged in or ejected while the user is choosing.
  useEffect(() => {
    if (page !== 'recover' || step !== 'select') return
    let stop = false
    const load = (): void => {
      engine
        .drives()
        .then((list) => !stop && applyDrives(list))
        .catch((err) => !stop && setDrivesError(errorMessage(err)))
    }
    load()
    const timer = setInterval(load, DRIVE_REFRESH_MS)
    return () => {
      stop = true
      clearInterval(timer)
    }
  }, [page, step, applyDrives])

  useEffect(() => {
    if (page !== 'history') return
    engine
      .scans()
      .then(setHistory)
      .catch(() => {})
  }, [page])

  const startScan = async (target: ScanTarget, scanMode: ScanMode): Promise<void> => {
    setStartError(null)
    try {
      const status = await engine.startScan(target, scanMode)
      setScan(status)
      setScanId(status.id)
      setStep('scanning')
    } catch (err) {
      setStartError(errorMessage(err))
    }
  }

  const scanFolder = async (): Promise<void> => {
    const path = await window.api.chooseFolder('Choose the folder that had your files')
    if (path) await startScan({ type: 'folder', path }, 'quick')
  }

  const openPastScan = (id: string): void => {
    setScanId(id)
    setPage('recover')
    setStep('results')
  }

  // The drive being scanned; none for Trash / folder scans.
  const drive = drives?.find((d) => d.id === scan?.driveId) ?? null

  return (
    <div className="app-shell">
      <Sidebar page={page} onNavigate={setPage} serverOnline={serverOnline} freeUsed={freeUsed} />

      <main className="main">
        <div className="titlebar drag" />

        {page === 'recover' && step === 'select' && (
          <SelectDriveScreen
            drives={drives}
            drivesError={drivesError}
            onRetry={loadDrives}
            locations={locations}
            selectedId={driveId}
            onSelect={setDriveId}
            mode={mode}
            onModeChange={setMode}
            startError={startError}
            onStart={() => driveId && startScan({ type: 'drive', driveId }, mode)}
            onScanLocation={(locationId) => startScan({ type: 'location', locationId }, 'quick')}
            onScanFolder={scanFolder}
          />
        )}
        {page === 'recover' && step === 'scanning' && scan && (
          <ScanningScreen
            scan={scan}
            drive={drive}
            onUpdate={setScan}
            onNewScan={() => setStep('select')}
            onViewResults={() => setStep('results')}
          />
        )}
        {page === 'recover' && step === 'results' && scan && (
          <ResultsScreen
            scan={scan}
            files={files}
            onBack={() => setStep(running ? 'scanning' : 'select')}
            onRecover={setRecovering}
            freeRemaining={freeRemaining}
            onUpgrade={() => setPage('upgrade')}
          />
        )}
        {page === 'history' && (
          <HistoryScreen sessions={history} recovered={recoveredByScan} onOpen={openPastScan} />
        )}
        {page === 'settings' && <SettingsScreen />}
        {page === 'upgrade' && <UpgradeScreen onSignIn={() => setPage('settings')} />}
      </main>

      {recovering && scan && (
        <RecoverDialog
          scanId={scan.id}
          sourceName={scan.label}
          files={recovering}
          platform={platform}
          freeRemaining={freeRemaining}
          onRecovered={(count, bytes) => {
            setFreeUsed((used) => used + bytes)
            setRecoveredByScan((r) => ({ ...r, [scan.id]: (r[scan.id] ?? 0) + count }))
          }}
          onClose={() => setRecovering(null)}
        />
      )}
    </div>
  )
}

export default App
