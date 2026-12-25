// The view, kept up to date: asked for again whenever the core says it
// changed (one request at a time; a change during one asks once more).
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { command, getView, type View } from "./api";
import { wear } from "./theme";

export const app = $state<{
  view: View | null;
  note: string | null;
  /** The settings group open (More), and its name. */
  section: { key: string; name: string } | null;
  /** An episode playing in its site's own player (YouTube's): see WebPlayer. */
  web: any | null;
}>({
  view: null,
  note: null,
  section: null,
  web: null,
});

let busy = false;
let again = false;

export async function refresh() {
  if (busy) {
    again = true;
    return;
  }
  busy = true;
  try {
    do {
      again = false;
      const view = await getView();
      wear(view.theme);
      app.view = view;
    } while (again);
  } finally {
    busy = false;
  }
}

export function start() {
  refresh();
  listen("changed", () => refresh());
  // What the player had to say (why it couldn't play).
  listen<string>("note", (e) => say(e.payload));
  // A video to play (where the app plays it here: on Android it goes
  // straight to the phone's player, not through this page).
  listen<any>("play", async (e) => {
    const p = e.payload;
    try {
      const r: any = await invoke("play", { request: p });
      if (r?.error) say(r.error);
      await command({
        do: "played",
        id: p.id,
        episode: p.episode,
        position: r?.position ?? 0,
        duration: r?.duration ?? 0,
        then: r?.then ?? null,
      });
    } catch (err) {
      say(String(err));
    }
  });
  // An episode from a site that plays it only in its own player
  // (YouTube's channels): that player, over everything (WebPlayer).
  listen<any>("play_web", (e) => {
    app.web = e.payload;
  });
  // A series' "Add files…" (or a visual novel's file, or Google Drive's
  // client file): the phone's own picker, which copies them into the
  // folder given; the core looks again and says what came in.
  listen<any>("pick", async (e) => {
    const p = e.payload;
    try {
      const r: any = await invoke("pick_files", { request: p });
      if (r?.cancelled) return;
      const said = { id: p.id, added: r?.added ?? 0, failed: r?.failed ?? [], other: r?.other ?? [] };
      // (A series' files; a visual novel's game or patch; Drive's client.)
      if (p.then === "vn_picked") await command({ do: "vn_picked", what: p.what, ...said });
      else if (p.then === "drive_client_picked") await command({ do: "drive_client_picked", ...said });
      else await command({ do: "picked", ...said });
    } catch (err) {
      say(String(err));
    }
  });
  // A Windows game (a visual novel's): the phone's own runtime runs it.
  listen<any>("run_game", async (e) => {
    try {
      // (It answers once the game's screen closes: its saves are synced.)
      const r: any = await invoke("run_game", { request: e.payload });
      // (Where its Windows' drive C: is: a game's installer's, what it
      // installed is looked for there.)
      await command({ do: "game_closed", played: r?.played ?? 0, drive_c: r?.drive_c ?? "" });
    } catch (err) {
      say(String(err));
    }
  });
  // Steam on the phone: its sign-in screen (the account and its games go
  // to the core), or signing out.
  listen<any>("steam_sign_in", async () => {
    try {
      const r: any = await invoke("steam_sign_in");
      if (r?.cancelled) return;
      await command({ do: "steam_signed_in", account: r.account, apps: r.apps ?? [] });
    } catch (err) {
      say(String(err));
    }
  });
  // A store's own sign-in page (MangaGamer, Johren, DLsite, Denpasoft): its session
  // goes to the core.
  listen<any>("web_sign_in", async (e) => {
    try {
      const r: any = await invoke("web_sign_in", { request: e.payload.page });
      if (r?.cancelled) return;
      await command({ do: "web_signed_in", store: e.payload.store, session: r.session ?? {} });
    } catch (err) {
      say(String(err));
    }
  });
  listen<any>("steam_sign_out", async () => {
    try {
      await invoke("steam_sign_out");
    } catch (err) {
      say(String(err));
    }
  });
  // A downloaded update: the phone's installer takes it from here.
  listen<any>("install", async (e) => {
    try {
      await invoke("install_update", { path: e.payload.path });
    } catch (err) {
      say(String(err));
    }
  });
}

/** Say something briefly (a greyed-out button's reason). */
export function say(text: string) {
  app.note = text;
  setTimeout(() => {
    if (app.note === text) app.note = null;
  }, 3500);
}
