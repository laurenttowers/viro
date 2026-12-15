# Viro Studio UI Design System & Rules

This document defines the canonical visual rules, geometry, spacing, color elevation, motion system, and component templates for Viro's default theme (**Viro Midnight**) and all derived themes. Every screen, toolbar, card, popover, modal, and inline control in `src/ui/` must follow these rules so the entire application feels cohesive and crafted by one studio.

---

## 1. Core Principles

1. **One visual language everywhere.** The sidebar's calm obsidian precision is the baseline for the entire app. No view, menu, or dialog may fall back to unstyled stock `egui` widgets (`ui.button`, `ui.small_button`, `ui.checkbox`, `ui.menu_button`, `ui.selectable_value`, raw `TextEdit`, raw `ComboBox`) when a Viro studio component exists.
2. **Continuous corners and capsules.** Use squircles for surfaces, rows and standard controls. Use capsules for badges, chips, switches and slider tracks. Both honor sharp themes.
3. **Calm obsidian depth, disciplined lavender accent.** Neutral obsidian surfaces carry hierarchy through subtle step elevations and crisp 1px hairline borders. Saturated lavender/violet (`tokens().accent` / `tokens().lavender`) is reserved for active states, primary CTAs, focus rings, active toggles, and links — never decorative clutter.
4. **No AI-template chrome.** Avoid decorative status dots, fake "Live" pulses, gratuitous gradients, or noisy pill spam. Surface errors and indexing state only when actionable.
5. **Tasteful, optional, interruptible motion.** Animations acknowledge input immediately, settle smoothly with zero layout jitter, stop repainting the instant they reach rest (0% idle CPU), and resolve instantaneously under `reduced_motion` or `MotionStyle::Off`.

---

## 2. Spacing, Margin & Sizing Scale (4px Base Grid)

| Token | Value | Usage |
| --- | --- | --- |
| `SPACE_XS` | `4.0` | Tight icon/label gap, inline chip gap, hairline offsets |
| `SPACE_SM` | `8.0` | Toolbar control gaps, row internal gaps, menu padding |
| `SPACE_MD` | `12.0` | Compact page padding, section header gaps, modal gaps |
| `SPACE_LG` | `16.0` | Standard card inner padding, grid column gaps, section gaps |
| `SPACE_XL` | `24.0` | Desktop page outer padding, major section vertical breaks |
| `SPACE_2XL` | `32.0` | Hero breathing room, empty-state vertical cushion |

### Standard Heights & Widths
- **Control heights**:
  - `CONTROL_SM = 26.0` (compact chips, icon buttons, inline table actions like `TSV` / `Reset sort`)
  - `CONTROL_MD = 30.0` (standard buttons, dropdown triggers, inputs, menu rows, segmented bars)
  - `CONTROL_LG = 36.0` (primary search inputs, prominent page CTAs)
  - `CONTROL_HERO = 42.0` (Search page hero input)
- **Page content max widths** (never let form controls stretch across 2560px+ monitors):
  - Home dashboard: `1120.0` (centered when wider)
  - Search workspace: `900.0` (centered when wider)
  - Extensions & Settings content: `920.0` (Settings right column `760.0`)
  - Library / Collections: full pane width with `24px` horizontal / `20px` vertical padding (`12px` when `< 560px`)
- **Popup / Menu widths** default to the larger of the trigger width and `224.0`. Explicit widths include the `6px` inner margin on each side. Rows are `30px` tall with `4px` gaps.

---

## 3. Squircle Geometry & Radius Scale

In `src/ui/squircle.rs`, continuous superellipse corners use `n = 2.8` and a 1.35× shoulder, capped at half the shorter side. Use `paint_pill` for circular endcaps and `pill_panel` for content-sized capsules. Switch and slider thumbs are circles.

All radii derive proportionally from `tokens().radius` (default Viro Midnight `corner_radius = 6`, or `0` when sharp):

| Role | Helper | Default (radius = 6) | Usage |
| --- | --- | --- | --- |
| `XS` | `radius_xs()` | `6.0` | Checkboxes and small swatches |
| `SM` | `radius_sm()` | `8.0` | Rows, icon buttons, small buttons, menu items, inputs |
| `MD` | `radius_md()` | `10.0` | Standard buttons, segmented controls, popovers, toolbars |
| `LG` | `radius_lg()` | `14.0` | Cards, section containers, modals, floating sidebar/inspector, tables |

When `t.radius == 0`, every helper returns `0.0`.

---

## 4. Color & Surface Elevation Hierarchy (Viro Midnight Default)

| Layer | Token | Hex | Role |
| --- | --- | --- | --- |
| L0 Ground | `window` | `#09090B` | Deepest canvas behind floating panes |
| L1 Workspace | `sidebar` / `bg` | `#0E0E11` / `#101014` | Primary sidebar & central pane surfaces |
| L2 Card / Surface | `panel` | `#141418` | Grouped cards, table frames, list containers |
| L3 Elevated | `elevated` | `#19191F` | Secondary buttons, popovers, menus, modals and floating bars |
| L4 Input / Control | `input` | `#1C1C23` | Inputs and inactive switches |
| Interactive Hover | `hover` | `#23232C` | Hover fill for rows, buttons, cards |
| Interactive Selected | `selected` | `#2C2240` | Active tab, active nav row, selected list item |
| Interactive Pressed | `pressed` | `#3A2C54` | Pointer-down fill |
| Hairlines | `subtle` / `border` / `strong` | `#1A1A20` / `#222229` / `#30303B` | Dividers, resting borders, elevated borders |
| Typography | `text` / `secondary` / `muted` | `#F4F4F5` / `#B4B4BD` / `#8E8E9B` | Primary ink, supporting labels, quiet metadata |
| Accent | `accent` / `lavender` / `purple_bg` | `#B69AFA` / `#C2A8FF` / `#211A32` | Focus rings, active chips, links and icon badges |

