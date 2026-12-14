// The big-screen layout, on a TV: the four tabs down the left side, the
// app a size bigger, more posters to a row (html.tv in app.css and
// App.svelte). A TV is told by having nothing to point with, a remote's
// D-pad only: Android's web view reports no pointer where there's no
// touchscreen and no mouse. (A TV with an air mouse keeps the phone layout,
// which works there too.)
const query = matchMedia("(pointer: none) and (min-width: 600px)");

function set() {
  document.documentElement.classList.toggle("tv", query.matches);
}

/** Puts the layout to match the screen, now and whenever it changes. */
export function tvLayout() {
  set();
  query.addEventListener("change", set);
}
