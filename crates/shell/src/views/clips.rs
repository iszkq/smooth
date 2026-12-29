//! The screenshot card and its sample image helpers.
use crate::state::*;
use crate::ui::*;
use smooth_core::i18n::tr;
use smooth_core::stash::{StashItem, StashKind};
use smooth_core::{rect, Rect};

fn base(path: &str) -> &str {
    path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(path)
}
/// What a copied thing is called.
pub fn title(i: &StashItem) -> String {
    match &i.kind {
        StashKind::Text(_) => match i.link() {
            Some(l) => l.split_once("://").map_or(l, |x| x.1).trim_start_matches("www.").trim_end_matches('/').to_string(),
            None => i.line(),
        },
        StashKind::Files(f) => {
            let first = f.first().map(|f| base(f)).unwrap_or_default();
            if f.len() > 1 {
                format!("{first} +{}", f.len() - 1)
            } else {
                first.to_string()
            }
        }
        StashKind::Image(_) if i.shot() => tr("Screenshot").into(),
        StashKind::Image(_) => tr("Picture").into(),
        StashKind::Code { code, .. } => super::bar::spaced(code),
    }
}
/// A few words more.
/// The small picture of it: itself, its icon, its colour, or a sign.
pub fn tile(ui: &Ui, i: &StashItem, r: Rect, radius: f32) {
    let c = ui.c;
    if !ui.p.sees(r) {
        return;
    }
    let sign = match &i.kind {
        _ if i.face().is_some() => match i.face().and_then(|p| ui.st.icon(&format!("preview:{p}"))) {
            Some(b) => {
                ui.p.image(&b, r, radius, 1.0);
                return ui.p.stroke(r, radius, 1.0, c.line);
            }
            None => g::PICTURE,
        },
        StashKind::Text(_) if i.link().is_some() => g::LINK,
        StashKind::Text(_) => match i.color() {
            Some(col) => {
                ui.p.fill(r, radius, col);
                return ui.p.stroke(r, radius, 1.0, c.line);
            }
            None => g::TEXT,
        },
        StashKind::Code { .. } => g::KEY,
        StashKind::Files(f) => {
            let s = (r.h * 0.74).min(34.0);
            return ui.picture(&IconRef::File(f.first().cloned().unwrap_or_default()), r.center(s, s));
        }
        StashKind::Image(_) => g::PICTURE,
    };
    ui.p.fill(r, radius, c.track);
    ui.p.icon(sign, r, (r.h * 0.4).min(22.0), c.dim);
}

/// A closer look at what is selected, and all that can be done with it.
const SHOT_W: f32 = 380.0;
const SHOT_PAD: f32 = 10.0;
const SHOT_FOOT: f32 = 40.0;

