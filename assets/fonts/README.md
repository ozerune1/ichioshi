Fonts built into the app:

- Inter (Regular, Medium, SemiBold, Bold), from Inter.ttc: the app's
  typeface. SIL Open Font License (Inter-LICENSE.txt).
- Symbols-DejaVu.ttf: the few symbols the app's icons use that Inter lacks
  (≡ ─ ▦ ◷ ⚙ ✦ ☰ ⋯), subset from DejaVu Sans (DejaVu-LICENSE.txt).
- Symbols-Noto.ttf: ⌕, subset from Noto Sans Symbols. SIL Open Font
  License (Noto-LICENSE.txt).
- themes/: the letters of the themes (Settings › Theme; src/app/gui/look.rs
  and mobile/src/themes.css say which has which), from Google Fonts, cut down to Latin letters by
  scripts/theme-fonts.py, which also makes the phone app's copies
  (mobile/public/fonts/themes). SIL Open Font License
  (themes/OFL.txt), but for Permanent Marker: Apache License 2.0
  (themes/PermanentMarker-LICENSE.txt).
