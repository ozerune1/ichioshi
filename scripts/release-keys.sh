# Sourced by the release builds (scripts/*/build.sh): the API clients built
# into them, so signing in to AniList and MyAnimeList needs no setup, and the
# YouTube Data API key that finds official channels' episodes. They're read
# from a file kept outside the repository,
#   ~/.local/share/ichioshi-release/keys.env (ICHIOSHI_KEYS: another file),
# of lines like
#   ICHIOSHI_ANILIST_CLIENT_ID='...'
#   ICHIOSHI_ANILIST_CLIENT_SECRET='...'
#   ICHIOSHI_MAL_CLIENT_ID='...'
#   ICHIOSHI_MAL_CLIENT_SECRET='...'   (only if MyAnimeList gave one)
#   ICHIOSHI_YOUTUBE_API_KEY='...'     (without it, YouTube isn't offered)
#   ICHIOSHI_GOOGLE_CLIENT_ID='...'    (a "Desktop app" OAuth client, for
#   ICHIOSHI_GOOGLE_CLIENT_SECRET='...' syncing accounts through Drive)
# or, without the file, from the environment (GitHub Actions: the
# repository's secrets of those names).
# Without either, a build has none: signing in asks for your own client.
keys=${ICHIOSHI_KEYS:-$HOME/.local/share/ichioshi-release/keys.env}
# Whether each is there (never what it is).
has() { if [ -n "$1" ]; then echo yes; else echo no; fi; }
if [ -f "$keys" ]; then
    set -a
    # shellcheck disable=SC1090
    . "$keys"
    set +a
    from=$keys
else
    from="the environment"
    export ICHIOSHI_ANILIST_CLIENT_ID ICHIOSHI_ANILIST_CLIENT_SECRET ICHIOSHI_MAL_CLIENT_ID ICHIOSHI_MAL_CLIENT_SECRET ICHIOSHI_YOUTUBE_API_KEY ICHIOSHI_GOOGLE_CLIENT_ID ICHIOSHI_GOOGLE_CLIENT_SECRET 2>/dev/null || true
fi
if [ -n "${ICHIOSHI_ANILIST_CLIENT_SECRET:-}${ICHIOSHI_MAL_CLIENT_ID:-}" ]; then
    echo "API clients built in (from $from): AniList $(has "${ICHIOSHI_ANILIST_CLIENT_SECRET:-}"), MyAnimeList $(has "${ICHIOSHI_MAL_CLIENT_ID:-}"), YouTube $(has "${ICHIOSHI_YOUTUBE_API_KEY:-}"), Google sync $(has "${ICHIOSHI_GOOGLE_CLIENT_SECRET:-}")" >&2
else
    echo "No $keys and none in the environment: this build has no API clients of its own" >&2
fi
