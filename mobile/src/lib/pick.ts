// What a <select> shows: the option the core says is on, whenever it says so.
// (An <option>'s `selected` counts only until someone picks in the <select>:
// after that, "Clear choices" let the choices go and the menus went on
// showing them.)
export const showing = (options: { on?: boolean }[]) => (select: HTMLSelectElement) => {
  const at = options.findIndex((o) => o.on);
  if (at >= 0 && select.selectedIndex !== at) select.selectedIndex = at;
};
