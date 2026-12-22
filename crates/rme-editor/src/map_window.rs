//! Map window behaviour (`map_window.cpp`): the canvas frame with
//! its two scrollbars and the mode gem in the bottom-right corner,
//! plus the per-view previous-centre tracking and the replace-items
//! dialog owned by each view. The canvas itself (rendering and
//! editing) is `map_display`; this module is the scrollbar/view
//! arithmetic the GUI drives.
//!
//! Scrollbar positions are unscaled map pixels (32 px tiles),
//! independent of the canvas zoom divisor: `GetViewStart` is the
//! thumb positions, and `MapCanvas::ScreenToMap` folds the zoom in
//! when converting a screen point. The `SetScrollbar` argument
//! quirks of the original (thumb/page sizes from integer division,
//! the vertical page size reading the canvas *width*) are kept in
//! the state so the port does not silently "fix" them; the GUI
//! paints its own thumb from the visible fraction.

use rme_core::Position;

use crate::common::{MAP_GROUND_LAYER, TILE_SIZE};

/// `OnScrollLineDown`/`OnScrollLineUp` step, in map pixels.
pub const SCROLL_LINE_PX: i32 = 96;
/// `OnScrollPageDown`/`OnScrollPageUp` step: `5 * 96` map pixels,
/// regardless of the scrollbar's page size.
pub const SCROLL_PAGE_PX: i32 = 5 * SCROLL_LINE_PX;

/// One `wxScrollBar`'s state as last set through `SetScrollbar`:
/// thumb position, thumb size, range and page size, all in map
/// pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScrollbarState {
    pub position: i32,
    pub thumb_size: i32,
    pub range: i32,
    pub page_size: i32,
}

impl ScrollbarState {
    /// `wxScrollBar::SetScrollbar`: the position is clamped so the
    /// thumb stays inside the range.
    pub fn set_scrollbar(&mut self, position: i32, thumb_size: i32, range: i32, page_size: i32) {
        self.thumb_size = thumb_size;
        self.range = range;
        self.page_size = page_size;
        self.set_thumb_position(position);
    }

    /// `wxScrollBar::SetThumbPosition`: clamped to
    /// `0..=range - thumb_size` (never below 0).
    pub fn set_thumb_position(&mut self, position: i32) {
        let max = (self.range - self.thumb_size).max(0);
        self.position = position.clamp(0, max);
    }
}

/// Which scrollbar a scroll event came from
/// (`wxScrollEvent::GetOrientation`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollOrientation {
    Horizontal,
    Vertical,
}

/// The scroll step a line/page event applies (`OnScrollLine*` /
/// `OnScrollPage*`): `(dx, dy)` map pixels for `ScrollRelative`.
pub fn scroll_event_delta(orientation: ScrollOrientation, line: bool, down: bool) -> (i32, i32) {
    let step = if line { SCROLL_LINE_PX } else { SCROLL_PAGE_PX };
    let step = if down { step } else { -step };
    match orientation {
        ScrollOrientation::Horizontal => (step, 0),
        ScrollOrientation::Vertical => (0, step),
    }
}

/// The outcome of an accepted `SetScreenCenterPosition`: where the
/// thumbs landed, the floor to switch to, and whether the position
/// indicator shows (with its `Refresh()`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetCenterOutcome {
    pub view_start: (i32, i32),
    pub floor: i32,
    pub show_indicator: bool,
}

/// Per-view `MapWindow` state: both scrollbars, the previous
/// screen centre (`previous_position`, invalid until the first
/// jump records one) and the owned replace-items dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapWindowState {
    pub h_scroll: ScrollbarState,
    pub v_scroll: ScrollbarState,
    /// The scrollbars exist. The constructor creates the canvas
    /// first and wx can deliver size events before the scrollbars
    /// are created, so `UpdateScrollbars` guards on them.
    pub scrollbars_created: bool,
    pub previous_position: Position,
    /// `replaceItemsDialog` while it exists, with its
    /// `selectionOnly` flag; shown/hidden by `UpdateDialogs`.
    pub replace_dialog: Option<bool>,
    pub replace_dialog_shown: bool,
}

impl Default for MapWindowState {
    fn default() -> Self {
        Self::new()
    }
}

impl MapWindowState {
    pub fn new() -> Self {
        Self {
            h_scroll: ScrollbarState::default(),
            v_scroll: ScrollbarState::default(),
            scrollbars_created: true,
            // `Position()` is (0, 0, 0), which `isValid` rejects,
            // so `GoToPreviousCenterPosition` is a no-op until a
            // jump records a centre.
            previous_position: Position::new(0, 0, 0),
            replace_dialog: None,
            replace_dialog_shown: false,
        }
    }

    /// `ShowReplaceItemsDialog`: a second call while the dialog
    /// exists does nothing — the original `selectionOnly` stands
    /// and the dialog is not re-shown. Returns whether a dialog
    /// was created (and shown).
    pub fn show_replace_dialog(&mut self, selection_only: bool) -> bool {
        if self.replace_dialog.is_some() {
            return false;
        }
        self.replace_dialog = Some(selection_only);
        self.replace_dialog_shown = true;
        true
    }

    /// `CloseReplaceItemsDialog`: asks the dialog to close; the
    /// close event (`OnReplaceItemsDialogClose`) destroys it.
    /// Returns whether a dialog was there to close.
    pub fn close_replace_dialog(&mut self) -> bool {
        if self.replace_dialog.is_none() {
            return false;
        }
        self.on_replace_dialog_close();
        true
    }

    /// `OnReplaceItemsDialogClose`: disconnect, destroy, forget.
    pub fn on_replace_dialog_close(&mut self) {
        self.replace_dialog = None;
        self.replace_dialog_shown = false;
    }

    /// `UpdateDialogs(show)`: the replace dialog follows the
    /// visibility of views on the same editor
    /// (`MapTab::VisibilityCheck`).
    pub fn update_dialogs(&mut self, show: bool) {
        if self.replace_dialog.is_some() {
            self.replace_dialog_shown = show;
        }
    }

    /// `SetSize(x, y, center)`: size the scrollbars to a map of
    /// `x` by `y` map pixels against the canvas size. With
    /// `center` the thumbs centre the map; otherwise they keep
    /// their positions. Thumb and page sizes are the original's
    /// integer divisions (usually 0 for a real map), and the
    /// vertical page size divides the canvas *width* by `y` — an
    /// original bug, preserved. A zero dimension is a no-op.
    pub fn set_size(&mut self, x: i32, y: i32, center: bool, canvas: (i32, i32)) {
        if x == 0 || y == 0 {
            return;
        }
        let (window_x, window_y) = canvas;
        self.h_scroll.set_scrollbar(
            if center {
                (x - window_x) / 2
            } else {
                self.h_scroll.position
            },
            window_x / x,
            x,
            window_x / x,
        );
        self.v_scroll.set_scrollbar(
            if center {
                (y - window_y) / 2
            } else {
                self.v_scroll.position
            },
            window_y / y,
            y,
            window_x / y,
        );
    }

