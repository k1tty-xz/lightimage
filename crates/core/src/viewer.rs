//! The viewer state machine: events in, effects and frames out.

use std::path::{Path, PathBuf};

use crate::chrome::{ControlId, Layout, info_lines};
use crate::effect::{DecodeRequest, Effect, RequestId};
use crate::event::{Command, DecodeError, DecodedInfo, Event, FileInfo};
use crate::folder::{Direction, FolderList, NameCmp, name};
use crate::frame::{Controls, Frame, FrameImage, InfoCard};
use crate::geometry::{PixelSize, Point, Rotation, Size, View, WHEEL_STEP, fit_scale, snap};

const EMPTY_MESSAGE: &str = "Drop an image here or press Ctrl+O";
const NO_IMAGES_MESSAGE: &str = "No images in this folder";
const NO_FILE_TITLE: &str = "lightimage";
/// How long the controls stay after the last pointer move.
const HIDE_AFTER_MS: u64 = 1500;
/// How long a notice shows.
const NOTICE_MS: u64 = 2500;

/// A notice and when it goes; `None` until the first tick after it appears starts
/// its clock.
struct Notice {
    text: String,
    until_ms: Option<u64>,
}

/// The next image in the direction of travel, decoded ahead so a step shows it at once.
struct Preload {
    id: RequestId,
    path: PathBuf,
    /// What came of the decode, once it has.
    result: Option<Result<DecodedInfo, DecodeError>>,
}

/// The viewer's state.
#[expect(
    clippy::struct_excessive_bools,
    reason = "the flags are independent states, not one state machine"
)]
pub struct Viewer {
    name_cmp: NameCmp,
    folder: Option<FolderList>,
    /// A dropped folder being scanned, whose first image opens when the scan is in.
    opening_folder: Option<PathBuf>,
    /// Whether the last dropped folder had no images.
    no_images: bool,
    viewport: Size,
    view: View,
    /// The id of the latest request made; the next is one more.
    last_id: RequestId,
    /// The display-size request in flight, if any.
    current_request: Option<RequestId>,
    /// The full-resolution request in flight, if any.
    full_request: Option<RequestId>,
    /// The way the user last stepped, which the next image is preloaded in.
    direction: Direction,
    /// The one preload, of the current image's neighbour in `direction`.
    preload: Option<Preload>,
    /// The preload taken over as the current image. An animation it opened waits on its
    /// first frame for `Effect::Play` once it is shown.
    adopted: Option<RequestId>,
    /// Whether full resolution was requested for this file. It is asked for at most
    /// once: a capped or failed result would only come back the same.
    full_requested: bool,
    /// The display-size image.
    shown: Option<(RequestId, DecodedInfo)>,
    /// The full-detail image, drawn over `shown` while it is here. `shown` stays, so
    /// releasing this one leaves an image to draw at once.
    full: Option<(RequestId, DecodedInfo)>,
    /// The file before's image and its view, drawn until the current file's arrives.
    previous: Option<(RequestId, DecodedInfo, View)>,
    /// Whether the window is minimized.
    minimized: bool,
    /// Whether memory was released in this minimized period. Full resolution and the
    /// preload come back with the next input.
    released: bool,
    error: Option<DecodeError>,
    /// The latest time seen, from `set_now`, pointer moves and ticks.
    now_ms: u64,
    /// The tick asked for and not yet received.
    scheduled_tick: Option<u64>,
    dpi_scale: f32,
    /// Whether the toolbar and the previous / next buttons show.
    controls_visible: bool,
    last_move_ms: u64,
    hovered: Option<ControlId>,
    notice: Option<Notice>,
    fullscreen: bool,
    info_open: bool,
    /// The file `ReadInfo` was last sent for.
    info_requested: Option<PathBuf>,
    /// The info card's lines, kept until the next file's arrive so the card doesn't
    /// blink while browsing.
    info: Option<Vec<(String, String)>>,
}

/// The display-size decode box (`max`) for an image shown turned by `rotation`, or
/// `None` while the viewport has no area.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a rounded, positive viewport side that fits a u32"
)]
fn display_max(viewport: Size, rotation: Rotation) -> Option<PixelSize> {
    let (w, h) = if rotation.swaps_axes() {
        (viewport.h, viewport.w)
    } else {
        (viewport.w, viewport.h)
    };
    (w > 0.0 && h > 0.0).then(|| PixelSize {
        w: w.ceil() as u32,
        h: h.ceil() as u32,
    })
}

