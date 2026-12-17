/** Whether this overlay window shows routine step images. Only the window
 * the backend names (`image_window`, the primary monitor's) does, so a
 * drawing is not mirrored across every screen; with no name, or outside
 * Tauri where the label is unknown, every window shows it. */
export function showsStepImage(
  imageWindow: string | undefined,
  label: string | null,
): boolean {
  return imageWindow === undefined || label === null || imageWindow === label;
}