    /// `FitToMap`: centre the view on the whole map. Called when
    /// a tab is created and after a map loads or resizes.
    pub fn fit_to_map(&mut self, map_width: i32, map_height: i32, canvas: (i32, i32)) {
        self.set_size(map_width * TILE_SIZE, map_height * TILE_SIZE, true, canvas);
    }

    /// `UpdateScrollbars(nx, ny)` from `OnSize`: the ranges stand,
    /// thumb sizes become `window / range` and the page size 96.
    /// A size event before the scrollbars exist is dropped.
    pub fn update_scrollbars(&mut self, nx: i32, ny: i32) {
        if !self.scrollbars_created {
            return;
        }
        let h_range = self.h_scroll.range.max(1);
        let v_range = self.v_scroll.range.max(1);
        let h_position = self.h_scroll.position;
        let v_position = self.v_scroll.position;
        self.h_scroll
            .set_scrollbar(h_position, nx / h_range, h_range, SCROLL_LINE_PX);
        self.v_scroll
            .set_scrollbar(v_position, ny / v_range, v_range, SCROLL_LINE_PX);
    }

    /// `GetViewStart`: the thumb positions, in map pixels.
    pub fn view_start(&self) -> (i32, i32) {
        (self.h_scroll.position, self.v_scroll.position)
    }

    /// `Scroll(x, y, center)`: move the thumbs to an absolute map
    /// pixel position, first backing off half the (zoom-scaled)
    /// canvas when centring. The caller updates the minimap
    /// (`g_gui.UpdateMinimap()`).
    pub fn scroll(&mut self, x: i32, y: i32, center: bool, canvas: (i32, i32), zoom: f64) {
        let (mut x, mut y) = (x, y);
        if center {
            x -= (f64::from(canvas.0) * zoom / 2.0) as i32;
            y -= (f64::from(canvas.1) * zoom / 2.0) as i32;
        }
        self.h_scroll.set_thumb_position(x);
        self.v_scroll.set_thumb_position(y);
    }

    /// `ScrollRelative(x, y)`: move the thumbs by a delta; the
    /// caller updates the minimap.
    pub fn scroll_relative(&mut self, x: i32, y: i32) {
        self.h_scroll.set_thumb_position(self.h_scroll.position + x);
        self.v_scroll.set_thumb_position(self.v_scroll.position + y);
    }

    /// `GetScreenCenterPosition`: the tile at the canvas centre,
    /// through `MapCanvas::GetScreenCenter`/`ScreenToMap` — the
    /// view size is already content-scaled (`GetViewSize`) and
    /// `ScreenToMap` scales the halved point again, so at a
    /// content scale other than 1 the centre tile lands
    /// south-east of the true centre (the original's
    /// scale-squared centre). `canvas` is the logical canvas
    /// size, `zoom` the divisor.
    pub fn screen_center_position(
        &self,
        canvas: (i32, i32),
        zoom: f64,
        content_scale: f64,
        floor: i32,
    ) -> Position {
        let (start_x, start_y) = self.view_start();
        let view = view_size(canvas, content_scale);
        let screen_x = (f64::from(view.0 / 2) * content_scale) as i32;
        let screen_y = (f64::from(view.1 / 2) * content_scale) as i32;
        let mut map_x = (f64::from(start_x) + f64::from(screen_x) * zoom) as i32 / TILE_SIZE;
        let mut map_y = (f64::from(start_y) + f64::from(screen_y) * zoom) as i32 / TILE_SIZE;
        if floor <= MAP_GROUND_LAYER {
            map_x += MAP_GROUND_LAYER - floor;
            map_y += MAP_GROUND_LAYER - floor;
        }
        Position::new(map_x, map_y, floor)
    }

    /// `SetScreenCenterPosition(position, showIndicator)`: centre
    /// on a tile, compensating the floor offset above ground,
    /// remember the centre left behind (only when it differs from
    /// the recorded previous one, so repeated jumps to the same
    /// place keep the older return point) and switch floor. An
    /// invalid position is ignored entirely.
    pub fn set_screen_center_position(
        &mut self,
        position: Position,
        canvas: (i32, i32),
        zoom: f64,
        content_scale: f64,
        floor: i32,
        show_indicator: bool,
    ) -> Option<SetCenterOutcome> {
        if !position.is_valid() {
            return None;
        }
        let mut x = position.x * TILE_SIZE;
        let mut y = position.y * TILE_SIZE;
        if position.z < MAP_GROUND_LAYER + 1 {
            // Compensate for floor offset above ground.
            x -= (MAP_GROUND_LAYER - position.z) * TILE_SIZE;
            y -= (MAP_GROUND_LAYER - position.z) * TILE_SIZE;
        }
        let center = self.screen_center_position(canvas, zoom, content_scale, floor);
        if self.previous_position != center {
            self.previous_position = center;
        }
        self.scroll(x, y, true, canvas, zoom);
        Some(SetCenterOutcome {
            view_start: self.view_start(),
            floor: position.z,
            show_indicator,
        })
    }

    /// `GoToPreviousCenterPosition`: jump back with the indicator;
    /// the jump records the position left behind, so repeated
    /// presses toggle. Before any jump the recorded position is
    /// invalid and this does nothing.
    pub fn go_to_previous_center_position(
        &mut self,
        canvas: (i32, i32),
        zoom: f64,
        content_scale: f64,
        floor: i32,
    ) -> Option<SetCenterOutcome> {
        self.set_screen_center_position(
            self.previous_position,
            canvas,
            zoom,
            content_scale,
            floor,
            true,
        )
    }
}

/// `GetViewSize`: the canvas size scaled by the content scale
/// factor, truncating like the original's `int *= double`.
pub fn view_size(canvas: (i32, i32), content_scale_factor: f64) -> (i32, i32) {
    (
        (f64::from(canvas.0) * content_scale_factor) as i32,
        (f64::from(canvas.1) * content_scale_factor) as i32,
    )
}

/// The GUI's tile size in logical points for a divisor zoom at
/// a content scale: the original draws a tile `32 / zoom`
/// physical pixels wide (`MapDrawer` over the GL viewport), so
/// in logical points it is that divided by the content scale.
/// At scale 2 and 100% a tile is 16 points and the canvas shows
/// twice as many tiles as its logical size suggests.
pub fn zoom_px_per_tile(divisor: f64, content_scale: f64) -> f64 {
    f64::from(TILE_SIZE) / (divisor * content_scale)
}

