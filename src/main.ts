import { mount } from 'svelte'
import './app.css'
import './assets/fonts/fonts.css'
import App from './App.svelte'
import { isCaptureWindow } from './lib/capture'
import QuickCapture from './lib/components/QuickCapture.svelte'

// The Quick Note window (desktop) loads this same page as index.html?capture=1.
const app = mount(isCaptureWindow() ? QuickCapture : App, {
  target: document.getElementById('app')!,
})

export default app