Use `primary_fill(t)` for primary buttons, checked boxes and active switches. Midnight uses luminous violet `#6F52E8` with white text. Pair the fill with `on_accent(fill)` across presets. Fields and selects use a contrast-checked 1 pt inset edge at rest, a 2 pt inset focus edge, and a stable input fill. Reserve `border` for decorative separation.

Use `squircle_panel` for inline surfaces and `squircle_floating_panel` for layered shadows and a dark-mode sheen. Both paint borders after child content. Use `paint_squircle_shadow` before painting a floating surface with known bounds.

Every theme preset must maintain WCAG AA contrast (`>= 4.5:1` for body text, `>= 3.0:1` for UI graphics/controls).

---

## 5. Typography Scale

On Windows, `medium` uses Segoe UI Regular (400) for everyday controls. Reserve Segoe UI Semibold (600) for titles, active tabs, selected segments and primary actions. `medium(size)` and `semibold(size)` apply the appearance font adjustment once and enforce a 9pt minimum.

| Role | Font | Size | Color |
| --- | --- | --- | --- |
| Page Title | `semibold` | `24.0` | `tokens().text` |
| Section Heading | `semibold` | `15.5` | `tokens().text` |
| Card Title | `semibold` | `14.5` | `tokens().text` |
| Button / Select / Segment | `medium` or `semibold` | `13.0` | `tokens().text` |
| Secondary / Description | `proportional` | `12.5` | `tokens().secondary` / `tokens().muted` |
| Section Caption (ALL CAPS) | `medium` | `11.0` | `tokens().muted` |
| Badge / Keycap / Counter | `medium` | `11.5` | semantic tint or `tokens().muted` |

---

## 6. Motion & Animation System (Optional & Theme-Customizable)

Each `Theme.layout` defines a `motion: MotionProfile`. Schema 1 themes omit the default profile on save and restore it when absent. Preset changes retain the current profile.
- `style: MotionStyle` (`Off`, `Subtle`, `Crisp` [default], `Fluid`, `Snappy`)
- `scale: f32` (`0.5..=2.0`, default `1.0`) — theme-level timing multiplier
- `transitions: bool` — page/tab/modal settle animations
- `hover_glow: bool` — smooth hover fill & border tint transitions

Global `reduced_motion` or `MotionStyle::Off` resolves all animations in 0ms.
Easing uses cubic ease-out (`1 - (1 - t)^3`) for crisp/snappy interactive feedback and custom smooth settle (`cubic_bezier(0.22, 1.0, 0.36, 1.0)`) for sliding segmented pills, switches, and panel transitions.

---

## 7. Canonical Component Templates (`src/ui/components.rs`)

Use these primitives across all views instead of raw `egui` widgets:
- **Buttons**: `ui_button_enabled`, `ui_button_sized`, `icon_button`, `ui_dismissible_chip`, `ui_button(ui, label, variant)` / `ui_icon_text_button(ui, icon, label, variant)` / `ui_chip_button(ui, label, active)` with `ButtonVariant::{Primary, Secondary, Ghost, Danger, Subtle}`
- **Triggers & Menus**: `ui_menu_button`, `ui_menu_button_open_close`, `ui_popup_menu`, `studio_context_menu`, `ui_menu_item`, `ui_menu_toggle`, `ui_menu_toggle_icon`, `ui_menu_section`, `ui_menu_separator`
- **Toggles & Checkboxes**: `ui_toggle(ui, &mut bool, label)` (36×20 capsule with a circular thumb, 30×17 in menus), `ui_checkbox(ui, &mut bool, label)` (custom squircle box + vector check)
- **Segmented Controls**: `ui_segmented(ui, id, &mut T, &[(T, &str)])` (recessed panel track with an elevated neutral sliding pill and a white face on light themes)
- **Inputs & Selects**: `ui_text_input`, `ui_search_hero`, `ui_select`, `ui_select_menu`, `ui_color_swatch`, `ui_color_swatch_rgba`
- **Sliders**: `ui_slider_f64` / `ui_slider_usize_log` / `ui_slider_f32` / `ui_slider_i8` / `ui_slider_u8` / `ui_slider_usize` (4px capsule track, circular thumb with an accent ring and a separate value readout)
- **Containers**: `ui_card`, `ui_section_card`, `ui_page_header`, `ui_stat_card`, `ui_empty_state`, `badge`, `ui_keycap`, `ui_setting_row`, `ui_modal`, `bottom_bar_frame`, `ui_collapsible`

All interactive components must:
1. Show `CursorIcon::PointingHand` when enabled.
2. Provide `WidgetInfo` for accessibility.
3. Animate hover/active transitions smoothly via the theme's motion profile.
4. Respect `tokens().radius == 0` and all built-in + custom themes (including light `Paper` and `High Contrast`).
