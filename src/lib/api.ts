// Typed wrappers around the Rust commands. All calls into Rust go through here.
import { invoke } from '@tauri-apps/api/core'

export interface AppInfo {
  name: string
  version: string
  coreVersion: string
  platform: string
}

export function appInfo(): Promise<AppInfo> {
  return invoke<AppInfo>('app_info')
}
