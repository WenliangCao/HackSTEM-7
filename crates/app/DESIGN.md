# HackSTEM Field Safety Assistant — Design Standards & Motion Inventory

## Design Thesis & Visual Language

- **Audience**: Wind-farm field technicians (24h immediate safety) and site managers (7d scheduling & compliance) working outdoors in bright light and unreliable connectivity.
- **Core priority**: Answer *"Can I safely perform this task, at this place, at this time?"* within **3 seconds**. High contrast, crisp tabular numerals (`tabular_nums`), zero decorative weather clutter.
- **Targets**: Mobile-first (**iOS** primary demo, **Android** secondary, **macOS** 402×874 development preview). Touch targets >= 44pt, body text >= 15–16pt, safe areas respected (`p_safe_area`), keyboard inset respected (`pb_keyboard`).
- **Token-only colors**: All colors come from `theme.json` via `src/ui/theme.rs` (`theme().*` and custom semantic tokens `safety-go`, `safety-caution`, `safety-nogo`, `offline-accent`). Zero raw hex/rgb literals in views or controls.

## Semantic Tokens (`theme.json`)

| Role | Light | Dark | Purpose |
| :--- | :--- | :--- | :--- |
| `background` / `card` | `#f8fafc` / `#ffffff` | `#0b1120` / `#111827` | High-contrast outdoor light & low-glare dark surfaces |
| `primary` | `#0f4c81` | `#38bdf8` | Primary interactive action & selected state |
| `safety-go` / `safety-go-bg` / `safety-go-fg` | `#15803d` / `#dcfce7` / `#14532d` | `#4ade80` / `#052e16` / `#dcfce7` | Action `Go` & `RiskLevel::Low` & OK metric |
| `safety-caution` / `safety-caution-bg` / `safety-caution-fg` | `#b45309` / `#fef3c7` / `#78350f` | `#fbbf24` / `#451a03` / `#fef3c7` | Action `Delay` & `RiskLevel::Caution` & Warn metric |
| `safety-nogo` / `safety-nogo-bg` / `safety-nogo-fg` | `#b91c1c` / `#fee2e2` / `#7f1d1d` | `#f87171` / `#450a0a` / `#fee2e2` | Action `NoGo` & `RiskLevel::High` & Exceeded metric |
| `offline-accent` / `offline-bg` | `#6d28d9` / `#ede9fe` | `#c4b5fd` / `#2e1065` | Cached Offline & SMS Fallback mode badges |

## App `ui` Layer (`src/ui/`)

Feature screens compose ONLY `src/ui/` controls + NSH layout primitives (`view`, `text`, `scroll`, `virtual_list`, `when`, `each`, `dynamic`):
- `theme.rs`: Semantic token accessors (`safety_colors`, `offline_colors`, radii)
- `motion.rs`: Shared duration/easing/scale tokens (`INSTANT_MS = 120`, `FAST_MS = 180`, `BASE_MS = 240`, `SLOW_MS = 320`, `PRESS_SCALE = 0.97`, `reduce_motion` guards)
- `controls.rs`: `app_button`, `chip_button`, `surface_card`, `status_badge`, `section_title`, `metric_row`, `alert_banner`, `styled_input`, `styled_switch`, `empty_state`

## Motion Inventory (Required per `nsh-design-guides`)

| Screen / Element | State Change | Tool & Tokens | Reduced Motion |
| :--- | :--- | :--- | :--- |
| All buttons & chips (`ui/controls.rs`) | Press / Hover | `transition_transform` + `duration(FAST_MS)` + `active(scale(0.97))`; `hover(opacity(0.92))` | Instant opacity feedback only, no scale |
| Top bar role / locale / network pills | Selection change | `transition_colors` + `duration(FAST_MS)` | Instant swap |
| Decision hero card | Action / RiskLevel changes | `transition_colors` + `duration(BASE_MS)` + `motion().entering(FadeInUp)` on initial load | Instant swap |
| Windows 24h hourly strip & 7d cells | Hour tapped -> hazard inspector panel appears | `transition_colors` (`FAST_MS`) on selected cell; inspector card enters via `FadeInUp` (`BASE_MS`) | Instant appearance |
| Assistant chat messages | New user question / AI reply arrives | Row enters with `FadeInUp` (`BASE_MS`, 8pt rise); loading text pulses subtly | Instant appearance, static loading text |
| Alerts pre-armed banner & SMS broadcast | Alert card added / SMS simulated | `FadeInDown` (`BASE_MS`) on new alert/SMS entry | Instant appearance |
| Settings sheet (`nsh_base::sheet`) | Open / Close | Native sheet detent presentation + backdrop fade (`BASE_MS`) | Instant open/close |
| Offline simulation switch (`ui/controls.rs`) | Checked / Unchecked | Track color transition (`FAST_MS`), thumb `transition_transform` + `translate_x` (`FAST_MS`) | Instant thumb position |
| Bottom TabBar | Active tab switch | Native `UITabBar` / Material 3 selection on mobile; `transition_colors` (`FAST_MS`) on desktop fallback | Instant selection |
