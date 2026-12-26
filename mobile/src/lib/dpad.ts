// Moving around the app with a TV remote's D-pad (or a keyboard's arrow
// keys): an arrow moves the focus to the nearest control that way, on the
// layer on top (a reader, a sheet, the YouTube player, else the page), and
// scrolls it into view. Where there's none that way, the list it's in
// scrolls instead, so text with nothing to press can still be read.
//
// Overlays mark their root with data-layer. An element with data-home is
// where the focus goes on a layer that's just opened (a reader's page);
// data-start marks where to start looking on one without (the page, not
// the bar above it). A component that wants an arrow itself (the readers
// turning pages) takes it on the document and calls preventDefault: this
// runs on the window, after them.

type Dir = "left" | "right" | "up" | "down";

const DIRS: Record<string, Dir> = {
  ArrowLeft: "left",
  ArrowRight: "right",
  ArrowUp: "up",
  ArrowDown: "down",
};

const FOCUSABLE = [
  "button:not([disabled])",
  "a[href]",
  "input:not([disabled]):not([type=hidden])",
  "select:not([disabled])",
  "textarea:not([disabled])",
  "iframe",
  "[tabindex]:not([tabindex='-1'])",
].join(",");

// Text boxes keep the arrows that move the caret.
const TEXT_INPUTS = new Set(["text", "search", "email", "url", "tel", "password", "number"]);

/** The layer on top: the open overlay with the highest z-index, else the page. */
function layer(): HTMLElement {
  let top: HTMLElement = document.body;
  let z = -Infinity;
  for (const el of document.querySelectorAll<HTMLElement>("[data-layer]")) {
    const n = Number(getComputedStyle(el).zIndex) || 0;
    if (n >= z) {
      z = n;
      top = el;
    }
  }
  return top;
}

function shown(el: HTMLElement): boolean {
  const r = el.getBoundingClientRect();
  if (r.width === 0 && r.height === 0) return false;
  const s = getComputedStyle(el);
  return s.visibility !== "hidden" && s.display !== "none";
}