impl Viewer {
    /// A viewer with nothing open, sorting folders with `name_cmp`.
    #[must_use]
    pub fn new(name_cmp: NameCmp) -> Self {
        Self {
            name_cmp,
            folder: None,
            opening_folder: None,
            no_images: false,
            viewport: Size { w: 0.0, h: 0.0 },
            view: View::new(),
            last_id: 0,
            current_request: None,
            full_request: None,
            direction: Direction::Next,
            preload: None,
            adopted: None,
            full_requested: false,
            shown: None,
            full: None,
            previous: None,
            minimized: false,
            released: false,
            error: None,
            now_ms: 0,
            scheduled_tick: None,
            dpi_scale: 1.0,
            controls_visible: false,
            last_move_ms: 0,
            hovered: None,
            notice: None,
            fullscreen: false,
            info_open: false,
            info_requested: None,
            info: None,
        }
    }

    /// Applies `event` and returns what the shell must do.
    ///
    /// # Panics
    ///
    /// If `Event::Open` names a path with no parent folder.
    pub fn handle(&mut self, event: Event) -> Vec<Effect> {
        if matches!(event, Event::Tick { .. }) {
            // The runner's timer fired, so nothing is scheduled any more.
            self.scheduled_tick = None;
        }
        let input = match &event {
            Event::Open(_)
            | Event::OpenFolder(_)
            | Event::Command(_)
            | Event::Wheel { .. }
            | Event::DragBy(_)
            | Event::DoubleClick(_)
            | Event::PointerMoved { .. }
            | Event::Click(_) => true,
            Event::Minimized(false) => self.minimized,
            _ => false,
        };
        let mut effects = self.apply(event);
        if input && self.released {
            effects.extend(self.resume());
        }
        // A previous or next button that went (at the folder's ends) is hovered no more.
        let (at_start, at_end) = self.at_ends();
        if (self.hovered == Some(ControlId::Previous) && at_start)
            || (self.hovered == Some(ControlId::Next) && at_end)
        {
            self.hovered = None;
        }
        // Only an earlier tick replaces the pending one. A later one waits for it:
        // that tick re-arms, so a stream of pointer moves can't keep pushing the hide
        // away.
        if let Some(next) = self.next_tick()
            && self.scheduled_tick.is_none_or(|pending| next < pending)
        {
            self.scheduled_tick = Some(next);
            effects.push(Effect::ScheduleTick { at_ms: next });
        }
        effects
    }

