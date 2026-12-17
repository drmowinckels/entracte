import { useEffect, useState } from "react";

/** The overlay's text colour (`.overlay` in break-overlay.css). Plugin SVGs
 * drawn with `currentColor` take this ink so line art stays visible on every
 * theme; an `<img>` cannot inherit it from the page, so it is substituted
 * into the document text before loading. */
export const OVERLAY_INK = "#f4f6fb";

const themedCache = new Map<string, string>();

// Module-level so the hook's effect dependency is stable across renders; an
// inline default would re-arm the fetch on every render.
const defaultFetch: typeof fetch = (...args) => fetch(...args);

/** Pure: an SVG document with every `currentColor` replaced by `ink`, as a
 * `data:` URL the `<img>` sandbox loads exactly like the file it came from. */
export function themeSvg(text: string, ink: string): string {
  const themed = text.replace(/currentColor/gi, ink);
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(themed)}`;
}

export function isSvgSrc(src: string): boolean {
  return /\.svg(\?|$)/i.test(src);
}

/**
 * Resolve the `src` to show for a step image. Raster images pass through.
 * An SVG shows as-is at once, then swaps to its themed copy once the text has
 * been fetched; a fetch failure leaves the raw file in place, so the image is
 * never lost to theming. Themed copies are cached per URL for the session.
 */
export function useThemedImageSrc(
  src: string | undefined,
  fetchFn: typeof fetch = defaultFetch,
): string | undefined {
  const [themed, setThemed] = useState<string | undefined>(() =>
    src ? themedCache.get(src) : undefined,
  );
  useEffect(() => {
    if (!src || !isSvgSrc(src)) {
      setThemed(undefined);
      return;
    }
    const cached = themedCache.get(src);
    if (cached) {
      setThemed(cached);
      return;
    }
    let cancelled = false;
    fetchFn(src)
      .then((r) =>
        r.ok ? r.text() : Promise.reject(new Error(String(r.status))),
      )
      .then((text) => {
        const url = themeSvg(text, OVERLAY_INK);
        themedCache.set(src, url);
        if (!cancelled) setThemed(url);
      })
      .catch(() => {
        if (!cancelled) setThemed(undefined);
      });
    return () => {
      cancelled = true;
    };
  }, [src, fetchFn]);
  if (!src) return undefined;
  return themed ?? src;
}