/// The view start (thumb position) that puts `center_tiles` — the
/// GUI's fractional centre in current-floor tile coordinates — at
/// the middle of a canvas of `canvas_px` screen pixels at
/// `zoom_px_per_tile`. Inverse of [`center_tiles_from_view_start`];
/// the floor offset above ground shifts the start north-west, as
/// `SetScreenCenterPosition` compensates it.
pub fn view_start_px(center_tiles: f64, canvas_px: f64, zoom_px_per_tile: f64, floor: i32) -> f64 {
    let shift = if floor <= MAP_GROUND_LAYER {
        f64::from(MAP_GROUND_LAYER - floor)
    } else {
        0.0
    };
    (center_tiles - shift) * f64::from(TILE_SIZE)
        - canvas_px / 2.0 * (f64::from(TILE_SIZE) / zoom_px_per_tile)
}

/// The fractional centre in current-floor tile coordinates for a
/// view start in map pixels; inverse of [`view_start_px`].
pub fn center_tiles_from_view_start(
    view_start: f64,
    canvas_px: f64,
    zoom_px_per_tile: f64,
    floor: i32,
) -> f64 {
    let shift = if floor <= MAP_GROUND_LAYER {
        f64::from(MAP_GROUND_LAYER - floor)
    } else {
        0.0
    };
    (view_start + canvas_px / 2.0 * (f64::from(TILE_SIZE) / zoom_px_per_tile))
        / f64::from(TILE_SIZE)
        + shift
}

/// The visible span of one axis in map pixels: the canvas size
/// scaled by the zoom divisor (`32 / zoom_px_per_tile`).
pub fn visible_span_px(canvas_px: f64, zoom_px_per_tile: f64) -> f64 {
    canvas_px * f64::from(TILE_SIZE) / zoom_px_per_tile
}

/// The integer view start (scrollbar thumbs, map pixels) the GUI's
/// fractional centre corresponds to. The original's thumbs are
/// integers, so every scroll/zoom operation truncates through
/// this; the fractional centre is then read back from the integer
/// start, losing the sub-map-pixel remainder exactly as the
/// original's thumb state does.
pub fn view_start_int(
    center: (f64, f64),
    canvas: (f64, f64),
    zoom_px_per_tile: f64,
    floor: i32,
) -> (i32, i32) {
    (
        view_start_px(center.0, canvas.0, zoom_px_per_tile, floor) as i32,
        view_start_px(center.1, canvas.1, zoom_px_per_tile, floor) as i32,
    )
}

/// The largest thumb position a scrollbar of `range_px` map
/// pixels allows against a `canvas_px` canvas: wx clamps
/// `SetThumbPosition` to `range - thumb_size`, and the thumb
/// size `SetSize`/`UpdateScrollbars` last set is the integer
/// division `canvas / range` (0 for any map wider than the
/// canvas, a few pixels for a tiny one). A non-positive range
/// (no map sized yet) pins the thumb at 0, as wx does.
pub fn thumb_position_max(range_px: i32, canvas_px: i32) -> i32 {
    if range_px <= 0 {
        return 0;
    }
    (range_px - canvas_px / range_px).max(0)
}

/// Clamp an integer view start (both thumbs) to the scrollbar
/// ranges of a map of `map_px` map pixels, as every
/// `SetThumbPosition` in the original does. `None` is no map:
/// the GUI keeps its fractional centre unclamped then (the
/// building preview's own view is likewise unclamped and
/// passes `None`).
pub fn clamp_view_start(
    start: (i32, i32),
    map_px: Option<(i32, i32)>,
    canvas: (f64, f64),
) -> (i32, i32) {
    let Some(map_px) = map_px else {
        return start;
    };
    (
        start
            .0
            .clamp(0, thumb_position_max(map_px.0, canvas.0 as i32)),
        start
            .1
            .clamp(0, thumb_position_max(map_px.1, canvas.1 as i32)),
    )
}

/// The fractional centre after re-clamping the thumbs to the
/// map range (`UpdateScrollbars` on a canvas resize re-sets
/// the scrollbar with the standing thumb position, which wx
/// clamps into the range with the new thumb size).
pub fn clamp_center(
    center: (f64, f64),
    canvas: (f64, f64),
    zoom_px_per_tile: f64,
    floor: i32,
    map_px: Option<(i32, i32)>,
) -> (f64, f64) {
    if map_px.is_none() {
        return center;
    }
    let start = view_start_int(center, canvas, zoom_px_per_tile, floor);
    center_from_view_start_int(
        clamp_view_start(start, map_px, canvas),
        canvas,
        zoom_px_per_tile,
        floor,
    )
}

/// The fractional centre `Scroll(position * TileSize, true)`
/// lands on: the thumbs go to `position * 32` backed off by
/// half the zoom-scaled canvas (truncated), clamped to the
/// scrollbar range, and the centre is read back on the
/// position's floor — so near a map edge the position is not
/// centred, exactly as in the original. With
/// `compensate_floor` this is `SetScreenCenterPosition`
/// (the floor offset above ground is subtracted first, so
/// the position reads back centred when unclamped); without
/// it, the numeric-hotkey `Scroll` (no compensation, so the
/// centre lands south-east of the position above ground).
/// `canvas` is logical points: `Scroll` backs off half the
/// logical canvas times the divisor (no content scale), while
/// the centre reads back through the scaled tile size, so at
/// scale 2 the position lands north-west of centre.
pub fn center_on_position(
    position: Position,
    canvas: (f64, f64),
    divisor: f64,
    content_scale: f64,
    map_px: Option<(i32, i32)>,
    compensate_floor: bool,
) -> (f64, f64) {
    let shift = if compensate_floor && position.z < MAP_GROUND_LAYER + 1 {
        (MAP_GROUND_LAYER - position.z) * TILE_SIZE
    } else {
        0
    };
    let start = (
        position.x * TILE_SIZE - shift - (canvas.0 as i32 as f64 * divisor / 2.0) as i32,
        position.y * TILE_SIZE - shift - (canvas.1 as i32 as f64 * divisor / 2.0) as i32,
    );
    center_from_view_start_int(
        clamp_view_start(start, map_px, canvas),
        canvas,
        zoom_px_per_tile(divisor, content_scale),
        position.z,
    )
}

