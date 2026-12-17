import { act, renderHook, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import {
  OVERLAY_INK,
  isSvgSrc,
  themeSvg,
  useThemedImageSrc,
} from "./use-themed-svg";

const svg =
  '<svg xmlns="http://www.w3.org/2000/svg"><path stroke="currentColor" fill="CurrentColor"/></svg>';

function okFetch(text: string): typeof fetch {
  return vi.fn(async () => ({
    ok: true,
    text: async () => text,
  })) as unknown as typeof fetch;
}

describe("themeSvg", () => {
  it("replaces every currentColor, case-insensitively, inside a data URL", () => {
    const url = themeSvg(svg, OVERLAY_INK);
    expect(url.startsWith("data:image/svg+xml;charset=utf-8,")).toBe(true);
    const decoded = decodeURIComponent(url.split(",")[1]);
    expect(decoded).not.toMatch(/currentColor/i);
    expect(decoded.match(new RegExp(OVERLAY_INK, "g"))).toHaveLength(2);
  });
});

describe("isSvgSrc", () => {
  it("matches .svg paths with or without a query, not rasters", () => {
    expect(isSvgSrc("asset://x/pose.svg")).toBe(true);
    expect(isSvgSrc("http://asset.localhost/pose.SVG?v=1")).toBe(true);
    expect(isSvgSrc("asset://x/pose.png")).toBe(false);
    expect(isSvgSrc("asset://x/pose.svg.png")).toBe(false);
  });
});

describe("useThemedImageSrc", () => {
  it("passes raster images through untouched without fetching", () => {
    const fetchFn = okFetch(svg);
    const { result } = renderHook(() =>
      useThemedImageSrc("asset://x/a.png", fetchFn),
    );
    expect(result.current).toBe("asset://x/a.png");
    expect(fetchFn).not.toHaveBeenCalled();
  });

  it("returns undefined for no source", () => {
    const { result } = renderHook(() =>
      useThemedImageSrc(undefined, okFetch(svg)),
    );
    expect(result.current).toBeUndefined();
  });

  it("shows the raw SVG first, then the themed data URL once fetched", async () => {
    const fetchFn = okFetch(svg);
    const { result } = renderHook(() =>
      useThemedImageSrc("asset://x/first.svg", fetchFn),
    );
    expect(result.current).toBe("asset://x/first.svg");
    await waitFor(() =>
      expect(result.current?.startsWith("data:image/svg+xml")).toBe(true),
    );
    expect(decodeURIComponent(result.current!)).toContain(OVERLAY_INK);
  });

  it("keeps the raw file when the fetch fails", async () => {
    const fetchFn = vi.fn(async () => ({
      ok: false,
      status: 404,
    })) as unknown as typeof fetch;
    const { result } = renderHook(() =>
      useThemedImageSrc("asset://x/missing.svg", fetchFn),
    );
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(result.current).toBe("asset://x/missing.svg");
  });

  it("fetches once across re-renders with the default fetch", async () => {
    const fetchMock = okFetch(svg);
    vi.stubGlobal("fetch", fetchMock);
    try {
      const { result, rerender } = renderHook(() =>
        useThemedImageSrc("asset://x/stable.svg"),
      );
      await waitFor(() =>
        expect(result.current?.startsWith("data:")).toBe(true),
      );
      rerender();
      rerender();
      expect(fetchMock).toHaveBeenCalledTimes(1);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("serves a themed copy from cache without a second fetch", async () => {
    const fetchFn = okFetch(svg);
    const first = renderHook(() =>
      useThemedImageSrc("asset://x/cached.svg", fetchFn),
    );
    await waitFor(() =>
      expect(first.result.current?.startsWith("data:")).toBe(true),
    );
    first.unmount();
    const second = renderHook(() =>
      useThemedImageSrc("asset://x/cached.svg", fetchFn),
    );
    expect(second.result.current?.startsWith("data:")).toBe(true);
    expect(fetchFn).toHaveBeenCalledTimes(1);
  });
});
