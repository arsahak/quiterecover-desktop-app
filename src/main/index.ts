import { app, shell, BrowserWindow, dialog, ipcMain, nativeTheme } from 'electron'
import { isAbsolute, join } from 'path'
import { electronApp, optimizer, is } from '@electron-toolkit/utils'
import icon from '../../resources/icon.png?asset'
import { engineBytes, engineRequest, startEngine, stopEngine } from './engine'

// From .env (MAIN_VITE_BACKEND_URL); a BACKEND_URL env var at run time overrides it.
const BACKEND_URL =
  process.env['BACKEND_URL'] ?? import.meta.env.MAIN_VITE_BACKEND_URL ?? 'http://127.0.0.1:8000'

async function checkBackendHealth(): Promise<{ ok: boolean; data?: unknown; error?: string }> {
  try {
    const res = await fetch(`${BACKEND_URL}/health`, { signal: AbortSignal.timeout(3000) })
    return { ok: res.ok, data: await res.json() }
  } catch (err) {
    return { ok: false, error: err instanceof Error ? err.message : String(err) }
  }
}

function createWindow(): void {
  // Create the browser window.
  const mainWindow = new BrowserWindow({
    width: 1240,
    height: 780,
    minWidth: 1080,
    minHeight: 660,
    title: 'QuiteRecover',
    backgroundColor: nativeTheme.shouldUseDarkColors ? '#0d0e11' : '#f5f6f8',
    // macOS: hide the title bar and float the window buttons over the sidebar
    ...(process.platform === 'darwin'
      ? { titleBarStyle: 'hiddenInset' as const, trafficLightPosition: { x: 18, y: 18 } }
      : {}),
    show: false,
    autoHideMenuBar: true,
    ...(process.platform === 'linux' ? { icon } : {}),
    webPreferences: {
      preload: join(__dirname, '../preload/index.js'),
      sandbox: false
    }
  })

  mainWindow.on('ready-to-show', () => {
    mainWindow.show()
  })

  mainWindow.webContents.setWindowOpenHandler((details) => {
    shell.openExternal(details.url)
    return { action: 'deny' }
  })

  // HMR for renderer base on electron-vite cli.
  // Load the remote URL for development or the local html file for production.
  if (is.dev && process.env['ELECTRON_RENDERER_URL']) {
    mainWindow.loadURL(process.env['ELECTRON_RENDERER_URL'])
  } else {
    mainWindow.loadFile(join(__dirname, '../renderer/index.html'))
  }
}

// This method will be called when Electron has finished
// initialization and is ready to create browser windows.
// Some APIs can only be used after this event occurs.
app.whenReady().then(() => {
  // Set app user model id for windows
  electronApp.setAppUserModelId('com.quiterecover.desktop')

  // Default open or close DevTools by F12 in development
  // and ignore CommandOrControl + R in production.
  // see https://github.com/alex8088/electron-toolkit/tree/master/packages/utils
  app.on('browser-window-created', (_, window) => {
    optimizer.watchWindowShortcuts(window)
  })

  // Renderer asks main process to check the backend (no CORS issues this way)
  ipcMain.handle('backend:health', checkBackendHealth)

  // Local recovery engine (scans and recovery happen on this computer)
  startEngine()
  ipcMain.handle('engine:request', (_e, method, path, body) => engineRequest(method, path, body))
  ipcMain.handle('engine:bytes', (_e, path) => engineBytes(path))

  ipcMain.handle('dialog:chooseFolder', async (event, title: unknown) => {
    const win = BrowserWindow.fromWebContents(event.sender)
    const options: Electron.OpenDialogOptions = {
      title: typeof title === 'string' ? title : 'Choose a folder',
      properties: ['openDirectory', 'createDirectory']
    }
    const result = win
      ? await dialog.showOpenDialog(win, options)
      : await dialog.showOpenDialog(options)
    return result.canceled ? null : (result.filePaths[0] ?? null)
  })
  ipcMain.handle('shell:openFolder', async (_e, path: unknown) => {
    if (typeof path !== 'string' || !isAbsolute(path)) return 'Invalid folder'
    return shell.openPath(path)
  })
  ipcMain.handle('shell:openFullDiskAccess', () => {
    if (process.platform === 'darwin') {
      return shell.openExternal(
        'x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles'
      )
    }
    return undefined
  })
  ipcMain.handle('app:paths', () => ({
    desktop: app.getPath('desktop'),
    home: app.getPath('home'),
    separator: process.platform === 'win32' ? '\\' : '/'
  }))

  // Light / dark / system theme for native parts of the window (title bar, menus, scrollbars)
  ipcMain.on('theme:set', (_event, theme: unknown) => {
    if (theme === 'system' || theme === 'light' || theme === 'dark') {
      nativeTheme.themeSource = theme
    }
  })

  createWindow()

  app.on('activate', function () {
    // On macOS it's common to re-create a window in the app when the
    // dock icon is clicked and there are no other windows open.
    if (BrowserWindow.getAllWindows().length === 0) createWindow()
  })
})

// Quit when all windows are closed, except on macOS. There, it's common
// for applications and their menu bar to stay active until the user quits
// explicitly with Cmd + Q.
app.on('will-quit', stopEngine)

app.on('window-all-closed', () => {
  if (process.platform !== 'darwin') {
    app.quit()
  }
})

// In this file you can include the rest of your app's specific main process
// code. You can also put them in separate files and require them here.