/// The fractional centre `FitToMap` lands on: `SetSize` centres
/// the thumbs at `(range - canvas) / 2` map pixels (canvas
/// pixels, not zoom-scaled — at a divisor other than 1 the
/// map centre is not the screen centre), clamped into the
/// range for a map smaller than the canvas, read back at the
/// standing floor and zoom.
pub fn fit_center(
    map_tiles: (i32, i32),
    canvas: (f64, f64),
    divisor: f64,
    content_scale: f64,
    floor: i32,
) -> (f64, f64) {
    let range = (map_tiles.0 * TILE_SIZE, map_tiles.1 * TILE_SIZE);
    let start = clamp_view_start(
        (
            (range.0 - canvas.0 as i32) / 2,
            (range.1 - canvas.1 as i32) / 2,
        ),
        Some(range),
        canvas,
    );
    center_from_view_start_int(
        start,
        canvas,
        zoom_px_per_tile(divisor, content_scale),
        floor,
    )
}

/// The fractional centre for an integer view start, both axes.
pub fn center_from_view_start_int(
    start: (i32, i32),
    canvas: (f64, f64),
    zoom_px_per_tile: f64,
    floor: i32,
) -> (f64, f64) {
    (
        center_tiles_from_view_start(f64::from(start.0), canvas.0, zoom_px_per_tile, floor),
        center_tiles_from_view_start(f64::from(start.1), canvas.1, zoom_px_per_tile, floor),
    )
}

/// `ScrollRelative(dx, dy)` on the GUI's fractional centre: the
/// thumbs move by whole map pixels from the truncated start,
/// clamped to the scrollbar range of `map_px` (`None` for the
/// unclamped building-preview view).
pub fn scroll_relative_center(
    center: (f64, f64),
    canvas: (f64, f64),
    zoom_px_per_tile: f64,
    floor: i32,
    delta: (i32, i32),
    map_px: Option<(i32, i32)>,
) -> (f64, f64) {
    let start = view_start_int(center, canvas, zoom_px_per_tile, floor);
    center_from_view_start_int(
        clamp_view_start((start.0 + delta.0, start.1 + delta.1), map_px, canvas),
        canvas,
        zoom_px_per_tile,
        floor,
    )
}

/// `MapCanvas::GetScreenCenter` for the GUI's fractional centre:
/// `ScreenToMap` at half the view size, through the integer
/// thumbs, with the south-east floor shift above ground.
pub fn screen_center_tile(
    center: (f64, f64),
    canvas: (f64, f64),
    divisor: f64,
    content_scale: f64,
    floor: i32,
) -> Position {
    let start = view_start_int(
        center,
        canvas,
        zoom_px_per_tile(divisor, content_scale),
        floor,
    );
    screen_center_tile_from_start(start, canvas, divisor, content_scale, floor)
}

/// [`screen_center_tile`] from a known integer view start, for
/// the moments the original reads the centre with thumbs that
/// no longer match the fractional centre (mid-`SetZoom`, after
/// the zoom changed but before the recentre scroll).
pub fn screen_center_tile_from_start(
    start: (i32, i32),
    canvas: (f64, f64),
    divisor: f64,
    content_scale: f64,
    floor: i32,
) -> Position {
    // `GetScreenCenter`: half the content-scaled view size,
    // then `ScreenToMap` scales that point by the content
    // scale again before applying the divisor.
    let view = view_size((canvas.0 as i32, canvas.1 as i32), content_scale);
    let screen_x = (f64::from(view.0 / 2) * content_scale) as i32;
    let screen_y = (f64::from(view.1 / 2) * content_scale) as i32;
    let mut map_x = (f64::from(start.0) + f64::from(screen_x) * divisor) as i32 / TILE_SIZE;
    let mut map_y = (f64::from(start.1) + f64::from(screen_y) * divisor) as i32 / TILE_SIZE;
    if floor <= MAP_GROUND_LAYER {
        map_x += MAP_GROUND_LAYER - floor;
        map_y += MAP_GROUND_LAYER - floor;
    }
    Position::new(map_x, map_y, floor)
}

/// The outcome of `MapCanvas::SetZoom`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetZoomOutcome {
    /// The clamped divisor zoom now in effect.
    pub divisor: f64,
    /// The fractional centre after the recentre (unchanged when
    /// the clamped value equals the current zoom, or when the
    /// centre tile is invalid and `SetScreenCenterPosition`
    /// refuses it — the zoom still changes then).
    pub center: (f64, f64),
    /// The previous centre after the recentre's
    /// `SetScreenCenterPosition` bookkeeping.
    pub previous: Option<Position>,
    /// Whether the clamped value differed from the current zoom
    /// (the original recentres, updates the status fields and
    /// refreshes only then).
    pub changed: bool,
}

/// `MapCanvas::SetZoom(value)`: clamp to 0.125..=25 first, and
/// only when that differs from the current divisor, capture the
/// centre *tile* at the old zoom, switch zoom, and
/// `CenterViewOnPosition` it — which records as the previous
/// centre the tile found at the canvas centre under the *new*
/// zoom with the old thumbs (when it differs from the recorded
/// previous), then scrolls so the captured tile sits at
/// `tile * 32 - int(canvas * new_zoom / 2)` map pixels. The
/// centre therefore snaps to a whole tile on every menu zoom.
/// No position indicator (`showIndicator` defaults false here).
///
/// The divisor is the authoritative `f64` state (the
/// original's `double zoom`), so the changed check compares
/// exact, as `zoom != value` does. `canvas` is logical points;
/// the recentre backs off half the logical canvas times the
/// new divisor (`Scroll`), while the centre tile and the
/// read-back go through the content scale.
#[allow(clippy::too_many_arguments)]
pub fn set_zoom(
    center: (f64, f64),
    canvas: (f64, f64),
    old_divisor: f64,
    value: f64,
    content_scale: f64,
    floor: i32,
    previous: Option<Position>,
    map_px: Option<(i32, i32)>,
) -> SetZoomOutcome {
    let divisor = value.clamp(0.125, 25.0);
    if divisor == old_divisor {
        return SetZoomOutcome {
            divisor: old_divisor,
            center,
            previous,
            changed: false,
        };
    }
    let old_zoom_px = zoom_px_per_tile(old_divisor, content_scale);
    let target = screen_center_tile(center, canvas, old_divisor, content_scale, floor);
    if !target.is_valid() {
        return SetZoomOutcome {
            divisor,
            center,
            previous,
            changed: true,
        };
    }
    let new_zoom_px = zoom_px_per_tile(divisor, content_scale);
    // `SetScreenCenterPosition`: the previous centre is the
    // centre tile under the new zoom before scrolling.
    let old_start = view_start_int(center, canvas, old_zoom_px, floor);
    let left_behind =
        screen_center_tile_from_start(old_start, canvas, divisor, content_scale, floor);
    let previous = if previous != Some(left_behind) {
        Some(left_behind)
    } else {
        previous
    };
    let shift = if target.z < MAP_GROUND_LAYER + 1 {
        (MAP_GROUND_LAYER - target.z) * TILE_SIZE
    } else {
        0
    };
    let start = (
        target.x * TILE_SIZE - shift - (canvas.0 as i32 as f64 * divisor / 2.0) as i32,
        target.y * TILE_SIZE - shift - (canvas.1 as i32 as f64 * divisor / 2.0) as i32,
    );
    SetZoomOutcome {
        divisor,
        center: center_from_view_start_int(
            clamp_view_start(start, map_px, canvas),
            canvas,
            new_zoom_px,
            floor,
        ),
        previous,
        changed: true,
    }
}

