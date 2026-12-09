import './assets/main.css'

import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import App from './App'
import { initTheme } from './lib/theme'

// Lets CSS adjust for each OS, e.g. room for the macOS window buttons.
document.body.classList.add(`platform-${window.api.platform}`)
initTheme()

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>
)
