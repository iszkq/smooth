//! A live view of Win+V. Windows owns the records; nothing here writes a file or enables history.
use crate::image::{self, Pixels};
use crate::{util, Post};
use windows::ApplicationModel::DataTransfer::{Clipboard, ClipboardHistoryItem, ClipboardHistoryItemsResultStatus as Status, DataPackageView, SetHistoryItemAsContentStatus, StandardDataFormats};
use windows::Foundation::EventHandler;
use windows::Storage::Streams::DataReader;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unavailable {
    Disabled,
    Denied,
}

pub struct Item {
    pub handle: Option<ClipboardHistoryItem>,
    pub id: String,
    pub text: Option<String>,
    pub image: bool,
    pub preview: Option<Pixels>,
}

impl Item {
    fn read(handle: ClipboardHistoryItem, id: String) -> Self {
        let Ok(content) = handle.Content() else { return Self { handle: Some(handle), id, text: None, image: false, preview: None } };
        let has = |f| content.Contains(&f).unwrap_or(false);
        let image = StandardDataFormats::Bitmap().is_ok_and(has);
        let text = StandardDataFormats::Text()
            .is_ok_and(has)
            .then(|| {
                let text = content.GetTextAsync().ok()?.join().ok()?.to_string();
                // Only a label to display and filter. Selecting the item uses the full native record.
                Some(text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(2048).collect())
            })
            .flatten();
        let preview = image.then(|| thumbnail(&content)).flatten();
        Self { handle: Some(handle), id, text, image, preview }
    }

    /// An explicit edit uses the full bitmap, not the displayed thumbnail or current clipboard contents.
    pub fn picture(item: &ClipboardHistoryItem) -> Option<Pixels> {
        image::decode(&bitmap_bytes(&item.Content().ok()?)?, 0).ok()
    }

    pub fn select(&self) -> bool {
        self.handle.as_ref().is_some_and(|item| Clipboard::SetHistoryItemAsContent(item).is_ok_and(|s| s == SetHistoryItemAsContentStatus::Success))
    }

    pub fn delete(&self) -> bool {
        self.handle.as_ref().is_some_and(|item| Clipboard::DeleteItemFromHistory(item).unwrap_or(false))
    }
}

fn thumbnail(content: &DataPackageView) -> Option<Pixels> {
    image::decode(&bitmap_bytes(content)?, 144).ok()
}

fn bitmap_bytes(content: &DataPackageView) -> Option<Vec<u8>> {
    let source = content.GetBitmapAsync().ok()?.join().ok()?.OpenReadAsync().ok()?.join().ok()?;
    let size = u32::try_from(source.Size().ok()?).ok()?.min(8 * 1024 * 1024 + 1);
    if size == 0 || size > 8 * 1024 * 1024 {
        return None;
    }
    let reader = DataReader::CreateDataReader(&source.GetInputStreamAt(0).ok()?).ok()?;
    if reader.LoadAsync(size).ok()?.join().ok()? != size {
        return None;
    }
    let mut bytes = vec![0; size as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    Some(bytes)
}

/// `None` means Windows still has the exact same ordered set of item IDs.
pub type Snapshot = Result<Option<Vec<Item>>, Unavailable>;

/// Start the WinRT request on the focused UI thread. Wait and decode previews off it.
pub fn read(shown_ids: Option<Vec<String>>, done: impl FnOnce(Snapshot) + Send + 'static) {
    if matches!(Clipboard::IsHistoryEnabled(), Ok(false)) {
        return done(Err(Unavailable::Disabled));
    }
    let Ok(request) = Clipboard::GetHistoryItemsAsync() else { return done(Err(Unavailable::Denied)) };
    util::thread("Windows clipboard history", move || {
        done(request.join().map_err(|_| Unavailable::Denied).and_then(|result| match result.Status() {
            Ok(Status::Success) => result.Items().map_err(|_| Unavailable::Denied).map(|items| {
                let items: Vec<_> = items.into_iter().filter_map(|item| Some((item.Id().ok()?.to_string(), item))).collect();
                if shown_ids.as_ref().is_some_and(|ids| ids.iter().eq(items.iter().map(|(id, _)| id))) {
                    return None;
                }
                Some(items.into_iter().map(|(id, item)| Item::read(item, id)).collect())
            }),
            Ok(Status::ClipboardHistoryDisabled) => Err(Unavailable::Disabled),
            _ => Err(Unavailable::Denied),
        }));
    });
}

/// Windows applies the same pinned-item exception as Win+V's Clear all.
pub fn clear() -> bool {
    Clipboard::ClearHistory().unwrap_or(false)
}

pub struct Watch {
    changed: Option<i64>,
    enabled: Option<i64>,
}
impl Watch {
    pub fn new(post: Post<()>) -> Self {
        let changed = {
            let post = post.clone();
            Clipboard::HistoryChanged(&EventHandler::new(move |_, _| {
                post(());
                Ok(())
            }))
            .ok()
        };
        let enabled = Clipboard::HistoryEnabledChanged(&EventHandler::new(move |_, _| {
            post(());
            Ok(())
        }))
        .ok();
        Self { changed, enabled }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(token) = self.changed.take() {
            let _ = Clipboard::RemoveHistoryChanged(token);
        }
        if let Some(token) = self.enabled.take() {
            let _ = Clipboard::RemoveHistoryEnabledChanged(token);
        }
    }
}
