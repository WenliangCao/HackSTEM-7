# FieldSafety UI Redesign (v2)

Mockups: `design/mockups/01-05*.png` · Source: `design/fieldsafety-redesign.pen` (open in pen.dev)

## Principles

- One question per screen. Order: verdict → why → when → details.
- Safety colours (go / caution / no-go) mean safety only. Brand blue means interaction or selection only. Everything else is neutral grey.
- Cards are separated by background, not outlines. Pills are only for things you can select.
- Type scale has four levels: verdict 48/800, screen title 20–28/700, body 15, caption 12–13 grey. Use tabular numerals for all numbers.
- Spacing follows an 8 pt grid with 16 pt page margins.
- No internal names in the UI (`InApp`, `PreArmedOffline`, `Offline Deterministic`, byte counts, `[SAFE-ALERT]`).

## Tokens (light)

| Token | Value | Token | Value |
|---|---|---|---|
| bg | #F4F5F7 | brand | #0F4C81 |
| surface | #FFFFFF | brand-soft | #E3EDF7 |
| surface-2 | #ECEEF2 | go / go-soft | #15803D / #E6F4EA |
| text / text-2 / text-3 | #0B1220 / #5B6474 / #8D95A3 | caution / bar / soft | #B45309 / #F59E0B / #FDF1E1 |
| divider | #E5E7EB | no-go / bar / soft | #B91C1C / #DC2626 / #FCE8E8 |

## Screens

1. **Header (all tabs, one row).**
   - Left: site name with a ▾. Tapping it opens a site sheet, and the coordinates live in that sheet. Below the name, a status line such as "● Online · updated 09:38".
   - Right: a gear button only.
   - Refresh is pull-to-refresh.
   - When offline: a grey dot, "Offline · data from 07:12", and a slim banner under the header.
   - Role, language and network chips are removed from the header.
2. **Decision.**
   - Task context row ("task · today · planned 08–16 ⇅"). Tapping it opens a sheet for picking the task and the period.
   - Verdict hero, full width, in one colour. It shows GO / WAIT / NO-GO, the safe window, and a one-line reason. Caution shows as a small chip inside the hero, never as a second badge.
   - "Today 06–22" hour bar, with the planned period underlined in brand blue.
   - "Why the window ends at HH:MM": only the 2–3 limiting factors. Each row shows value, limit, time, and a gauge. All other factors collapse into one "within limits" row.
   - "Explain this decision" (AI / offline advisor), collapsed by default.
3. **Settings (sheet from the gear).**
   - **Language**: "Follow system" is the default. The language list is EN / DE / ES / (DA).
   - **Role**: a segmented control.
   - **AI provider / key.**
   - **Demo & diagnostics**: simulate offline, test notification, cache size.
4. **Windows.**
   - Segmented control: Next 24 h / 7 days.
   - Two "best window" cards.
   - Vertical hour-by-hour list: time, colour bar, status, and the limiting factor with its limit. The current hour is highlighted as "Now".
   - The 7-day view is a day × 4-block heat grid.
5. **Alerts.**
   - One line: "Alerts work offline · cached 34 h".
   - Human-readable timeline of upcoming alerts.
   - SMS fallback shown as a message bubble.
6. **Assistant.** Keep the current layout, with three changes:
   - The purple context banner becomes one grey caption.
   - The suggestion chips sit directly above the input.
   - Answers carry the verdict colour.

## Tab bar icons

Native tab bar on each platform (iOS UITabBar / Android Material 3 NavigationBar), each with its own icon set. Both platforms switch to the new set; no separate Android mockup.

| Tab | iOS (SF Symbols) | Android (Material Symbols, vector drawable) |
|---|---|---|
| Decision | `checkmark.shield` | `verified_user` |
| Windows | `calendar.badge.clock` | `event_available` |
| Assistant | `sparkles` | `auto_awesome` |
| Alerts | `bell` (`bell.badge` when an alert is pending) | `notifications` (`notifications_active` when pending) |

Replace the old `android:ic_menu_*` system drawables in `crates/app/src/lib.rs`. Check the NSH docs for how a TabBarItem references a bundled Android drawable before adding the files.

## Language default

On launch:
1. If the user picked a language manually, use it (persisted).
2. Otherwise, read `locale_settings().languages` (nsh-core 0.6.1).
3. Take the first entry whose language subtag is supported (en / de / es, later da).
4. Fall back to `en`.

AI prompts use the same resolved language.

## Known logic issue to fix with the redesign

The current Decision screen can show **GO** while every factor below it reads **Unsafe**. The suspected cause: factors are evaluated over the whole planned period, while the verdict uses the recommended window. Fix it like this:
- The factor list shows values inside the recommended window.
- The reason line explains what happens after the window ends (e.g. "gusts 17.5 m/s from 15:00").

---

## Prompt for Codex

```text
Redesign the app UI per design/REDESIGN.md and the mockups in design/mockups/ (01-decision, 02-settings, 03-windows, 04-alerts, 05-states). Read both before coding.

Scope:
1. Tokens: update crates/app/theme.json + src/ui/theme.rs to the token table; remove the purple offline accent from views.
2. Header: rewrite views/top_bar.rs to one row (site ▾ + status line + gear). Remove role/locale/network chips. Refresh = pull-to-refresh. Offline = grey dot + slim banner.
3. Language: default to system via nsh-core `locale_settings().languages`, first supported subtag, else en; manual choice persisted in store.rs and only then overrides. Language picker lives in Settings ("Follow system" first).
4. Settings sheet (views/settings.rs): Language, Role (segmented), AI provider/key, Demo & diagnostics (simulate offline, test notification, cache size). Move all debug info out of Alerts.
5. Decision (views/decision.rs): task context row opening a picker sheet; single-colour verdict hero (GO/WAIT/NO-GO + window + one-line reason, caution as chip); 06–22 hour bar with planned-period underline; only limiting factors (value, limit, time, gauge) + "others within limits" row; collapsed AI explanation. Fix the GO-vs-Unsafe mismatch: factors must reflect the recommended window, the reason line explains what ends it. Add a core test for this.
6. Windows: 24 h / 7 days segmented, best-window cards, vertical hourly list with "Now" row; 7 days as day × 4-block grid.
7. Alerts: offline-ready line, human-readable upcoming alert timeline, SMS bubble preview. No enum names or byte counts.
8. Assistant: grey context caption, suggestion chips above input, verdict-coloured answers.
9. Tab bar icons: per the "Tab bar icons" table. iOS SF Symbols, Android bundled Material Symbols vector drawables replacing android:ic_menu_*. Check the NSH docs for how to reference a custom Android drawable.

Use sub-agents in parallel (tokens+header+settings / decision / windows / alerts+assistant), then integrate. Update DESIGN.md. Keep i18n keys for EN/DE/ES complete. Verify on the iPhone 18 Pro simulator (light + dark screenshots) and compare against the mockups. Run cargo test and clippy. Commit locally when done; do not push.
```
