# Download Page — Page Override

> Scope: `crates/bcl-ui/src/pages/download.rs` (render) + `crates/bcl-ui/src/app.rs` (flow state).
> This file **overrides** `design-system/baocraft-launcher/MASTER.md` for the Download page only.
> Master Web/CSS tokens (Lora/Raleway, GSAP, hex CSS variables) are **not** used here;
> the authority is `crates/bcl-ui/src/theme.rs` tokens + the runtime Material You palette `Palette`.

> **LATEST correction (2026-11-18, horizontal columns):** the user clarified they do not want a download-specific vertical nav at all. Final implementation: the **global left nav stays exactly as on other pages**. Inside the download content, a horizontal top tab strip has `游戏下载 | 资源下载`; when `资源下载` is selected, a compact horizontal row of vector dot + label selectors switches the five resource kinds (模组/整合包/数据包/资源包/光影). There is no inner rail and no download-specific left nav. `App::download_nav_rows` was removed. Older notes below about replacing/reusing the left nav are historical and superseded.
>
> Still-current PCL-style geometry:
> - Download nav rows are 36px; section heading "社区资源" separates install and the five kinds.
> - Install version list copies PCL `ShowMinecraftVersionList`: top search/filter row, "最新版本" card first, then collapsed 正式版 / 预览版 / 远古版 / 愚人节版 cards with 40px title bars and 42px version rows.
> - Component config copies PCL `PanSelect`: editable name card, compact component cards with vector radio dots, bottom-centered "开始下载".
> - Community resources copies PCL `PageResource` + `MyResourceItem`: search card + 64px result rows with 50px icon tile; detail is a subpage with a back button.
>
> **Latest interaction/asset fixes (2026-11-18):**
> - Version rows use the PCL pixel-art icons embedded from `PCL-main/Plain Craft Launcher 2/Images/Blocks` (`Grass`, `CommandBlock`, `CobbleStone`, `GoldBlock`) via `App::download_icon`.
> - Loader cards use PCL icons too: Fabric/Quilt use `Fabric.png`, Forge uses `Anvil.png`, NeoForge uses `NeoForge.png`.
> - Loader cards have **no 选择 button**: clicking the whole card selects it; selecting a loader expands a compact in-card version list (drawer-style rows), replacing the old combo box.
> - Version rows include the group title in their widget id so a version shown both in "最新版本" and a group does not trigger egui duplicate-widget red warnings.
> - UX polish: single-click whole version row / loader card / resource row; larger 16dp card padding; subtle section/group/card transitions using existing MOTION tokens; strong selected state with accent stroke, fill and vector check badge; resource category dots show outer ring + filled inner dot. No reduced-motion setting exists in app/egui 0.37, so motion is intentionally subtle.
> - UX round 2: resource search card now includes an in-page editable 游戏版本 selector (suggestions from current/installed instances and manifest, manual input allowed) so users do not need to leave 资源下载 to pick a version; category dots animate via `widgets::motion_value`; loader drawer auto-expands when a loader is selected by whole-card click, with 40px/FONT_BODY version rows and stronger selected state. Added `SPACE_32`, `widgets::version_combo` and `widgets::state_dot`.
> - UX round 3: loader drawer opens immediately with animated skeleton/loading dots before API data arrives and is capped/scrollable (`LOADER_DRAWER_MAX_H = 280`) so all versions can be browsed. Start button moved into `widgets::sticky_action_bar` with bottom safety gap so it is not clipped. Resource version selector now prefers installed instances (showing `mc_version（Loader）`) and uses selected instance's version+loader for search instead of merging version text into the query. Top tab underline/category/drawer/loading states use MOTION tokens with repaint. Added `loading_dots`, `skeleton_row`, `sticky_action_bar`, `loader_badge`.

## 1. Information architecture (final, post-redesign)

Single page, two columns. A fixed **left secondary rail** (`RAIL_W = 160px`, `download.rs`)
and a right content area; explicit `SPACE_12` gutter, `item_spacing = 0` on the parent so the
rail never gets squeezed (see `show()` in `download.rs`). Rail is a scrollable
`widgets::pane`; the right side switches entirely by `App::download_section` /
`App::install_step` (enums at `app.rs:119`/`:128`).

