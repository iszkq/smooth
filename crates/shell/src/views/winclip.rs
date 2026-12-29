//! Both Smooth surfaces show the same Windows-owned clipboard snapshot.
use crate::state::{Act, Field, NativeClip, NativeClips};
use crate::ui::{g, Ctx, Kind, Ui};
use smooth_core::i18n::tr;
use smooth_core::{rect, Rect};
use smooth_platform::clipboard_history::Unavailable;

pub const ROW: f32 = 46.0;

pub fn size(ctx: Ctx) -> (f32, f32) {
    (502.0f32.min(ctx.w - 24.0), 450.0f32.min(ctx.h - 24.0))
}

pub fn draw(ui: &mut Ui) {
    let mut list = ui.p.area().inset(18.0, 18.0);
    let mut head = list.cut_top(36.0);
    if !ui.st.native_clips.items().is_empty() {
        clear(ui, head.cut_right(142.0));
        head.cut_right(8.0);
    }
    ui.text(tr("Windows clipboard history"), head, 16.0, 600, ui.c.text);
    list.cut_top(8.0);
    if ui.st.native_clips.items().is_empty() {
        return empty(ui, list);
    }
    ui.field(list.cut_top(36.0), Field::Clips, tr("Search what you copied"), Some(g::SEARCH), 14.0);
    list.cut_top(6.0);
    let count = filtered(ui.st).count();
    if count == 0 {
        ui.empty(list, g::SEARCH, tr("Nothing here yet"), "");
    } else {
        ui.out.body = Some((list, count as f32 * ROW));
    }
}

pub fn filtered(st: &crate::state::State) -> impl Iterator<Item = &NativeClip> {
    let query = st.draft(Field::Clips).trim().to_lowercase();
    st.native_clips.items().iter().filter(move |item| query.is_empty() || item.title().to_lowercase().contains(&query))
}

pub fn body(ui: &mut Ui) {
    let mut a = ui.p.area();
    for item in filtered(ui.st) {
        row(ui, item, a.cut_top(ROW));
    }
}

pub fn clear(ui: &mut Ui, a: Rect) {
    ui.button(a, None, tr("Clear everything"), Kind::Quiet, Act::NativeClipClear).tip = Some(tr("Windows clipboard history").into());
}

pub fn empty(ui: &mut Ui, mut a: Rect) {
    match &ui.st.native_clips {
        NativeClips::Pending => ui.empty(a, g::STASH, tr("Windows clipboard history"), ""),
        NativeClips::Unavailable(Unavailable::Disabled) => {
            let b = a.cut_bottom(32.0).center(150.0, 30.0);
            ui.empty(a, g::STASH, tr("What you copy is not remembered"), "Win+V");
            ui.button(b, None, tr("Open settings"), Kind::Normal, Act::Url("ms-settings:clipboard".into()));
        }
        NativeClips::Unavailable(Unavailable::Denied) => ui.empty(a, g::STASH, tr("Windows clipboard history"), tr("Open Windows clipboard with Win+V")),
        NativeClips::Ready(_) => ui.empty(a, g::STASH, tr("Nothing here yet"), tr("Windows clipboard history")),
    }
}

pub fn row(ui: &mut Ui, clip: &NativeClip, mut a: Rect) {
    if !ui.p.sees(a) {
        return;
    }
    let c = ui.c;
    let item = &clip.item;
    let title = clip.title();
    let copy = Act::NativeClipCopy(item.id.clone());
    let (label, act) = if item.image { (tr("Open in Snipping Tool"), Act::NativeClipEdit(item.id.clone())) } else { (tr("Copy"), copy.clone()) };
    let spot = ui.spot(a.inset(0.0, 1.0), &format!("{label}: {title}"), 12.0, act);
    if item.image {
        spot.alt = copy.clone();
        spot.tip = Some(label.into());
    }
    a.cut_left(6.0);
    let tile = a.cut_left(40.0).center(40.0, 34.0);
    ui.p.fill(tile, 8.0, c.track);
    if let Some(picture) = &clip.preview {
        ui.p.image_fit(picture, tile.inset(2.0, 2.0), 1.0);
    } else {
        ui.p.icon(if item.image { g::PICTURE } else { g::TEXT }, tile, 16.0, c.dim);
    }
    a.cut_left(10.0);
    ui.icon_button(a.cut_right(30.0).center(28.0, 28.0), g::CLOSE, tr("Delete"), Act::NativeClipDelete(item.id.clone()));
    if item.image {
        ui.icon_button(a.cut_right(30.0).center(28.0, 28.0), g::COPY, tr("Copy"), copy);
    }
    a.cut_right(8.0);
    if item.image && item.text.is_none() {
        ui.text(&title, rect(a.x, a.y + 5.0, a.w, 20.0), 13.0, 600, c.text);
        ui.text(tr("Windows clipboard history"), rect(a.x, a.y + 24.0, a.w, 16.0), 11.5, 400, c.dim);
    } else {
        ui.text(&title, a, 13.0, 400, c.text);
    }
}
