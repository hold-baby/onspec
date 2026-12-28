//! 后台线程和绳子之间：截图线程拿着一张 `Ticket`，先交画面（照片这时起飞），再交存好的文件；
//! 中途失败、任务作废时它自己报「没了」，空相纸不会一直挂着。

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::SystemTime;

use super::card::{self, Developed};
use crate::model::design;
use crate::model::images::{ImageId, Rgba};
use crate::platform::export::{self, Shot};

pub(super) enum News {
    /// 画面有了，缩略图也做好了；`big` 是飞的时候画的原图。
    Developed { id: ImageId, size: (f32, f32), scale: f32, big: Option<Rgba>, developed: Developed },
    /// 文件存好了：可以点开了。
    Stored { id: ImageId, path: PathBuf },
    /// 没截成，或没存成。
    Lost(ImageId),
    /// 启动时从目录里读回来的。
    Restored { path: PathBuf, size: (f32, f32), scale: f32, developed: Developed, hung_at: SystemTime },
}

/// 一次截图往绳上挂的凭据：跟着截图任务走，最后由后台线程用掉。
pub(in crate::ruler) struct Ticket {
    id: ImageId,
    tx: mpsc::Sender<News>,
    stored: bool,
}

impl Ticket {
    pub(super) fn new(id: ImageId, tx: mpsc::Sender<News>) -> Self {
        Self { id, tx, stored: false }
    }

    /// 截到了：做缩略图，让照片起飞。编码 PNG 要上百毫秒，不等它。
    pub(in crate::ruler) fn develop(&self, shot: &Shot, scale: f32) {
        let (w, h) = (shot.w as u32, shot.h as u32);
        let Some(developed) = card::develop(w, h, &shot.rgba, scale) else { return };
        let big = card::flight_picture(w, h, &shot.rgba);
        let _ = self.tx.send(News::Developed { id: self.id, size: points(w, h, scale), scale, big, developed });
    }

    /// 存一份。`pin` 是同一张图在 pins 目录里的文件（钉图），挂的那份用同一个名字，点开时不会再多存一份。
    pub(in crate::ruler) fn store(mut self, png: &[u8], scale: f32, pin: Option<&Path>) {
        match export::store_hung(png, scale, pin) {
            Ok(path) => {
                self.stored = true;
                let _ = self.tx.send(News::Stored { id: self.id, path });
            }
            Err(err) => log::warn!("截图没挂上：{err:#}", err = crate::i18n::Zh(&err)),
        }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        if !self.stored {
            let _ = self.tx.send(News::Lost(self.id));
        }
    }
}

fn points(w: u32, h: u32, scale: f32) -> (f32, f32) {
    (w as f32 / scale, h as f32 / scale)
}

/// 启动时：把上次挂着的图一张张读出来。读不了的跳过。
pub(super) fn restore(tx: mpsc::Sender<News>) {
    std::thread::spawn(move || {
        for (path, hung_at) in export::hung() {
            let Ok(image) = design::load(&path) else { continue };
            let scale = design::scale_from_name(&path).unwrap_or(1.0);
            let (w, h) = image.dimensions();
            let Some(developed) = card::develop(w, h, image.as_raw(), scale) else { continue };
            if tx.send(News::Restored { path, size: points(w, h, scale), scale, developed, hung_at }).is_err() {
                return;
            }
        }
    });
}