```
下载  [top-right: 刷新列表 | 打开模组目录]        <- FONT_TITLE + caption (FONT_CAPTION)
┌─ rail 160px ─┐   ┌─ right content (remaining width) ──────────────────────┐
│ 安装          │   │ Install → VersionList  |  Install → ComponentConfig    │
│ 原版游戏与组件 │   │ Resources(kind) → list  |  Resources(kind) → detail    │
│ ──────────── │   └────────────────────────────────────────────────────────┘
│ 社区资源       │
│   模组        │   five kinds: Mod / Modpack / DataPack / ResourcePack / Shader
│   整合包       │   (= ResourceKind::ALL, labels in bcl-core/resources.rs:29)
│   数据包       │
│   资源包       │
│   光影        │
└──────────────┘
```

- Rail "安装" is a 56px two-line item (title `FONT_BODY`, subtitle `FONT_CAPTION`,
  `rail_button`); selected = `p.primary_bg` + `p.primary` text. The five resource kinds
  are 30px `widgets::tab_button` rows (`rail_item`). Group heading uses `FONT_CAPTION` strong.
- Proportions: rail is a hard 160px; right side takes `ui.available_width()` after the
  `SPACE_12` gap. Keep rail fixed, never let it flex below 160px.
- Rail selection calls `App::set_download_section` (syncs `resource_kind`, clears stale
  resource search state in `app.rs`). Top-right actions are contextual: refresh only in
  version list, "打开模组目录" only in Resources.

## 2. Install wizard — two states, one commit

`InstallStep::VersionList` → (click 安装 / 配置组件) → `InstallStep::ComponentConfig` →
(开始安装) → back to `VersionList`. **Selection never installs; only the single sticky
"开始安装" button does.**

**State A — version list (`version_list()`):**
- Filter card: search input + `VersionFilter` tabs (Release / Snapshot / Old / All);
  loading spinner or `widgets::empty_state` + "加载版本列表" when manifest absent.
- "最新版本" card: latest release + (if different) snapshot card; each shows badge,
  version id (`FONT_SECTION`), installed/recommended label, 安装 button.
- Grouped scroll list: `group_by_major` (1.21 / 1.20 / … / "1.5 及更早"), newest group first;
  rows show version id, type chip (`version_badge`), release date, and 安装 / 配置组件
  button on the right. Already-installed versions can be reconfigured with a new loader/name.
- Clicking any install entry calls `App::begin_install_selection(id)` (`app.rs:1125`),
  which seeds `flow_name`, resets loader state, and advances to ComponentConfig only.

**State B — component config (`component_config()`):**
- Header: ghost "返回版本列表" (sets `install_step = VersionList` only), target version and
  optional base-instance captions.
- Scroll body, two cards:
  1. **实例名称** — editable `flow_name` input; `App::validate_flow_name()` (`app.rs:1237`)
     on change checks empty / illegal chars / duplicate instance / existing version dir;
     inline error in `p.danger`, else hint that rename is possible on the instance page.
  2. **模组加载器** — 132×72 `component_card` tiles for 原版 / Fabric / Quilt / Forge /
     NeoForge (`LoaderKind::INSTALLABLE`), with one-line descriptions. Selecting a loader
     calls `App::set_flow_loader` (`app.rs:1141`), which auto-updates an untouched name and
     triggers `prefetch_flow_loader_versions()` (`app.rs:1187`) — loader versions are
     prefetched into `flow_loader_versions`, not a second wizard step.
- Below the loader tiles: a `<Loader> 版本` combo populated from prefetched versions
  (spinner + "正在获取可用版本…" while loading); compatibility hints:
  installer-needed warning for Forge/NeoForge (`p.warning`) and a `p.danger` conflict line
  when `flow_base_instance` already has a different loader.
- **Sticky bottom bar** (outside the scroll area, after `widgets::separator`): status text
  (就绪/待填写) + one `primary_button_large` "开始安装", enabled iff
  `flow_name_error.is_none() && (loader.is_none() || pick.is_some())`.
  Click calls `App::start_flow_install()` (`app.rs:1262`): validates, enqueues exactly one
  task, then resets to `VersionList` (PCL-style queue-and-return).

## 3. Community resources — list, row anatomy, detail subpage

`Resources(kind)` renders one shared `resources_panel()` for all five kinds; the rail and
the in-panel category tabs stay in sync (`set_download_section(Resources(kind))`).
Search card: category tabs, resource-name input (Enter or 搜索 button → `search_resources()`),
spinner, empty states (no query / no results), a `CURSEFORGE_API_KEY` hint when absent, and
either a "未选择实例" warning or the computed install-target path.