/// The scroll one axis of a cursor-anchored zoom applies
/// (`OnWheel` / numpad `*`/`/`): `ScrollRelative` by
/// `-int(screensize * diff * (max(cursor, 1) / screensize))`
/// map pixels, where `screensize` is the content-scaled view
/// size (`GetViewSize` over the logical canvas), `diff` the
/// divisor change after clamping and `cursor` is `cursor_x` —
/// the last mouse-move position in logical points, not the
/// wheel event's. The wheel path multiplies the truncated
/// value by the content scale factor afterwards
/// (`multiply_by_scale`); the numpad path does not, so at
/// scale 2 a numpad zoom anchors half as far as a wheel zoom.
pub fn zoom_scroll_delta(
    screensize: i32,
    diff: f64,
    cursor: i32,
    content_scale: f64,
    multiply_by_scale: bool,
) -> i32 {
    let screensize = (f64::from(screensize) * content_scale) as i32;
    if screensize == 0 {
        return 0;
    }
    let scroll =
        (f64::from(screensize) * diff * (f64::from(cursor.max(1)) / f64::from(screensize))) as i32;
    let scroll = if multiply_by_scale {
        (f64::from(scroll) * content_scale) as i32
    } else {
        scroll
    };
    -scroll
}

/// Camera-button click release (`OnMouseCameraRelease` within
/// 3 px): `ScrollRelative(int(zoom * (2 * cursor_x -
/// screensize_x)), ...)` — twice the offset that would centre
/// the cursor, read from the last mouse-move position. The
/// screensize is the content-scaled view size while the cursor
/// is logical, so at scale 2 the click scrolls far west/north
/// of the cursor (the original's mixed units).
pub fn camera_click_scroll_delta(
    divisor: f64,
    cursor: i32,
    screensize: i32,
    content_scale: f64,
) -> i32 {
    let screensize = (f64::from(screensize) * content_scale) as i32;
    (divisor * f64::from(2 * cursor - screensize)) as i32
}

/// Ctrl+camera-button press (`OnMouseCameraClick` with Ctrl):
/// scroll by `int(-screensize * (1 - zoom) * (max(cursor, 1) /
/// screensize))` map pixels (screensize content-scaled, cursor
/// logical), after which the zoom is set to
/// 1.0 directly (no `SetZoom`, so no recentre or previous
/// centre bookkeeping).
pub fn camera_zoom_normal_scroll_delta(
    divisor: f64,
    cursor: i32,
    screensize: i32,
    content_scale: f64,
) -> i32 {
    let screensize = (f64::from(screensize) * content_scale) as i32;
    if screensize == 0 {
        return 0;
    }
    (-f64::from(screensize) * (1.0 - divisor) * (f64::from(cursor.max(1)) / f64::from(screensize)))
        as i32
}

/// One camera-pan mouse move (`OnMouseMove` while
/// `screendragging`): `ScrollRelative(int(SCROLL_SPEED * zoom *
/// (event - cursor)), ...)` map pixels — truncated per move
/// event, so slow pans at a fine zoom lose the remainder of
/// every event. `speed` is the float setting (negative is the
/// inversed-scroll option).
pub fn pan_scroll_delta(speed: f32, divisor: f64, delta_px: i32) -> i32 {
    (f64::from(speed) * divisor * f64::from(delta_px)) as i32
}

