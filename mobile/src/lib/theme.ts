// The theme the app wears (picked in More › Theme): its colours as CSS
// variables, and html[data-theme] for its styles (themes.css). Studio, the
// app's own look, is app.css alone: no attribute, no variables.
import { invoke } from "@tauri-apps/api/core";
import type { Theme } from "./api";

const KEY = "theme";
let worn = "";

/** Puts a theme on (nothing, if it's on already). */
export function wear(t: Theme | undefined) {
  if (!t || t.key === worn) return;
  put(t);
  // (The phone's own bars, over and under the page: Android's.)
  invoke("bars_color", { color: solid(t.vars["--bars"], t.vars["--bg"]) }).catch(() => {});
  try {
    localStorage.setItem(KEY, JSON.stringify(t));
  } catch {}
}

/** The theme from last time, until the core says which it is. */
export function wearLast() {
  try {
    const t = JSON.parse(localStorage.getItem(KEY) ?? "null");
    if (t?.key && t.vars) put(t);
  } catch {}
}

function put(t: Theme) {
  worn = t.key;
  const root = document.documentElement;
  root.removeAttribute("style");
  if (t.key === "studio") {
    delete root.dataset.theme;
    return;
  }
  root.dataset.theme = t.key;
  for (const [name, value] of Object.entries(t.vars)) root.style.setProperty(name, value);
}

/** Whether a theme's background is lit by the page's picture. */
export function lights(key: string | undefined): boolean {
  return key === "glass" || key === "quest";
}

/** A colour ("#rrggbbaa") over another, as "#rrggbb". */
export function solid(over: string, under: string): string {
  const parts = (c: string) => [1, 3, 5, 7].map((i) => parseInt(c.slice(i, i + 2) || "ff", 16));
  const [r, g, b, a] = parts(over);
  const below = parts(under);
  const mixed = [r, g, b].map((v, i) => Math.round((v * a + below[i] * (255 - a)) / 255));
  return `#${mixed.map((v) => v.toString(16).padStart(2, "0")).join("")}`;
}