**Result row (`resource_row()`, ~68px tall, `SPACE_4` separators):**
- Left: **52px icon tile** (`ICON = 52`) via `resource_icon()`: cached texture from
  `App::resource_icon(hit.icon_url)` when available; otherwise a themed squircle
  (`SQUIRCLE_SMALL`) with the kind letter from `ResourceKind::icon_hint()` — M/P/D/R/S —
  and colors from `icon_fallback_colors()` (`p.primary_soft` bg, per-kind accent fg).
- Middle: title (truncate 36, `FONT_BODY` strong), description (truncate 72,
  `FONT_CAPTION` dim), up to 3 category chips (`SPACE_4` gaps).
- Right metadata/actions columns: source label (`info_color`), compact downloads
  (`format_count`, e.g. 1.2 万 / 1.2 亿), 详情 (Modrinth only) and 安装 (Mod + Modrinth
  only; others show "仅 Mod 支持一键安装" caption). No date column until core exposes it.
- Rows are read-only until an action is chosen; actions are deferred out of the clone loop
  (`to_detail` / `to_install`) to avoid holding an `App` borrow.

**Detail as subpage (`resource_detail_page()`):**
- While `app.resource_detail = Some((id, title))`, render **only** the detail in the right
  column (`page_scroll`); the search card and result list are not drawn.
- "← 返回列表" clears `resource_detail` only — query, results, kind and list scroll offset
  are preserved (`app.resource_scroll_offset` + stable `ScrollArea::id_salt`).
- Detail content: title card with project ID, "复制标题+ID" (`copy_to_clipboard` + hint),
  separator, then up to 20 version-file cards (name/version, truncated filenames, required
  dependencies in `p.warning`, publish date) with an empty/loading state.

## 4. Borrowed from PCL vs. kept BCL

**Borrowed (IA / flow patterns only):**
- Left secondary rail with 安装 alongside five resource subpages (PCL `PageDownload/Resource/*`).
- Version filter chips (正式/快照/预发布/远古), latest-version cards, major-version grouping.
- Selection → component configuration as a distinct step; prefetch loader versions;
  compatibility/installer warnings; a single commit action that enqueues then returns to step 1.
- Project → version-files detail model (files, required deps, copy title+ID), and five
  resource kinds mapping to per-instance install dirs (`ResourceKind::install_subdir`).
- CurseForge via `CURSEFORGE_API_KEY` (same env-var convention as PCL open-source).

**Stays BCL (visual/runtime identity):**
- Rust/egui widgets (`widgets::{pane,card,card_titled,chip,ghost_button,solid_button,
  primary_button,primary_button_large,tab_button,row,separator,empty_state*}`), no XAML,
  no WPF triggers, no PCL HSL/15-theme/unlock logic, no Windows-only APIs.
- Colors: runtime Material You `Palette` (primary/primary_bg/primary_light/primary_soft,
  success/warning/danger, text/text_dim/text_faint, card/card_hover) — never hardcode hex.
- Typography: `theme.rs` scale `FONT_TITLE=22`, `FONT_SECTION=16`, `FONT_BODY=14`,
  `FONT_CAPTION=12` (`FONT_DISPLAY=28` is brand-only); no Lora/Raleway/CSS imports.
- Spacing: `SPACE_4/8/12/16/24` + `PAGE_GAP/GAP_MD/GAP_SM`; radii `SQUIRCLE_CARD=20`,
  `SQUIRCLE_ITEM=14`, `SQUIRCLE_BUTTON=13`, `SQUIRCLE_SMALL=9`; motion `MOTION_FAST/BASE`.
  The 160px rail, 30px rail rows, 56px install item, 132×72 loader tiles and 52px icon tile
  are the page's fixed geometry; keep them token-styled, do not introduce new font sizes.

## 5. Future-agent guardrails

- Do not merge the two install states back into flat tabs or auto-install on version click.
- Do not render a second install button; only the sticky bar commits, and it must mirror
  `App` validation (`flow_name_error` + loader pick).
- Keep list state in `App`; do not reset query/results/scroll when opening or closing detail.
- Icon failures must fall back to the letter tile; no emoji icons, no external icon fonts.
- Reference paths: render `crates/bcl-ui/src/pages/download.rs`; flow state/enums
  `crates/bcl-ui/src/app.rs`; tokens `crates/bcl-ui/src/theme.rs`; resource kinds/labels
  `crates/bcl-core/src/resources.rs`. Screenshots (owned by lead): `docs/screenshots/`.