/** Everything that can take the focus on a layer (a page's lower layers left out). */
function controls(scope: HTMLElement): HTMLElement[] {
  const nested = scope === document.body ? [...document.querySelectorAll<HTMLElement>("[data-layer]")] : [];
  return [...scope.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(
    (el) => shown(el) && !el.closest("[inert]") && !nested.some((l) => l.contains(el)),
  );
}

function onScreen(r: DOMRect): boolean {
  return r.bottom > 0 && r.right > 0 && r.top < innerHeight && r.left < innerWidth;
}

/** Where the focus starts on a layer: its home, else the first control in view. */
function start(scope: HTMLElement) {
  const home = scope.querySelector<HTMLElement>("[data-home]");
  if (home && shown(home)) return focus(home);
  const inStart = scope.querySelector<HTMLElement>("[data-start]");
  const all = controls(scope);
  const first =
    all.find((el) => inStart?.contains(el) && onScreen(el.getBoundingClientRect())) ??
    all.find((el) => onScreen(el.getBoundingClientRect())) ??
    all[0];
  if (first) focus(first);
}

function focus(el: HTMLElement) {
  el.focus({ preventScroll: true });
  el.scrollIntoView({ block: "nearest", inline: "nearest" });
}

// What was focused last with the remote: it may go away (a Download button,
// once pressed). Where it was, and what it was in, up to the page (or the
// layer over it).
let last: { el: HTMLElement; at: DOMRect; around: HTMLElement[] } | null = null;

function remember() {
  const el = document.activeElement as HTMLElement | null;
  if (!el || el === document.body) return;
  const around: HTMLElement[] = [];
  const page = el.closest("main, [data-layer]");
  for (let e = el.parentElement; page && e && e !== page; e = e.parentElement) around.push(e);
  last = { el, at: el.getBoundingClientRect(), around };
}

/**
 * What was focused is gone: onto the nearest to it, in what's left of what
 * it was in (its row, else its list…). Not on a new page: whether it did.
 */
function regain(scope: HTMLElement): boolean {
  if (!last || (last.el.isConnected && shown(last.el) && !last.el.matches(":disabled"))) return false;
  const { at, around } = last;
  const x = (at.left + at.right) / 2;
  const y = (at.top + at.bottom) / 2;
  for (const box of around) {
    if (!box.isConnected || !scope.contains(box)) continue;
    let best: HTMLElement | null = null;
    let bestAway = Infinity;
    for (const el of controls(box)) {
      const r = el.getBoundingClientRect();
      const away = Math.hypot((r.left + r.right) / 2 - x, (r.top + r.bottom) / 2 - y);
      if (away < bestAway) {
        bestAway = away;
        best = el;
      }
    }
    if (best) {
      focus(best);
      remember();
      return true;
    }
  }
  return false;
}

/**
 * The nearest control the way pressed: the gap along the way it goes,
 * plus (weighted more) how far it is off to the side. One past the edge
 * comes first; else one whose middle is further that way.
 */
function nearest(from: HTMLElement, dir: Dir, all: HTMLElement[]): HTMLElement | null {
  const a = from.getBoundingClientRect();
  const ax = (a.left + a.right) / 2;
  const ay = (a.top + a.bottom) / 2;
  // On a TV the tabs are beside the page: up and down stay on the one
  // they're on; left and right go between the two.
  const beside = document.documentElement.classList.contains("tv") && (dir === "up" || dir === "down");
  const rail = !!from.closest("nav");
  let best: HTMLElement | null = null;
  let bestScore = Infinity;
  for (const pass of [true, false]) {
    for (const el of all) {
      if (el === from || el.contains(from) || from.contains(el)) continue;
      if (beside && !!el.closest("nav") !== rail) continue;
      const b = el.getBoundingClientRect();
      const bx = (b.left + b.right) / 2;
      const by = (b.top + b.bottom) / 2;
      const past = pass
        ? { left: b.right <= a.left + 1, right: b.left >= a.right - 1, up: b.bottom <= a.top + 1, down: b.top >= a.bottom - 1 }[dir]
        : { left: bx < ax, right: bx > ax, up: by < ay, down: by > ay }[dir];
      if (!past) continue;
      const along =
        dir === "left" ? a.left - b.right : dir === "right" ? b.left - a.right : dir === "up" ? a.top - b.bottom : b.top - a.bottom;
      const side =
        dir === "left" || dir === "right"
          ? Math.max(0, b.top - a.bottom, a.top - b.bottom)
          : Math.max(0, b.left - a.right, a.left - b.right);
      // (Left and right keep to the row, about: not from an episode's
      // button at the bottom to the days at the top. The tabs beside the
      // page are gone to from anywhere.)
      const across = dir === "left" || dir === "right";
      if (across && !rail && !el.closest("nav") && side > 40 + 2 * a.height) continue;
      const centre = dir === "left" || dir === "right" ? Math.abs(by - ay) : Math.abs(bx - ax);
      const score = Math.max(0, along) + 2 * side + 0.1 * centre;
      if (score < bestScore) {
        bestScore = score;
        best = el;
      }
    }
    if (best) return best;
  }
  return null;
}

/** The nearest box around an element that scrolls the way pressed. */
function scroller(from: Element, dir: Dir): HTMLElement | null {
  const down = dir === "up" || dir === "down";
  for (let el: Element | null = from; el && el !== document.documentElement; el = el.parentElement) {
    const h = el as HTMLElement;
    const s = getComputedStyle(h);
    if (down && /(auto|scroll)/.test(s.overflowY) && h.scrollHeight > h.clientHeight) return h;
    if (!down && /(auto|scroll)/.test(s.overflowX) && h.scrollWidth > h.clientWidth) return h;
  }
  return null;
}

function keepsArrows(el: Element | null, dir: Dir): boolean {
  if (!el) return false;
  if (el instanceof HTMLTextAreaElement) return true;
  if (el instanceof HTMLInputElement) {
    if (TEXT_INPUTS.has(el.type)) return dir === "left" || dir === "right";
    if (el.type === "range") return dir === "left" || dir === "right";
  }
  return (el as HTMLElement).isContentEditable === true;
}

function onKey(e: KeyboardEvent) {
  const dir = DIRS[e.key];
  if (!dir || e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
  const active = document.activeElement as HTMLElement | null;
  if (keepsArrows(active, dir)) return;
  const scope = layer();
  e.preventDefault();
  // Nothing focused yet, or the focus is under a layer that's opened since.
  if (!active || active === document.body || !scope.contains(active) || !shown(active)) {
    if (!regain(scope)) start(scope);
    return;
  }
  const next = nearest(active, dir, controls(scope));
  if (next) {
    focus(next);
    return;
  }
  const box = scroller(active, dir);
  if (box) {
    const by = 0.6;
    box.scrollBy({
      top: dir === "up" ? -box.clientHeight * by : dir === "down" ? box.clientHeight * by : 0,
      left: dir === "left" ? -box.clientWidth * by : dir === "right" ? box.clientWidth * by : 0,
    });
  }
}

/** Starts listening; once, at startup. */
export function dpad() {
  let keys = false;
  addEventListener("keydown", (e) => {
    keys = true;
    // (Before a press: where it is as it's pressed.)
    remember();
    onKey(e);
    remember();
  });
  addEventListener("pointerdown", () => {
    keys = false;
    last = null;
  });
  // As soon as it's gone, not at the next press: the outline stays.
  new MutationObserver(() => {
    if (keys && last && (!document.activeElement || document.activeElement === document.body)) regain(layer());
  }).observe(document.body, { childList: true, subtree: true });
}