/// One arrow-key scroll axis (`OnKeyDown` arrows):
/// `Scroll(start, int(start - TileSize * tiles * zoom))` and
/// its mirror — the absolute thumb position is truncated, not
/// the delta, so the sign of `start` decides the rounding.
pub fn arrow_scroll_start(start: i32, tiles: f64, divisor: f64, sign: i32) -> i32 {
    (f64::from(start) + f64::from(sign) * f64::from(TILE_SIZE) * tiles * divisor) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_size_centres_and_keeps_original_divisions() {
        let mut window = MapWindowState::new();
        // A 1024x1024 map in an 800x600 canvas at creation.
        window.fit_to_map(1024, 1024, (800, 600));
        assert_eq!(window.h_scroll.range, 1024 * 32);
        assert_eq!(window.v_scroll.range, 1024 * 32);
        assert_eq!(window.h_scroll.position, (1024 * 32 - 800) / 2);
        assert_eq!(window.v_scroll.position, (1024 * 32 - 600) / 2);
        // Thumb/page sizes are window/map integer divisions: 0.
        assert_eq!(window.h_scroll.thumb_size, 0);
        assert_eq!(window.h_scroll.page_size, 0);
        assert_eq!(window.v_scroll.thumb_size, 0);
        // The vertical page size divides the canvas width by y.
        window.set_size(100, 400, false, (800, 600));
        assert_eq!(window.h_scroll.thumb_size, 8);
        assert_eq!(window.h_scroll.page_size, 8);
        assert_eq!(window.v_scroll.thumb_size, 1);
        assert_eq!(window.v_scroll.page_size, 2);
        // Without centring the thumbs keep their positions
        // (clamped into the new ranges).
        assert_eq!(window.h_scroll.position, 100 - 8);
        assert_eq!(window.v_scroll.position, 400 - 1);
        // A zero dimension changes nothing.
        let before = window;
        window.set_size(0, 400, true, (800, 600));
        window.set_size(100, 0, true, (800, 600));
        assert_eq!(window, before);
    }

    #[test]
    fn update_scrollbars_keeps_range_and_sets_page_96() {
        let mut window = MapWindowState::new();
        window.fit_to_map(1024, 512, (800, 600));
        let start = window.view_start();
        window.update_scrollbars(1000, 700);
        assert_eq!(window.view_start(), start);
        assert_eq!(window.h_scroll.range, 1024 * 32);
        assert_eq!(window.h_scroll.thumb_size, 0);
        assert_eq!(window.h_scroll.page_size, 96);
        assert_eq!(window.v_scroll.page_size, 96);
        // Before the scrollbars exist the size event is dropped.
        window.scrollbars_created = false;
        let before = window;
        window.update_scrollbars(10, 10);
        assert_eq!(window, before);
        // A fresh window has range 0; UpdateScrollbars floors it
        // at 1 instead of dividing by zero.
        let mut fresh = MapWindowState::new();
        fresh.update_scrollbars(800, 600);
        assert_eq!(fresh.h_scroll.range, 1);
        assert_eq!(fresh.h_scroll.thumb_size, 800);
        assert_eq!(fresh.h_scroll.position, 0);
    }

    #[test]
    fn scroll_and_relative_clamp_to_the_range() {
        let mut window = MapWindowState::new();
        window.fit_to_map(100, 100, (800, 600));
        window.scroll(1000, 2000, false, (800, 600), 1.0);
        assert_eq!(window.view_start(), (1000, 2000));
        // Centring backs off half the zoom-scaled canvas.
        window.scroll(1000, 2000, true, (800, 600), 2.0);
        assert_eq!(window.view_start(), (1000 - 800, 2000 - 600));
        window.scroll_relative(-10_000, 10_000);
        assert_eq!(window.view_start(), (0, 100 * 32));
        // Line/page event deltas, both orientations.
        assert_eq!(
            scroll_event_delta(ScrollOrientation::Horizontal, true, true),
            (96, 0)
        );
        assert_eq!(
            scroll_event_delta(ScrollOrientation::Vertical, true, false),
            (0, -96)
        );
        assert_eq!(
            scroll_event_delta(ScrollOrientation::Horizontal, false, false),
            (-480, 0)
        );
        assert_eq!(
            scroll_event_delta(ScrollOrientation::Vertical, false, true),
            (0, 480)
        );
    }

    #[test]
    fn screen_centre_round_trips_through_jumps() {
        let mut window = MapWindowState::new();
        window.fit_to_map(1024, 1024, (800, 600));
        // FitToMap centres the map: centre tile (512, 512) on the
        // ground floor.
        assert_eq!(
            window.screen_center_position((800, 600), 1.0, 1.0, 7),
            Position::new(512, 512, 7)
        );
        // No jump yet: previous is the invalid origin.
        assert_eq!(
            window.go_to_previous_center_position((800, 600), 1.0, 1.0, 7),
            None
        );
        // Jump above ground: the floor offset is compensated, so
        // the centre reads back as the target tile on floor 5.
        let outcome = window
            .set_screen_center_position(Position::new(100, 200, 5), (800, 600), 1.0, 1.0, 7, true)
            .expect("valid position");
        assert_eq!(outcome.floor, 5);
        assert!(outcome.show_indicator);
        assert_eq!(window.previous_position, Position::new(512, 512, 7));
        assert_eq!(
            window.screen_center_position((800, 600), 1.0, 1.0, 5),
            Position::new(100, 200, 5)
        );
        // Jumping to the same place again: the centre left behind
        // (100, 200, 5) differs from the recorded previous, so it
        // replaces it — the return point is lost, as in the
        // original's `previous_position != center` check.
        window.set_screen_center_position(
            Position::new(100, 200, 5),
            (800, 600),
            1.0,
            1.0,
            5,
            false,
        );
        assert_eq!(window.previous_position, Position::new(100, 200, 5));
        // Invalid positions are ignored, previous included.
        assert_eq!(
            window.set_screen_center_position(
                Position::new(0, 0, 0),
                (800, 600),
                1.0,
                1.0,
                5,
                true
            ),
            None
        );
        assert_eq!(
            window.set_screen_center_position(
                Position::new(10, 10, 16),
                (800, 600),
                1.0,
                1.0,
                5,
                true
            ),
            None
        );
        assert_eq!(window.previous_position, Position::new(100, 200, 5));
        // Below ground there is no floor compensation.
        window.set_screen_center_position(
            Position::new(300, 300, 10),
            (800, 600),
            1.0,
            1.0,
            5,
            false,
        );
        assert_eq!(
            window.screen_center_position((800, 600), 1.0, 1.0, 10),
            Position::new(300, 300, 10)
        );
        // Zoom divisor scales the centre offset.
        window.set_screen_center_position(
            Position::new(300, 300, 7),
            (800, 600),
            0.5,
            1.0,
            10,
            false,
        );
        assert_eq!(
            window.screen_center_position((800, 600), 0.5, 1.0, 7),
            Position::new(300, 300, 7)
        );
    }

    #[test]
    fn replace_dialog_lifecycle() {
        let mut window = MapWindowState::new();
        assert!(window.show_replace_dialog(false));
        assert_eq!(window.replace_dialog, Some(false));
        assert!(window.replace_dialog_shown);
        // A second show keeps the first dialog and its flag, even
        // while hidden by a tab switch.
        window.update_dialogs(false);
        assert!(!window.replace_dialog_shown);
        assert!(!window.show_replace_dialog(true));
        assert_eq!(window.replace_dialog, Some(false));
        assert!(!window.replace_dialog_shown);
        window.update_dialogs(true);
        assert!(window.replace_dialog_shown);
        // Close destroys; closing again is a no-op, and a fresh
        // dialog can be created with the other flag.
        assert!(window.close_replace_dialog());
        assert_eq!(window.replace_dialog, None);
        assert!(!window.close_replace_dialog());
        assert!(window.show_replace_dialog(true));
        assert_eq!(window.replace_dialog, Some(true));
        // UpdateDialogs without a dialog does nothing.
        window.on_replace_dialog_close();
        window.update_dialogs(true);
        assert!(!window.replace_dialog_shown);
    }

    #[test]
    fn view_size_and_centre_conversions() {
        assert_eq!(view_size((800, 600), 1.0), (800, 600));
        assert_eq!(view_size((801, 601), 1.5), (1201, 901));
        // Centre/start conversions invert each other at any zoom
        // and floor, and agree with the integer model at 100%.
        for (center, canvas, zoom, floor) in [
            (512.0, 800.0, 32.0, 7),
            (100.5, 801.0, 16.0, 5),
            (300.25, 600.0, 64.0, 10),
            (0.0, 800.0, 32.0, 0),
        ] {
            let start = view_start_px(center, canvas, zoom, floor);
            let back = center_tiles_from_view_start(start, canvas, zoom, floor);
            assert!(
                (back - center).abs() < 1e-9,
                "{center} -> {start} -> {back}"
            );
        }
        assert_eq!(visible_span_px(800.0, 32.0), 800.0);
        assert_eq!(visible_span_px(800.0, 16.0), 1600.0);
        // At 100% on floor 7 the start is centre*32 - canvas/2.
        assert_eq!(view_start_px(512.0, 800.0, 32.0, 7), 512.0 * 32.0 - 400.0);
        // Above ground the start shifts north-west by the offset.
        assert_eq!(view_start_px(512.0, 800.0, 32.0, 5), 510.0 * 32.0 - 400.0);
    }
    #[test]
    fn set_zoom_recentres_on_the_centre_tile_and_records_previous() {
        // Centre (100.4, 100.6) on an 800x600 canvas at 100%:
        // thumbs at (2812, 2919) map px after truncation, centre
        // tile (100, 100). Zooming in by the menu step (divisor
        // 0.9) snaps the centre to that tile: start =
        // 3200 - int(800*0.9/2) = 2840, centre read back at
        // 32/0.9 px per tile is exactly 100.
        let outcome = set_zoom((100.4, 100.6), (800.0, 600.0), 1.0, 0.9, 1.0, 7, None, None);
        assert!(outcome.changed);
        assert_eq!(outcome.divisor, 0.9);
        assert!(
            (outcome.center.0 - 100.0).abs() < 1e-9,
            "{:?}",
            outcome.center
        );
        assert!(
            (outcome.center.1 - 100.0).abs() < 1e-9,
            "{:?}",
            outcome.center
        );
        // The previous centre is the tile at the centre under
        // the new zoom with the old thumbs:
        // (2812 + 400*0.9)/32 = 99.125 -> 99,
        // (2919 + 300*0.9)/32 = 99.656 -> 99.
        assert_eq!(outcome.previous, Some(Position::new(99, 99, 7)));

        // Setting the clamped current value is a no-op, centre
        // and previous untouched.
        let outcome = set_zoom(
            (100.4, 100.6),
            (800.0, 600.0),
            0.125,
            0.05,
            1.0,
            7,
            Some(Position::new(1, 2, 7)),
            None,
        );
        assert!(!outcome.changed);
        assert_eq!(outcome.center, (100.4, 100.6));
        assert_eq!(outcome.previous, Some(Position::new(1, 2, 7)));

        // An invalid centre tile (off the map west) still
        // changes the zoom but does not recentre or record.
        let outcome = set_zoom((-50.0, 100.0), (800.0, 600.0), 1.0, 0.9, 1.0, 7, None, None);
        assert!(outcome.changed);
        assert_eq!(outcome.center, (-50.0, 100.0));
        assert_eq!(outcome.previous, None);

        // Above ground the floor shift cancels: centre tile
        // reads (100, 100, 5) and the recentre lands back on it.
        assert_eq!(
            screen_center_tile((100.0, 100.0), (800.0, 600.0), 1.0, 1.0, 5),
            Position::new(100, 100, 5)
        );
        let outcome = set_zoom((100.4, 100.6), (800.0, 600.0), 1.0, 0.9, 1.0, 5, None, None);
        assert!(
            (outcome.center.0 - 100.0).abs() < 1e-9,
            "{:?}",
            outcome.center
        );
        assert_eq!(outcome.previous.map(|p| p.z), Some(5));
    }

    #[test]
    fn cursor_anchored_scroll_deltas_truncate_like_the_original() {
        // Wheel/numpad: -int(800 * -0.2625 * 432/800) = 113.
        assert_eq!(zoom_scroll_delta(800, -0.2625, 432, 1.0, true), 113);
        // The cursor is clamped to at least 1 (a fresh canvas
        // has cursor_x = -1), and the truncation is toward zero.
        assert_eq!(zoom_scroll_delta(800, 0.3, -1, 1.0, false), 0);
        assert_eq!(zoom_scroll_delta(800, -0.3, 100, 1.0, false), 30);
        assert_eq!(zoom_scroll_delta(0, 0.3, 100, 1.0, true), 0);
        // Camera click: int(1.0 * (2*432 - 800)) = 64, twice the
        // centring offset; a stale cursor of -1 scrolls by
        // int(-2 - 800).
        assert_eq!(camera_click_scroll_delta(1.0, 432, 800, 1.0), 64);
        assert_eq!(camera_click_scroll_delta(1.0, -1, 800, 1.0), -802);
        // Ctrl+camera at divisor 2: int(-800 * -1 * 432/800).
        assert_eq!(camera_zoom_normal_scroll_delta(2.0, 432, 800, 1.0), 432);
        assert_eq!(camera_zoom_normal_scroll_delta(1.0, 432, 800, 1.0), 0);
        // Pan: int(3.5 * 1.0 * 32) = 112 map px; small moves at
        // a fine zoom truncate away per event.
        assert_eq!(pan_scroll_delta(3.5, 1.0, 32), 112);
        assert_eq!(pan_scroll_delta(3.5, 0.125, 2), 0);
        assert_eq!(pan_scroll_delta(-3.5, 1.0, 32), -112);
        // Arrows truncate the absolute start: from -10, up by
        // 3 tiles at divisor 0.9 is int(-10 - 86.4) = -96, not
        // -10 + int(-86.4) = -96 either way here; from 10 down
        // is int(10 + 86.4) = 96 while the delta alone is 86.
        assert_eq!(arrow_scroll_start(10, 3.0, 0.9, 1), 96);
        assert_eq!(arrow_scroll_start(-10, 3.0, 0.9, -1), -96);
        assert_eq!(arrow_scroll_start(100, 1.0, 1.0, -1), 68);
    }

    #[test]
    fn scroll_relative_center_truncates_through_the_thumbs() {
        // Centre 100.4 tiles at 100% on 800 px: start 2812.8
        // truncates to 2812, +32 map px, centre back at
        // (2844 + 400)/32 = 101.375.
        let center = scroll_relative_center((100.4, 100.0), (800.0, 600.0), 32.0, 7, (32, 0), None);
        assert!((center.0 - 101.375).abs() < 1e-9, "{center:?}");
        assert!((center.1 - 100.0).abs() < 1e-9, "{center:?}");
    }
    #[test]
    fn thumbs_clamp_to_the_scrollbar_range() {
        // Thumb size is canvas/range: 0 for a 1024-tile map on
        // an 800px canvas, so the thumb may reach the full
        // range; a 10-tile map (320px) gets thumb 2 and max
        // 318. No range pins at 0.
        assert_eq!(thumb_position_max(1024 * 32, 800), 1024 * 32);
        assert_eq!(thumb_position_max(320, 800), 318);
        assert_eq!(thumb_position_max(0, 800), 0);
        assert_eq!(
            clamp_view_start((-5, 30_000), Some((1024 * 32, 1024 * 32)), (800.0, 600.0)),
            (0, 30_000)
        );
        assert_eq!(
            clamp_view_start((-5, 40_000), None, (800.0, 600.0)),
            (-5, 40_000)
        );

        // ScrollRelative past the west edge stops at thumb 0:
        // centre reads back half a canvas in, (0 + 400)/32.
        let center = scroll_relative_center(
            (13.0, 100.0),
            (800.0, 600.0),
            32.0,
            7,
            (-10_000, 10_000),
            Some((200 * 32, 200 * 32)),
        );
        assert!((center.0 - 12.5).abs() < 1e-9, "{center:?}");
        // East/south: thumb at the full range, centre half a
        // canvas past the map edge.
        assert!((center.1 - 209.375).abs() < 1e-9, "{center:?}");

        // SetScreenCenterPosition near the corner cannot centre
        // the tile horizontally: the thumb clamps at 0 and the
        // centre is 12.5 (vertically 320-300 fits).
        let center = center_on_position(
            Position::new(10, 10, 7),
            (800.0, 600.0),
            1.0,
            1.0,
            Some((200 * 32, 200 * 32)),
            true,
        );
        assert_eq!(center, (12.5, 10.0));
        // Unclamped it centres exactly, above ground included
        // (compensation cancels the read-back shift).
        let center = center_on_position(
            Position::new(100, 100, 5),
            (800.0, 600.0),
            1.0,
            1.0,
            Some((200 * 32, 200 * 32)),
            true,
        );
        assert_eq!(center, (100.0, 100.0));
        // The numeric hotkey does not compensate: above ground
        // the centre lands the floor offset south-east.
        let center = center_on_position(
            Position::new(100, 100, 5),
            (800.0, 600.0),
            1.0,
            1.0,
            Some((200 * 32, 200 * 32)),
            false,
        );
        assert_eq!(center, (102.0, 102.0));

        // FitToMap on a map smaller than the canvas: the
        // centred thumb would be negative and clamps to 0.
        assert_eq!(
            fit_center((10, 10), (800.0, 600.0), 1.0, 1.0, 7),
            (12.5, 9.375)
        );
        // At 100% a big map fits centred; at divisor 2 the
        // unscaled canvas in SetSize leaves the centre short
        // of the map centre: thumb (32768-800)/2 = 15984,
        // centre (15984 + 400*2)/32 = 524.5.
        assert_eq!(
            fit_center((1024, 1024), (800.0, 600.0), 1.0, 1.0, 7),
            (512.0, 512.0)
        );
        assert_eq!(
            fit_center((1024, 1024), (800.0, 600.0), 2.0, 1.0, 7).0,
            524.5
        );

        // Menu zoom recentring near the edge clamps too, and a
        // resize re-clamp (clamp_center) pulls an out-of-range
        // centre back to the thumb limit.
        // Zooming out to divisor 2 recentres on tile 13:
        // start 416 - int(800*2/2) < 0 clamps to 0, so the
        // centre reads back (0 + 400*2)/32 = 25, not 13.
        let outcome = set_zoom(
            (13.0, 100.0),
            (800.0, 600.0),
            1.0,
            2.0,
            1.0,
            7,
            None,
            Some((200 * 32, 200 * 32)),
        );
        assert_eq!(outcome.center.0, 25.0);
        let center = clamp_center(
            (-50.0, 100.0),
            (800.0, 600.0),
            32.0,
            7,
            Some((200 * 32, 200 * 32)),
        );
        assert_eq!(center, (12.5, 100.0));
        assert_eq!(
            clamp_center((-50.0, 100.0), (800.0, 600.0), 32.0, 7, None),
            (-50.0, 100.0)
        );
    }

    #[test]
    fn content_scale_mixes_units_like_the_original() {
        // A tile is 32 physical px at 100%: 16 logical points at
        // content scale 2.
        assert_eq!(zoom_px_per_tile(1.0, 2.0), 16.0);
        assert_eq!(zoom_px_per_tile(2.0, 2.0), 8.0);
        // GetScreenCenter halves the scaled view size and
        // ScreenToMap scales again: thumbs (2400, 2600) for
        // centre (100, 100) on 800x600 at scale 2, centre tile
        // ((2400+1600)/32, (2600+1200)/32) = (125, 118), well
        // south-east of the true centre.
        assert_eq!(
            screen_center_tile((100.0, 100.0), (800.0, 600.0), 1.0, 2.0, 7),
            Position::new(125, 118, 7)
        );
        // Scroll backs off the logical canvas only, so the
        // centred position reads back north-west of centre:
        // start (2800, 2900), centre ((2800+800)/32,
        // (2900+600)/32).
        assert_eq!(
            center_on_position(
                Position::new(100, 100, 7),
                (800.0, 600.0),
                1.0,
                2.0,
                None,
                true
            ),
            (112.5, 109.375)
        );
        // FitToMap centres the thumbs on the logical canvas;
        // the scaled read-back shifts the centre south-east.
        assert_eq!(
            fit_center((1024, 1024), (800.0, 600.0), 1.0, 2.0, 7),
            (524.5, 521.375)
        );
        // Wheel zoom multiplies the truncated anchor by the
        // scale, numpad zoom does not; a fractional scale
        // truncates after multiplying.
        assert_eq!(zoom_scroll_delta(800, -0.2625, 432, 2.0, true), 226);
        assert_eq!(zoom_scroll_delta(800, -0.2625, 432, 2.0, false), 113);
        assert_eq!(zoom_scroll_delta(800, -0.2625, 432, 1.5, true), 169);
        // Camera click mixes the logical cursor with the scaled
        // screensize; Ctrl+camera's screensize cancels.
        assert_eq!(camera_click_scroll_delta(1.0, 432, 800, 2.0), -736);
        assert_eq!(camera_zoom_normal_scroll_delta(2.0, 432, 800, 2.0), 432);
        // Menu zoom at scale 2 recentres on the scale-squared
        // centre tile (125, 118) and records the tile left
        // behind under the new divisor, (120, 115).
        let outcome = set_zoom((100.0, 100.0), (800.0, 600.0), 1.0, 0.9, 2.0, 7, None, None);
        assert!(outcome.changed);
        assert_eq!(outcome.center, (136.25, 126.4375));
        assert_eq!(outcome.previous, Some(Position::new(120, 115, 7)));
        // The divisor compares exact: a value 1e-10 off the
        // current one is a real change, as `zoom != value`.
        let outcome = set_zoom(
            (100.0, 100.0),
            (800.0, 600.0),
            0.900_000_000_1,
            0.9,
            1.0,
            7,
            None,
            None,
        );
        assert!(outcome.changed);
        assert_eq!(outcome.divisor, 0.9);
    }
}