fn shot_item(st: &State) -> Option<&StashItem> {
    st.stash.get(st.shot?.id)
}
pub fn shot_size(st: &State) -> (f32, f32) {
    let shape = st.shot_picture().map_or(0.6, |(w, h)| h as f32 / w.max(1) as f32);
    (SHOT_W, SHOT_PAD + ((SHOT_W - 2.0 * SHOT_PAD) * shape).clamp(96.0, 250.0).round() + 8.0 + SHOT_FOOT + SHOT_PAD)
}
/// The live preview stays in memory. Saved files can be opened just like other pictures.
pub fn shot(ui: &mut Ui) {
    let st = ui.st;
    let Some(s) = st.shot else { return };
    let c = ui.c;
    let mut a = ui.p.area().inset(SHOT_PAD, SHOT_PAD);
    let mut foot = a.cut_bottom(SHOT_FOOT);
    a.cut_bottom(8.0);
    ui.p.fill(a, 18.0, c.well);
    if let Some(b) = st.shot_bitmap() {
        let (w, h) = (b.w as f32, b.h as f32);
        let k = (a.w / w).min(a.h / h).min(2.0);
        let r = a.center(w * k, h * k);
        ui.p.image(&b, r, if r.h > a.h - 2.0 && r.w > a.w - 2.0 { 18.0 } else { 6.0 }, 1.0);
    }
    let mut buttons = Vec::new();
    let (click, alt) = if let Some(img) = &st.shot_image {
        buttons.push((g::CLOSE, tr("Close"), Act::DismissShot(s.id)));
        buttons.push((g::COPY, tr("Copy"), Act::CopyShot(s.id)));
        buttons.push((g::EDIT, tr("Open picture"), Act::EditShot(s.id)));
        if let Some(p) = img.payload.file() {
            buttons.push((g::FOLDER, tr("Show in folder"), Act::Reveal(p.into())));
            (Act::EditShot(s.id), Act::Reveal(p.into()))
        } else {
            buttons.push((g::DOWNLOAD, tr("Save…"), Act::SaveShot(s.id)));
            (Act::EditShot(s.id), Act::None)
        }
    } else if let Some(i) = shot_item(st) {
        let Some(p) = i.face() else { return };
        let keep = if i.pinned { (g::UNPIN, tr("Unpin")) } else { (g::PIN, tr("Keep")) };
        buttons.extend([
            (g::DELETE, tr("Delete"), Act::StashDelete(i.id)),
            (keep.0, keep.1, Act::StashPin(i.id)),
            (g::FOLDER, tr("Show in folder"), Act::Reveal(p.into())),
            (g::EDIT, tr("Draw on it"), Act::Edit(p.into())),
        ]);
        (Act::Edit(p.into()), Act::Open(What::Menu(Menu::Stash(i.id))))
    } else {
        (Act::None, Act::None)
    };
    let edit = matches!(click, Act::EditShot(_));
    let label = if edit { tr("Open picture") } else { tr("Screenshot") };
    let spot = ui.spot(a, label, 18.0, click);
    if edit {
        spot.tip = Some(label.into());
    }
    spot.alt = alt;
    spot.take = Some(s.id);
    spot.glow = None;
    for (glyph, label, act) in buttons {
        ui.icon_button(foot.cut_right(36.0).center(34.0, 34.0), glyph, label, act);
    }
    foot.cut_left(8.0);
    foot.cut_right(4.0);
    ui.text(tr("Drag it anywhere"), rect(foot.x, foot.y + 3.0, foot.w, 19.0), 13.0, 600, c.text);
    if let Some((w, h)) = st.shot_picture() {
        ui.text(&format!("{w} × {h}"), rect(foot.x, foot.y + 21.0, foot.w, 16.0), 11.5, 400, c.dim);
    }
}

/// A no-write fallback for images Windows exposes only through the clipboard.
pub fn picture_size(ctx: Ctx) -> (f32, f32) {
    (830.0_f32.min(ctx.w - 24.0), 620.0_f32.min(ctx.h - 50.0))
}

pub fn picture(ui: &mut Ui) {
    let Some(preview) = &ui.st.picture_preview else { return };
    let c = ui.c;
    let mut area = ui.p.area().inset(16.0, 14.0);
    let mut head = area.cut_top(34.0);
    ui.icon_button(head.cut_right(34.0), g::CLOSE, tr("Close"), Act::Close);
    ui.text(tr("Picture preview"), head, 17.0, 600, c.text);
    area.cut_top(8.0);
    let mut foot = area.cut_bottom(36.0);
    area.cut_bottom(10.0);
    ui.p.fill(area, 12.0, c.well);
    ui.p.image_fit(&preview.bitmap, area.inset(6.0, 6.0), 1.0);
    let label = tr("Save a copy and edit");
    let width = (ui.p.measure(label, 13.0, 600) + 26.0).min(foot.w);
    ui.button(foot.cut_right(width), None, label, Kind::Normal, Act::SavePictureForSnipping);
    foot.cut_right(10.0);
    ui.text(tr("This picture is only in memory and has not been saved."), foot, 12.0, 400, c.dim);
}
