import { getCurrentWindow } from "@tauri-apps/api/window";

/** This webview's Tauri window label, or `null` outside Tauri (tests, the
 * a11y audit, a plain browser), where there is no window to ask. */
export function currentWindowLabel(): string | null {
  try {
    return getCurrentWindow().label;
  } catch {
    return null;
  }
}
