//! 运行时生成的图（设计稿、差异图、冻结的截屏）：和界面框架无关的像素数据。
//! 每份内容一个 `ImageId`，内容变了就换新 id；界面层按 id 缓存转好的纹理。

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImageId(pub u64);

impl ImageId {
    /// 新的 id，进程内不重复。
    pub fn fresh() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// 直通（非预乘）RGBA，逐行排列，每像素 4 字节。
#[derive(Clone)]
pub struct Rgba {
    pub w: u32,
    pub h: u32,
    pub px: Arc<[u8]>,
}

impl Rgba {
    /// (x, y) 处的像素；越界时 None。
    pub fn get(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.w || y >= self.h {
            return None;
        }
        let at = (y as usize * self.w as usize + x as usize) * 4;
        self.px.get(at..at + 4).map(|p| [p[0], p[1], p[2], p[3]])
    }
}

/// 只比尺寸和像素；同一份数据（共享的 `Arc`）不逐字节比。
impl PartialEq for Rgba {
    fn eq(&self, other: &Self) -> bool {
        (self.w, self.h) == (other.w, other.h) && (Arc::ptr_eq(&self.px, &other.px) || self.px == other.px)
    }
}

/// 不打印像素（动辄几十 MB）。
impl fmt::Debug for Rgba {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Rgba({}×{})", self.w, self.h)
    }
}

/// 一张图：内容和它的 id。id 唯一对应内容，比较只看 id。
#[derive(Clone, Debug)]
pub struct Image {
    pub id: ImageId,
    pub rgba: Rgba,
}

impl Image {
    pub fn new(rgba: Rgba) -> Self {
        Self { id: ImageId::fresh(), rgba }
    }
}

impl PartialEq for Image {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