    fn apply(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::Open(path) => self.open(&path),
            Event::OpenFolder(folder) => {
                self.opening_folder = Some(folder.clone());
                vec![Effect::ScanFolder(folder)]
            }
            Event::FolderScanned { folder, files } => self.folder_scanned(&folder, files),
            Event::Decoded { id, result } => self.decoded(id, result),
            Event::FrameShown { id, has_alpha } => self.frame_shown(id, has_alpha),
            Event::Resized { viewport } => self.resized(viewport),
            Event::Command(Command::Next) => self.step(Direction::Next),
            Event::Command(Command::Previous) => self.step(Direction::Previous),
            Event::Command(Command::RotateRight) => self.rotate(Rotation::cw),
            Event::Command(Command::RotateLeft) => self.rotate(Rotation::ccw),
            Event::Command(Command::ZoomIn) => {
                let c = self.center();
                self.adjust(|v, i, s| v.zoom_at(WHEEL_STEP, c, i, s))
            }
            Event::Command(Command::ZoomOut) => {
                let c = self.center();
                self.adjust(|v, i, s| v.zoom_at(1.0 / WHEEL_STEP, c, i, s))
            }
            Event::Command(Command::Fit) => self.adjust(|v, _, _| v.set_fit()),
            Event::Command(Command::ActualSize) => {
                let c = self.center();
                self.adjust(|v, i, s| v.set_actual_size(c, i, s))
            }
            Event::Command(Command::Open) => vec![Effect::ShowOpenDialog],
            Event::Command(command) => self.shell_command(command),
            Event::Wheel { notches, at } => {
                self.adjust(|v, i, s| v.zoom_at(WHEEL_STEP.powf(notches), at, i, s))
            }
            Event::DragBy(delta) => self.adjust(|v, i, s| v.pan_by(delta, i, s)),
            Event::DoubleClick(at) => self.adjust(|v, i, s| v.toggle_fit_actual(at, i, s)),
            Event::PointerMoved { at, now_ms } => self.pointer_moved(at, now_ms),
            Event::PointerLeft => self.set_hovered(None),
            Event::Tick { now_ms } => self.tick(now_ms),
            Event::Click(at) => self.click(at),
            Event::InfoRead { path, info } => self.info_read(&path, &info),
            Event::Copied { result } => self.notify(match result {
                Ok(()) => "Image copied".to_owned(),
                Err(_) => "Couldn't copy the image".to_owned(),
            }),
            Event::PathCopied(true) => self.notify("Path copied".to_owned()),
            Event::PathCopied(false) => self.notify("Couldn't copy the path".to_owned()),
            Event::FullscreenChanged(on) => {
                self.fullscreen = on;
                vec![Effect::Redraw]
            }
            Event::Minimized(on) => self.minimized(on),
        }
    }

    /// Opens `path` alone at once; the folder scan fills in its neighbours.
    fn open(&mut self, path: &Path) -> Vec<Effect> {
        let folder = path.parent().expect("an opened file has a folder");
        let scan = Effect::ScanFolder(folder.to_path_buf());
        self.opening_folder = None;
        self.no_images = false;
        self.folder = Some(FolderList::new(
            vec![path.to_path_buf()],
            path,
            self.name_cmp,
        ));
        let mut effects = self.show_current(None);
        effects.insert(0, scan);
        effects
    }

    /// Applies a finished scan of `folder`: opens its first image if it was dropped,
    /// else swaps in the open file's folder list.
    fn folder_scanned(&mut self, folder: &Path, files: Vec<PathBuf>) -> Vec<Effect> {
        if self.opening_folder.as_deref() == Some(folder) {
            self.opening_folder = None;
            return self.open_first(files);
        }
        match &self.folder {
            Some(list) if list.current().parent() == Some(folder) => {
                let current = list.current().to_path_buf();
                self.folder = Some(FolderList::new(files, &current, self.name_cmp));
                let mut effects = self.sync_preload();
                effects.push(Effect::Redraw);
                effects
            }
            _ => Vec::new(),
        }
    }

    /// Takes the new `viewport`. The controls move, so the hover no longer holds until
    /// the pointer moves.
    fn resized(&mut self, viewport: Size) -> Vec<Effect> {
        self.viewport = viewport;
        self.hovered = None;
        self.redecode_display()
    }

    /// Presses the control at `at`. Hidden controls take no clicks.
    fn click(&mut self, at: Point) -> Vec<Effect> {
        match self.control_at(at) {
            Some(id) if self.controls_visible => self.apply(Event::Command(id.command())),
            _ => Vec::new(),
        }
    }

    /// Shows the info lines read for `path`, if it is still the current file.
    fn info_read(&mut self, path: &Path, info: &FileInfo) -> Vec<Effect> {
        if self.current() != Some(path) {
            return Vec::new();
        }
        self.info = Some(info_lines(path, info));
        vec![Effect::Redraw]
    }

    /// Records the window's minimized state; minimizing pauses and releases memory.
    /// Restored, the input check in `handle` resumes.
    fn minimized(&mut self, on: bool) -> Vec<Effect> {
        if on == self.minimized {
            return Vec::new();
        }
        self.minimized = on;
        if on {
            self.release()
        } else if self.animated() {
            vec![Effect::SetPlaying(true)]
        } else {
            Vec::new()
        }
    }

    /// The hovered control while the controls show; what [`Viewer::frame`] exposes.
    #[must_use]
    pub fn hovered(&self) -> Option<ControlId> {
        self.hovered.filter(|_| self.controls_visible)
    }

    /// What to draw now.
    #[must_use]
    pub fn frame(&self) -> Frame {
        let name = self.folder.as_ref().map(|f| name(f.current()).into_owned());
        let message = match (&self.error, &name) {
            (Some(error), Some(name)) => Some(error.message(name)),
            (_, None) if self.no_images => Some(NO_IMAGES_MESSAGE.to_owned()),
            (_, None) => Some(EMPTY_MESSAGE.to_owned()),
            (None, Some(_)) => None,
        };
        let current = self.full.as_ref().or(self.shown.as_ref());
        let image = current.map(|(id, info)| (id, info, &self.view)).or(self
            .previous
            .as_ref()
            .map(|(id, info, view)| (id, info, view)));
        Frame {
            title: name.unwrap_or_else(|| NO_FILE_TITLE.to_owned()),
            position: self.folder.as_ref().map(FolderList::position),
            image: image.map(|(id, info, view)| FrameImage {
                id: *id,
                dest: snap(
                    view.image_rect(info.full, self.viewport),
                    info.decoded,
                    view.rotation,
                ),
                rotation: view.rotation,
                checkerboard: info.has_alpha,
            }),
            message,
            controls: self.controls_visible.then(|| Controls {
                hovered: self.hovered,
                zoom_label: self.view.zoom_label(),
                fullscreen: self.fullscreen,
            }),
            info: self
                .info
                .as_ref()
                .filter(|_| self.info_open)
                .map(|lines| InfoCard {
                    lines: lines.clone(),
                }),
            notice: self.notice.as_ref().map(|n| n.text.clone()),
            layout: self.layout(),
        }
    }

    /// Closes the info card, forgetting its lines so reopening it on another file
    /// doesn't flash these.
    fn close_info(&mut self) {
        self.info_open = false;
        self.info = None;
        self.info_requested = None;
    }

    /// The time now, in the milliseconds of `Event::Tick`, set before each event.
    pub fn set_now(&mut self, now_ms: u64) {
        self.now_ms = self.now_ms.max(now_ms);
    }

    /// The DPI scale the controls are laid out at.
    pub fn set_dpi_scale(&mut self, scale: f32) {
        self.dpi_scale = scale;
    }

    /// The file being shown, if one is open.
    #[must_use]
    pub fn current(&self) -> Option<&Path> {
        self.folder.as_ref().map(FolderList::current)
    }

    fn center(&self) -> Point {
        Point {
            x: self.viewport.w / 2.0,
            y: self.viewport.h / 2.0,
        }
    }

    fn next_id(&mut self) -> RequestId {
        self.last_id += 1;
        self.last_id
    }

    fn decode(&mut self, max: Option<PixelSize>) -> (RequestId, Effect) {
        let id = self.next_id();
        let path = self
            .folder
            .as_ref()
            .expect("decodes only happen with a file open")
            .current()
            .to_path_buf();
        (
            id,
            Effect::Decode(DecodeRequest {
                id,
                path,
                max,
                preload: false,
            }),
        )
    }

    fn request_display(&mut self) -> Option<Effect> {
        let (id, effect) = self.decode(Some(display_max(self.viewport, self.view.rotation)?));
        self.current_request = Some(id);
        Some(effect)
    }

    /// Moves to the neighbour in `dir`, showing its preload if it has one.
    fn step(&mut self, dir: Direction) -> Vec<Effect> {
        if !self.folder.as_mut().is_some_and(|list| list.step(dir)) {
            return Vec::new();
        }
        self.direction = dir;
        let adopted = self.take_current_preload();
        self.show_current(adopted)
    }

    /// The preload, if it is of the current file.
    fn take_current_preload(&mut self) -> Option<Preload> {
        let current = self.current();
        if self.preload.as_ref().map(|p| p.path.as_path()) == current {
            self.preload.take()
        } else {
            None
        }
    }

    /// Turns the shown image a quarter with `turn`, fitted.
    fn rotate(&mut self, turn: fn(Rotation) -> Rotation) -> Vec<Effect> {
        if self.shown.is_none() {
            return Vec::new();
        }
        self.view.rotation = turn(self.view.rotation);
        self.view.set_fit();
        self.redecode_display()
    }

    /// Replaces the current request with a display-size decode if the view needs one,
    /// then redraws.
    fn redecode_display(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        if self.needs_display_decode() {
            effects.extend(self.current_request.take().map(Effect::Discard));
            effects.extend(self.request_display());
        }
        effects.push(Effect::Redraw);
        effects
    }

    /// Opens the first of a dropped folder's `files` in name order, or shows that it
    /// has none.
    fn open_first(&mut self, files: Vec<PathBuf>) -> Vec<Effect> {
        let first = files
            .iter()
            .min_by(|a, b| (self.name_cmp)(&name(a), &name(b)))
            .cloned();
        if let Some(first) = first {
            self.no_images = false;
            self.folder = Some(FolderList::new(files, &first, self.name_cmp));
            self.show_current(None)
        } else {
            self.no_images = true;
            self.folder = None;
            self.close_info();
            let mut effects = self.discard_all();
            effects.push(Effect::Redraw);
            effects
        }
    }

    /// Frees every request and image of the previous file.
    fn discard_all(&mut self) -> Vec<Effect> {
        [
            self.current_request.take(),
            self.full_request.take(),
            self.preload.take().map(|p| p.id),
            self.shown.take().map(|(id, _)| id),
            self.full.take().map(|(id, _)| id),
            self.previous.take().map(|(id, ..)| id),
        ]
        .into_iter()
        .flatten()
        .map(Effect::Discard)
        .collect()
    }

    /// Drops everything about the previous file but its display-size image, and starts on
    /// the current one: with its `adopted` preload, at once if that has arrived, or else a
    /// new decode. An animation stands still until it goes.
    fn show_current(&mut self, adopted: Option<Preload>) -> Vec<Effect> {
        let animated = self.animated();
        let shown = self.shown.take().map(|(id, info)| (id, info, self.view));
        let previous = shown.or(self.previous.take());
        let mut effects = self.discard_all();
        self.previous = previous;
        if animated {
            effects.push(Effect::SetPlaying(false));
        }
        self.full_requested = false;
        self.view = View::new();
        self.error = None;
        self.adopted = None;
        let arrived = if let Some(Preload { id, result, .. }) = adopted {
            self.current_request = Some(id);
            self.adopted = Some(id);
            result.map(|result| (id, result))
        } else {
            effects.extend(self.request_display());
            None
        };
        effects.extend(self.request_info());
        match arrived {
            Some((id, result)) => effects.extend(self.decoded(id, result)),
            None => effects.push(Effect::Redraw),
        }
        effects
    }

    /// Keeps the one preload on the neighbour in the direction of travel, once the
    /// current image is shown; any other goes. It is decoded upright, as a step shows it.
    fn sync_preload(&mut self) -> Vec<Effect> {
        let next = self
            .shown
            .as_ref()
            .filter(|_| !self.released)
            .and(self.folder.as_ref())
            .and_then(|list| list.peek(self.direction))
            .map(Path::to_path_buf);
        if self.preload.as_ref().map(|p| &p.path) == next.as_ref() {
            return Vec::new();
        }
        let mut effects: Vec<Effect> = self
            .preload
            .take()
            .map(|p| Effect::Discard(p.id))
            .into_iter()
            .collect();
        if let (Some(path), Some(max)) = (next, display_max(self.viewport, Rotation::R0)) {
            let id = self.next_id();
            self.preload = Some(Preload {
                id,
                path: path.clone(),
                result: None,
            });
            effects.push(Effect::Decode(DecodeRequest {
                id,
                path,
                max: Some(max),
                preload: true,
            }));
        }
        effects
    }

    fn decoded(&mut self, id: RequestId, result: Result<DecodedInfo, DecodeError>) -> Vec<Effect> {
        let is_full = if self.current_request == Some(id) {
            self.current_request = None;
            false
        } else if self.full_request == Some(id) {
            self.full_request = None;
            true
        } else if let Some(preload) = &mut self.preload
            && preload.id == id
        {
            // Kept until a step shows it.
            preload.result = Some(result);
            return Vec::new();
        } else {
            return vec![Effect::Discard(id)];
        };
        let previous = self.previous.take().map(|(id, ..)| Effect::Discard(id));
        let mut effects = Vec::from_iter(previous);
        match result {
            Ok(info) if is_full => self.full = Some((id, info)),
            Ok(info) => {
                effects.extend(
                    self.shown
                        .replace((id, info))
                        .map(|(old, _)| Effect::Discard(old)),
                );
                self.error = None;
                if self.animated() {
                    if self.adopted == Some(id) {
                        effects.push(Effect::Play(id));
                    }
                    if self.minimized {
                        effects.push(Effect::SetPlaying(false));
                    }
                }
                if self.needs_display_decode() {
                    effects.extend(self.request_display());
                }
                effects.extend(self.sync_preload());
            }
            // A failed upgrade leaves the image on screen as it was.
            Err(_) if self.shown.is_some() => return effects,
            Err(error) => self.error = Some(error),
        }
        effects.push(Effect::Redraw);
        effects
    }

    /// Whether the shown image is an animation.
    fn animated(&self) -> bool {
        self.shown.as_ref().is_some_and(|(_, info)| info.animated)
    }

    /// Takes over what the shown animation's new frame is, unless it is another image's.
    fn frame_shown(&mut self, id: RequestId, has_alpha: bool) -> Vec<Effect> {
        match &mut self.shown {
            Some((shown, info)) if *shown == id => {
                info.has_alpha = has_alpha;
                vec![Effect::Redraw]
            }
            _ => Vec::new(),
        }
    }

    /// Whether a display decode now would come out bigger than the one shown,
    /// or nothing was requested yet.
    fn needs_display_decode(&self) -> bool {
        if display_max(self.viewport, self.view.rotation).is_none() {
            return false;
        }
        match &self.shown {
            None => self.folder.is_some() && self.current_request.is_none() && self.error.is_none(),
            // An animation is decoded at full size, or at the texture limit, at once.
            Some((_, info)) if info.animated => false,
            Some((_, info)) => self.shown_bigger_than_decoded(fit_scale(
                info.full,
                self.viewport,
                self.view.rotation,
            )),
        }
    }

    /// Changes the view of the shown image, requesting full resolution once it is needed.
    fn adjust(&mut self, change: impl FnOnce(&mut View, PixelSize, Size)) -> Vec<Effect> {
        let Some((_, info)) = &self.shown else {
            return Vec::new();
        };
        change(&mut self.view, info.full, self.viewport);
        let mut effects: Vec<Effect> = self.request_full().into_iter().collect();
        effects.push(Effect::Redraw);
        effects
    }

    /// Whether the view shows the image bigger than its display-size decode.
    fn wants_full(&self) -> bool {
        self.shown.as_ref().is_some_and(|(_, info)| {
            !info.animated
                && info.decoded != info.full
                && self.shown_bigger_than_decoded(self.view.scale(info.full, self.viewport))
        })
    }

    /// Whether the shown image at `scale` is bigger than its decode, by more than the pixel
    /// that rounding can make.
    fn shown_bigger_than_decoded(&self, scale: f32) -> bool {
        let side = |size: PixelSize| size.w.max(size.h) as f32;
        self.shown
            .as_ref()
            .is_some_and(|(_, info)| scale * side(info.full) > side(info.decoded) + 1.0)
    }

    /// Requests full resolution if the view needs it and it wasn't asked for yet.
    fn request_full(&mut self) -> Option<Effect> {
        if self.full_requested || !self.wants_full() {
            return None;
        }
        let (id, effect) = self.decode(None);
        self.full_request = Some(id);
        self.full_requested = true;
        Some(effect)
    }

    /// Frees the preload and the full-detail image or its decode, then has the shell
    /// release memory. The display-size image stays.
    fn release(&mut self) -> Vec<Effect> {
        self.released = true;
        let full = [self.full_request.take(), self.full.take().map(|(id, _)| id)];
        if full.iter().any(Option::is_some) {
            // Asked for again once the view needs it.
            self.full_requested = false;
        }
        let preload = self.preload.take().map(|p| p.id);
        let mut effects: Vec<Effect> = [preload]
            .into_iter()
            .chain(full)
            .flatten()
            .map(Effect::Discard)
            .collect();
        if self.animated() {
            effects.push(Effect::SetPlaying(false));
        }
        effects.push(Effect::ReleaseMemory);
        effects
    }

    /// Input after a release: full resolution comes back if the view needs it, and the
    /// preload resumes.
    fn resume(&mut self) -> Vec<Effect> {
        self.released = false;
        let mut effects: Vec<Effect> = self.request_full().into_iter().collect();
        effects.extend(self.sync_preload());
        effects
    }

    /// Whether the current file is the folder's first and its last.
    fn at_ends(&self) -> (bool, bool) {
        self.folder.as_ref().map_or((true, true), |list| {
            (
                list.peek(Direction::Previous).is_none(),
                list.peek(Direction::Next).is_none(),
            )
        })
    }

    /// Where the controls go in the viewport, without a previous or next button at
    /// the folder's ends.
    fn layout(&self) -> Layout {
        let (at_start, at_end) = self.at_ends();
        Layout::new(self.viewport, self.dpi_scale).with_nav(!at_start, !at_end)
    }

    /// The control at `at`.
    fn control_at(&self, at: Point) -> Option<ControlId> {
        self.layout().hit(at)
    }

    fn pointer_moved(&mut self, at: Point, now_ms: u64) -> Vec<Effect> {
        self.now_ms = now_ms;
        self.last_move_ms = now_ms;
        let showing = !self.controls_visible;
        self.controls_visible = true;
        let mut effects = self.set_hovered(self.control_at(at));
        if showing && effects.is_empty() {
            effects.push(Effect::Redraw);
        }
        effects
    }

    fn set_hovered(&mut self, hovered: Option<ControlId>) -> Vec<Effect> {
        if self.hovered == hovered {
            return Vec::new();
        }
        self.hovered = hovered;
        vec![Effect::Redraw]
    }

    fn tick(&mut self, now_ms: u64) -> Vec<Effect> {
        self.now_ms = self.now_ms.max(now_ms);
        let mut changed = false;
        if self.controls_visible
            && self.hovered.is_none()
            && self.now_ms >= self.last_move_ms + HIDE_AFTER_MS
        {
            self.controls_visible = false;
            changed = true;
        }
        if let Some(notice) = &mut self.notice {
            match notice.until_ms {
                None => notice.until_ms = Some(self.now_ms + NOTICE_MS),
                Some(until) if self.now_ms >= until => {
                    self.notice = None;
                    changed = true;
                }
                Some(_) => {}
            }
        }
        if changed {
            vec![Effect::Redraw]
        } else {
            Vec::new()
        }
    }

    /// When the next tick is needed: the controls' hiding, or the notice's start or end.
    fn next_tick(&self) -> Option<u64> {
        let hide = (self.controls_visible && self.hovered.is_none())
            .then_some(self.last_move_ms + HIDE_AFTER_MS);
        let notice = self
            .notice
            .as_ref()
            .map(|n| n.until_ms.unwrap_or(self.now_ms));
        [hide, notice].into_iter().flatten().min()
    }

    /// Shows `text` as the notice.
    fn notify(&mut self, text: String) -> Vec<Effect> {
        self.notice = Some(Notice {
            text,
            until_ms: None,
        });
        vec![Effect::Redraw]
    }

    /// The commands that act on the shell: clipboard, Explorer, fullscreen and the info
    /// card.
    fn shell_command(&mut self, command: Command) -> Vec<Effect> {
        match command {
            Command::ToggleFullscreen => return vec![Effect::SetFullscreen(!self.fullscreen)],
            Command::Escape if self.info_open => {
                self.close_info();
                return vec![Effect::Redraw];
            }
            Command::Escape if self.fullscreen => {
                return vec![Effect::SetFullscreen(false)];
            }
            _ => {}
        }
        let Some(current) = self.current().map(Path::to_path_buf) else {
            return Vec::new();
        };
        match command {
            Command::Copy => vec![Effect::CopyImage(current)],
            Command::CopyPath => vec![Effect::CopyPath(current)],
            Command::ShowInExplorer => vec![Effect::ShowInExplorer(current)],
            Command::ToggleInfo => {
                if self.info_open {
                    self.close_info();
                } else {
                    self.info_open = true;
                }
                let mut effects: Vec<Effect> = self.request_info().into_iter().collect();
                effects.push(Effect::Redraw);
                effects
            }
            _ => Vec::new(),
        }
    }

    /// `ReadInfo` for the current file, if the card is open and it wasn't asked for yet.
    fn request_info(&mut self) -> Option<Effect> {
        let current = self.current()?.to_path_buf();
        if !self.info_open || self.info_requested.as_ref() == Some(&current) {
            return None;
        }
        self.info_requested = Some(current.clone());
        Some(Effect::ReadInfo(current))
    }
}
