# HackSTEM Field Safety Assistant — Design Standards & Motion Inventory (v2)

## Design Thesis & Visual Language

- **Audience**: Wind-farm field technicians (24h immediate safety) and site managers (7d scheduling & compliance) working outdoors in bright light and unreliable connectivity.
- **Core priority**: Answer *"Can I safely perform this task, at this place, at this time?"* within **3 seconds**. Order on every screen: verdict → why → when → details.
- **Color discipline**: Safety colours (`go` / `caution` / `no-go`) mean safety only. Brand blue (`primary`) means interaction or selection only. Everything else is neutral grey. No purple offline accent.
- **Surface separation**: Cards are separated from the `#F4F5F7` / `#0B0F17` canvas by surface background (`#FFFFFF` / `#151B26`), never card outlines. Hairlines (`divider`) appear only inside grouped lists between rows.
- **Type scale**: Four clear levels — Verdict `48/800`, Screen/Window title `20–32/700`, Body `15`, Caption `12–13` muted grey. All numeric values use `tabular_nums`.
- **Zero internal jargon**: No raw enum names (`InApp`, `PreArmedOffline`, `Offline Deterministic`, `OpenAiChat`), no `[SAFE-ALERT]` prefix, and no raw byte counts in the UI.
- **Language default**: Follows device language via `nsh_core::prelude::locale_settings().languages` (first supported subtag among `en` / `de` / `es`, fallback `en`). Manual override persists in `Storage` and lives in Settings.
- **Targets**: Mobile-first (**iOS 15.0+** primary demo, **Android 8.0 API 26+** secondary, **macOS** 402×874 development preview). Touch targets >= 44pt, safe areas respected (`p_safe_area`), keyboard inset respected (`pb_keyboard`).
- **Icons & Tab Bar**:
  - Inline UI icons use a unified Lucide-style 24×24 stroke vector set (`src/ui/icons.rs`), rendered natively via `svg(ImageSrc::svg_markup(...))` with `currentColor`.
  - **iOS**: Native `UITabBar` (`nsh_core::mobile::tab_bar()`) with SF Symbols (`checkmark.shield`, `calendar.badge.clock`, `sparkles`, `bell` / `bell.badge` when alerts pending).
  - **Android**: Material 3 bottom NavigationBar rendered natively in NSH Rust with bundled Google Material Symbols vector paths (`verified_user`, `event_available`, `auto_awesome`, `notifications` / `notifications_active`), replacing `android:ic_menu_*` system drawables. *(Note: `nsh 0.6.1`'s `nsh package --target android` only compiles `mipmap-xxxhdpi` and `raw/*.ogg`, not custom `res/drawable/*.xml`, so native SVG vectors inside an NSH Material 3 bar work reliably under plain `nsh package` and `nsh run` without APK patching.)*

## Semantic Tokens (`theme.json`)

| Role | Light | Dark | Purpose |
| :--- | :--- | :--- | :--- |
| `background` (`bg`) / `card` (`surface`) | `#f4f5f7` / `#ffffff` | `#0b0f17` / `#151b26` | Page canvas & borderless cards |
| `muted` (`surface-2`) / `border` (`divider`) | `#eceef2` / `#e5e7eb` | `#202838` / `#252e3f` | Segmented tracks, gauges, SMS bubble, offline banner, row hairlines |
| `foreground` / `muted-foreground` / `text-subtle` | `#0b1220` / `#5b6474` / `#8d95a3` | `#f3f6fa` / `#9ca5b5` / `#6e788a` | Primary, secondary, and tertiary text |
| `primary` (`brand`) / `accent` (`brand-soft`) | `#0f4c81` / `#e3edf7` | `#4da3ff` / `#172b44` | Interactive actions, selection, planned-period marker, "Now" row tint |
| `button-primary` / `button-primary-foreground` | `#0f4c81` / `#ffffff` | `#1e5aa8` / `#ffffff` | Filled primary actions (WCAG AA ≥ 4.5:1) |
| `safety-go` / `bar` / `bg` / `fg` | `#15803d` / `#15803d` / `#e6f4ea` / `#15803d` | `#147538` / `#22c55e` / `#102b1b` / `#4ade80` | Action `Go`, safe bars, all-clear icons |
| `safety-caution` / `bar` / `bg` / `fg` | `#b45309` / `#f59e0b` / `#fdf1e1` / `#b45309` | `#a14c08` / `#f59e0b` / `#2e1e0b` / `#fbbf24` | Action `Wait`, caution bars, warning-margin gauges |
| `safety-nogo` / `bar` / `bg` / `fg` | `#b91c1c` / `#dc2626` / `#fce8e8` / `#b91c1c` | `#b91c1c` / `#ef4444` / `#331417` / `#f87171` | Action `No-go`, exceeded bars, critical alerts |
| `switch-track-off` / `switch-thumb` / `scrim` | `#e2e5ea` / `#ffffff` / `#0000003d` | `#323c4e` / `#f3f6fa` / `#00000099` | Switch off track, thumb, bottom-sheet backdrop scrim |

## App `ui` Layer (`src/ui/`)

Feature screens compose ONLY `src/ui/` controls + NSH layout primitives (`view`, `text`, `scroll`, `virtual_list`, `when`, `each`, `dynamic`):
- `theme.rs`: Semantic token accessors (`go_tone`, `caution_tone`, `nogo_tone`, `brand_tone`, `neutral_tone`, `text_subtle`, `hero_foreground`, `hero_chip_bg`, `primary_button_bg`, `primary_button_fg`, `switch_track_off`, `switch_thumb`, `scrim_color`, `grabber_color`)
- `icons.rs`: Unified vector SVG library (`Icon`, `icon_view`, `dynamic_icon_view`, `icon_tile`, `dynamic_icon_tile`); icon tiles use continuous corners, a surface fill, and a theme border
- `motion.rs`: Shared duration/easing/scale tokens (`INSTANT_MS = 120`, `FAST_MS = 180`, `BASE_MS = 240`, `PRESS_SCALE = 0.97`, `enter_fade_up`, `enter_fade_down`, `reduce_motion` guards)
- `controls.rs`: `app_button`, `prompt_button`, `prompt_chip_button`, `surface_card`, `grouped_card`, `list_divider`, `sheet_grabber`, `segmented_container`, `segmented_option`, `single_choice_group`, `single_choice_chip`, `single_choice_row`, `collapsible_section`, `disclosure_trigger`, `status_badge`, `status_badge_with_icon`, `section_title`, `styled_input`, `composer_input`, `composer_bar`, `composer_send_button`, `styled_switch`, `alert_banner`, `empty_state`, `assistant_title`, `assistant_context_caption`, `assistant_empty_state`, `assistant_loading`, `assistant_reply_header`, `assistant_fallback_notice`, `user_message_bubble`, `assistant_spinner`, `chat_markdown`, `tool_disclosure_card`

## Motion Inventory (Required per `nsh-design-guides`)

| Screen / Element | State Change | Tool & Tokens | Reduced Motion |
| :--- | :--- | :--- | :--- |
| All buttons & chips (`ui/controls.rs`) | Press / Hover | `transition_transform` + `duration(FAST_MS)` + `active(scale(0.97))`; `hover(opacity(0.92))` | Instant opacity feedback only, no scale |
| Header site selector & settings gear (`top_bar.rs`) | Tap to open sheet; online ↔ offline dot & slim banner | `transition_colors` (`FAST_MS`); offline banner enters via `enter_fade_down` (`BASE_MS`) | Instant swap, no banner slide |
| Header forecast source label (`top_bar.rs`) | Provider / fallback / cache / demo source changes | `dynamic` + `enter_fade_up` (`FAST_MS`, 8pt rise + fade) | Immediate label swap, no translation |
| Site / Task / Settings sheets (`nsh_base::sheet`) | Open / Close | Native sheet presentation + backdrop scrim fade (`BASE_MS`) | Instant open/close |
| Decision hero card (`decision.rs`) | Verdict GO / WAIT / NO-GO changes | Single-colour fill `transition_colors` (`BASE_MS`) + `enter_fade_up` on mount | Instant colour swap |
| Decision "within limits" details | Expand / Collapse | `nsh_base::collapsible().reveal(true)` with a critically damped `Spring::new(FAST_MS)` height reveal; details enter with `enter_fade_up` (`BASE_MS`, 8pt rise) | The collapsible jumps open/closed and the details fade is skipped |
| Decision "Explain this decision" | Expand / Collapse | `nsh_base::collapsible().reveal(true)` with a critically damped `Spring::new(FAST_MS)` height reveal; explanation enters with `enter_fade_up` (`BASE_MS`, 8pt rise) | The collapsible jumps open/closed and the explanation fade is skipped |
| Pull-to-refresh (`decision`, `windows`, `alerts`) | Pull & release refresh | Native `Scroll::refreshing` / `on_refresh` platform spinner | System spinner |
| Windows segmented control & 24h / 7d rows (`windows.rs`) | Segment toggle & hour row expand | `transition_colors` (`FAST_MS`); the shared `ui::controls::collapsible_region` wraps NSH `Collapsible` with a `FAST_MS` reveal; expanded hour detail enters via `enter_fade_up` (`BASE_MS`); hourly status uses semantic icon tiles | Instant swap |
| Alerts timeline rows (`alerts.rs`) | Timeline update | Subtle `enter_fade_down` (`BASE_MS`) on mount | Instant appearance |
| Assistant messages (`assistant.rs`) | Question / reply first appears; a previously shown row returns after scrolling | Each message ID enters once via `enter_fade_up` (`BASE_MS`, 8pt rise); recycled rows showing a known ID appear immediately. Tool details use `nsh_base::collapsible().reveal(true)`; tool caret rotates with a 220ms ease-out | Immediate appearance, layout and caret changes; the native collapsible disables its spring |
| Assistant conversation (`assistant.rs`) | New messages arrive while following; user scrolls away or sends a question | `virtual_list.follow_end(40pt)` preserves the end position near the bottom; scroll events update follow state during dragging, and `scroll_to_end(!reduce_motion())` runs after content changes only while following | `scroll_to_end(false)` jumps immediately; native `follow_end` keeps visible content stable when away from the end |
| Assistant loading (`assistant.rs`) | Reply is being evaluated | 14pt native spinner rotates in 800ms; send button uses the shared press feedback | Spinner remains static |
| Settings offline switch (`settings.rs`) | Switch toggle | Track/thumb `transition_colors` + `translate_x` (`FAST_MS`) | Instant toggle |
| Settings AI drawer (`settings.rs`) | Either summary row expands/collapses the form | `nsh_base::collapsible().reveal(true)` with a critically damped `Spring::new(FAST_MS)` height reveal; form appears clipped with the reveal | Immediate open/close with no spring |
| Settings weather-source drawer (`settings.rs`) | Weather source row expands/collapses options | `nsh_base::collapsible().reveal(true)` with a critically damped `Spring::new(FAST_MS)` height reveal; options appear clipped with the reveal | Immediate open/close with no spring |
| Bottom TabBar (`lib.rs`) | Active tab switch | Native `UITabBar` on iOS; Material 3 pill `transition_colors` (`FAST_MS`) + ripple on Android | Instant selection |
