//! 持久化：~/Library/Application Support/Onspec/guides.json。
//! 参考线、固定标注、测量框按显示器 UUID 归属，拔掉的显示器上的也原样保留，接回来时重新出现。
//! 同一个文件里记住单位、工具栏位置和各个开关。

use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::i18n::LanguagePref;
use crate::model::annotation::{COLORS, WIDTHS};
use crate::model::grid::Grid;
use crate::model::guides::{GUIDE_COLORS, SavedGuide};
use crate::model::measure::{LengthScale, Unit};
use crate::platform::color::ColorFormat;
use crate::platform::export::ExportTarget;

const VERSION: u32 = 1;

/// 一个测量框，坐标是所在显示器内的逻辑点。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedRect {
    pub display: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// 固定的测距：光标点 `at` 与横、竖两个跨度。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedPin {
    pub display: String,
    pub at: (f32, f32),
    pub h: (f32, f32),
    pub v: (f32, f32),
}

/// 放大镜的位置模式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoupeMode {
    /// 跟着光标，避开光标和标签。
    #[default]
    Follow,
    /// 固定显示在工具栏旁边，不遮挡目标。
    Docked,
    Off,
}

impl LoupeMode {
    pub fn label(self) -> &'static str {
        match self {
            LoupeMode::Follow => crate::tr!("放大镜：跟随光标", "Magnifier: follows cursor"),
            LoupeMode::Docked => crate::tr!("放大镜：停靠在工具栏旁", "Magnifier: docked by toolbar"),
            LoupeMode::Off => crate::tr!("放大镜：关闭", "Magnifier: off"),
        }
    }
}

/// 界面偏好。缺字段或值不认识时用默认值。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub unit: Unit,
    pub snap: bool,
    pub loupe: LoupeMode,
    /// 放大镜打开时停靠在工具栏旁（而不是跟着光标）。关掉后也记着，再打开回到原来的位置。
    pub loupe_docked: bool,
    pub loupe_zoom: u8,
    pub guides_locked: bool,
    /// 在指针、设计稿叠加工具下按住 ⌥ 临时放线；关掉后 ⌥ 留给下面的应用。截图模式里不看这一项。
    pub option_guides: bool,
    /// 参考线的颜色（`guides::GUIDE_COLORS` 的序号）。
    pub guide_color: usize,
    /// 工具栏左上角（全局坐标，逻辑点）；None 表示还没放过，用默认位置。
    pub toolbar_at: Option<(f64, f64)>,
    pub toolbar_vertical: bool,
    pub toolbar_collapsed: bool,
    /// 用户隐藏了工具栏：重启也不显示，快捷键和 `onspec://` 链接不会让它出来；从菜单栏图标或再次打开 Onspec 调出。
    pub toolbar_hidden: bool,
    /// 用户调过的设置窗大小（宽、高，逻辑点）；None 表示没调过，用默认大小。
    pub settings_size: Option<(f64, f64)>,
    /// 手改写错时只丢网格这一项，不能连累整份设置。
    #[serde(deserialize_with = "lenient")]
    pub grid: Grid,
    /// 长度缩放系数（"75%"、"@2x"）。写错只丢这一项，回到不缩放。
    #[serde(deserialize_with = "lenient")]
    pub length_scale: LengthScale,
    /// 取色读数与复制的格式（⇧C 切换）。
    #[serde(deserialize_with = "lenient")]
    pub color_format: ColorFormat,
    /// 截图存到哪；写错时退回桌面。
    #[serde(deserialize_with = "lenient")]
    pub export: ExportTarget,
    /// 标注工具启动时的颜色、粗细（`annotation::COLORS`、`WIDTHS` 的序号）：在面板里换过就跟着变。
    pub annotate_color: usize,
    pub annotate_weight: usize,
    /// 截图自动挂到屏幕顶部的晾衣绳上。
    pub clothesline: bool,
    /// 晾衣绳收起，照片叠成一小沓。
    pub clothesline_folded: bool,
    /// 晾衣绳整个藏起来；截图照样往上挂，从设置里再打开。
    pub clothesline_hidden: bool,
    /// 用户拖到的位置；None 为默认位置（工具栏所在屏的顶部居中，让开工具栏）。
    pub clothesline_at: Option<LineAt>,
    /// 定时检查更新（只有编进了更新地址的构建才会联网）。
    pub check_updates: bool,
    /// 界面语言；写错时跟随系统。
    #[serde(deserialize_with = "lenient")]
    pub language: LanguagePref,
    /// 改过的全局快捷键：动作 id → `"ctrl+alt+KeyS"`，空串为停用；没写的用默认键（`shortcuts::ACTIONS`）。
    /// 整项写错时只丢这一项；单个键写错在 `shortcuts::Bindings::resolve` 里回落默认。
    #[serde(deserialize_with = "lenient")]
    pub hotkeys: std::collections::BTreeMap<String, String>,
}

/// 晾衣绳的位置：所在显示器，绳子正中的 x、绳头的 y（屏内逻辑点）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LineAt {
    pub display: String,
    pub x: f32,
    pub y: f32,
}

/// 叠加的一张设计稿或钉图：文件路径、所在显示器、左上角（逻辑点）、缩放（一个逻辑点几个图片像素）、透明度。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedDesign {
    pub path: PathBuf,
    pub display: String,
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub opacity: f32,
    pub visible: bool,
    pub difference: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            unit: Unit::Pt,
            snap: true,
            loupe: LoupeMode::Follow,
            loupe_docked: false,
            loupe_zoom: 16,
            guides_locked: false,
            option_guides: true,
            guide_color: 0,
            toolbar_at: None,
            toolbar_vertical: false,
            toolbar_collapsed: false,
            toolbar_hidden: false,
            settings_size: None,
            grid: Grid::Off,
            length_scale: LengthScale::default(),
            color_format: ColorFormat::Hex,
            export: ExportTarget::Desktop,
            annotate_color: 0,
            annotate_weight: 0,
            clothesline: true,
            clothesline_folded: false,
            clothesline_hidden: false,
            clothesline_at: None,
            check_updates: true,
            language: LanguagePref::System,
            hotkeys: std::collections::BTreeMap::new(),
        }
    }
}

impl Settings {
    pub fn loupe_on(&self) -> bool {
        self.loupe != LoupeMode::Off
    }

    /// 开 / 关放大镜：关的时候记下位置，开的时候回到原来的位置。
    pub fn set_loupe_on(&mut self, on: bool) {
        self.loupe = match (on, self.loupe_docked) {
            (false, _) => LoupeMode::Off,
            (true, true) => LoupeMode::Docked,
            (true, false) => LoupeMode::Follow,
        };
    }

    /// 换放大镜的位置；关着时只记下，不打开。
    pub fn set_loupe_docked(&mut self, docked: bool) {
        self.loupe_docked = docked;
        self.set_loupe_on(self.loupe_on());
    }
}

/// 按名字保存的一套参考线（只存线，不含测量框和固定标注）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedScheme {
    pub name: String,
    #[serde(default, deserialize_with = "lenient_items")]
    pub guides: Vec<SavedGuide>,
}

#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    /// 逐条宽松解析：一条坏了只丢这一条。
    #[serde(default, deserialize_with = "lenient_items")]
    guides: Vec<SavedGuide>,
    /// v3 写在顶层；v4 起以 `settings.unit` 为准，读旧文件时搬过去。
    #[serde(default, deserialize_with = "lenient", skip_serializing)]
    unit: Option<Unit>,
    #[serde(default, deserialize_with = "lenient_settings")]
    settings: Option<Settings>,
    #[serde(default, deserialize_with = "lenient_items")]
    boxes: Vec<SavedRect>,
    #[serde(default, deserialize_with = "lenient_items")]
    pins: Vec<SavedPin>,
    /// 只叠一张时写的；读旧文件时搬进 `designs`。
    #[serde(default, deserialize_with = "lenient", skip_serializing)]
    design: Option<SavedDesign>,
    /// 从后往前排。
    #[serde(default, deserialize_with = "lenient_items")]
    designs: Vec<SavedDesign>,
    /// 逐个宽松解析：一个方案坏了只丢这一个。
    #[serde(default, deserialize_with = "lenient_items")]
    schemes: Vec<SavedScheme>,
}

/// 单个字段解析失败（手改、更新版本写入了不认识的值）时回落到默认值，不能连累整份参考线。
pub(crate) fn lenient<'de, D: serde::Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// 设置逐个字段宽松解析：一个字段写错（手改、新版本才有的值）只让它回到 `Settings::default()` 里的值，
/// 不连累其他设置；改过的快捷键逐条解析，写坏的那条丢掉。
fn lenient_settings<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Settings>, D::Error> {
    use serde_json::{Map, Value};
    let Ok(Value::Object(input)) = Value::deserialize(d) else { return Ok(None) };
    let Ok(Value::Object(mut kept)) = serde_json::to_value(Settings::default()) else { return Ok(None) };
    for (key, mut value) in input {
        if key == "hotkeys"
            && let Value::Object(map) = value
        {
            value = Value::Object(map.into_iter().filter(|(_, v)| v.is_string()).collect::<Map<_, _>>());
        }
        let mut trial = kept.clone();
        trial.insert(key.clone(), value.clone());
        if serde_json::from_value::<Settings>(Value::Object(trial)).is_ok() {
            kept.insert(key, value);
        }
    }
    Ok(serde_json::from_value(Value::Object(kept)).ok())
}

fn lenient_items<'de, D: serde::Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    // 先整段读成 Value 再看是不是数组：直接按 Vec 读遇到对象会留下没读完的 `{`，让整份存档解析失败
    let serde_json::Value::Array(values) = serde_json::Value::deserialize(d)? else { return Ok(Vec::new()) };
    Ok(values.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
}

/// 读出来的全部持久化内容。`first_run` 表示还没有存档。
#[derive(Default)]
pub struct Saved {
    pub guides: Vec<SavedGuide>,
    pub settings: Settings,
    pub boxes: Vec<SavedRect>,
    pub pins: Vec<SavedPin>,
    pub designs: Vec<SavedDesign>,
    pub schemes: Vec<SavedScheme>,
    pub first_run: bool,
}

pub fn path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support/Onspec/guides.json"))
}

fn parse(text: &str) -> serde_json::Result<Saved> {
    let file: File = serde_json::from_str(text)?;
    let mut settings = file.settings.unwrap_or_default();
    // 加这一项之前的存档只有 `loupe`：停靠着的照样算停靠
    settings.loupe_docked |= settings.loupe == LoupeMode::Docked;
    if settings.annotate_color >= COLORS.len() {
        settings.annotate_color = 0;
    }
    if settings.guide_color >= GUIDE_COLORS.len() {
        settings.guide_color = 0;
    }
    if settings.annotate_weight >= WIDTHS.len() {
        settings.annotate_weight = 0;
    }
    if let Some(unit) = file.unit {
        settings.unit = unit;
    }
    Ok(Saved {
        guides: file.guides,
        settings,
        boxes: file.boxes,
        pins: file.pins,
        designs: file.design.into_iter().chain(file.designs).collect(),
        schemes: file.schemes,
        first_run: false,
    })
}

pub fn load() -> Saved {
    match path() {
        Some(path) => {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            load_from(&path, now)
        }
        None => Saved { first_run: true, ..Saved::default() },
    }
}

/// `now`（unix 秒）只用来给坏文件的备份起名。
fn load_from(path: &Path, now: u64) -> Saved {
    let problem = match std::fs::read_to_string(path) {
        Ok(text) => match parse(&text) {
            Ok(saved) => return saved,
            Err(err) => format!("损坏：{err}"), // i18n: 不翻（只进日志）
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Saved { first_run: true, ..Saved::default() };
        }
        // 文件在、但读不出来（不是 UTF-8、没有权限）：和损坏一样先挪开，不能当成第一次启动让接下来的保存盖掉
        Err(err) => format!("读不了：{err}"), // i18n: 不翻（只进日志）
    };
    // 启动后很快会写盘，先把坏文件挪开保留，免得被默认内容覆盖。
    // 名字带时间：再坏一次不会把上一份备份盖掉
    let bad = path.with_extension(format!("json.bad-{now}"));
    let kept = std::fs::rename(path, &bad).is_ok();
    log::warn!(
        "存档{problem}，已忽略{}：{}",
        if kept { format!("（原文件保留为 {}）", bad.display()) } else { String::new() },
        path.display()
    );
    Saved::default()
}

/// 先写同目录下的临时文件（文件名后面加 `.tmp`）、刷到盘上、再改名顶替：写到一半退出或断电，
/// `path` 要么还是旧内容要么是新内容，不会是空的或半截的。没成时不留临时文件。
pub fn write_atomic(path: &Path, contents: &str) -> std::io::Result<()> {
    let mut name = path.file_name().ok_or(std::io::ErrorKind::InvalidInput)?.to_os_string();
    name.push(".tmp");
    let tmp = path.with_file_name(name);
    let result = write_synced(&tmp, contents).and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn write_synced(path: &Path, contents: &str) -> std::io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    file.write_all(contents.as_bytes())?;
    // 不刷盘就改名的话，断电后改过名的文件可能是空的（macOS 上这里是 F_FULLFSYNC）
    file.sync_all()
}

/// 出错时最里层的原因（磁盘满、没有权限……）会上界面（见 `Ruler::save`），外面几层只进日志。
pub fn save(saved: &Saved) -> Result<()> {
    let path = path().context(crate::msg!("没有 HOME 环境变量", "HOME is not set"))?;
    if let Some(dir) = path.parent() {
        // i18n: 不翻（只进日志）
        std::fs::create_dir_all(dir).with_context(|| format!("创建目录 {}", dir.display()))?;
    }
    let file = File {
        version: VERSION,
        guides: saved.guides.clone(),
        unit: None,
        settings: Some(saved.settings.clone()),
        boxes: saved.boxes.clone(),
        pins: saved.pins.clone(),
        design: None,
        designs: saved.designs.clone(),
        schemes: saved.schemes.clone(),
    };
    let text = serde_json::to_string_pretty(&file)?;
    // i18n: 不翻（只进日志）
    write_atomic(&path, &text).with_context(|| format!("写入 {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUIDE: &str = r#"{"display":"d1","axis":"x","pos":10.0}"#;

    /// 只叠一张的旧版本写的是 `design`；新的逐张解析，坏一张只丢一张。
    #[test]
    fn a_single_design_from_an_older_version_is_kept() {
        let one = r#"{"path":"/a@2x.png","display":"d1","x":1.0,"y":2.0,"scale":2.0,"opacity":0.5,"visible":true,"difference":false}"#;
        let old = parse(&format!(r#"{{"version":1,"design":{one}}}"#)).unwrap();
        assert_eq!(old.designs.len(), 1);
        assert_eq!(old.designs[0].path, PathBuf::from("/a@2x.png"));
        let new = parse(&format!(r#"{{"version":1,"designs":[{one},{{"path":1}},{one}]}}"#)).unwrap();
        assert_eq!(new.designs.len(), 2);
    }

    #[test]
    fn corrupt_store_backups_do_not_overwrite_each_other() {
        let root = std::env::temp_dir().join(format!("onspec-store-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("guides.json");

        std::fs::write(&path, format!(r#"{{"version":1,"guides":[{GUIDE}"#)).unwrap();
        assert!(load_from(&path, 100).guides.is_empty());
        assert!(!path.exists(), "坏文件要挪开，免得被接下来的保存覆盖");
        let first = root.join("guides.json.bad-100");
        assert!(std::fs::read_to_string(&first).unwrap().contains(r#""display":"d1""#), "原内容留在备份里");

        // 又坏了一次（比如断电后的空文件）：上一份备份还在
        std::fs::write(&path, "").unwrap();
        load_from(&path, 200);
        assert!(std::fs::read_to_string(&first).unwrap().contains(r#""display":"d1""#), "第一份备份不能被盖掉");
        assert_eq!(std::fs::read_to_string(root.join("guides.json.bad-200")).unwrap(), "");

        // 读不出来的文件（不是 UTF-8）也是挪开留着，不当成第一次启动
        std::fs::write(&path, b"{\"guides\":\xff").unwrap();
        assert!(!load_from(&path, 300).first_run);
        assert_eq!(std::fs::read(root.join("guides.json.bad-300")).unwrap(), b"{\"guides\":\xff");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn write_atomic_replaces_content_and_leaves_no_tmp() {
        let root = std::env::temp_dir().join(format!("onspec-store-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let names = || -> Vec<String> {
            let mut names: Vec<_> =
                std::fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        };
        // 临时文件名从完整文件名推出来，不认 guides.json 这个名字
        for name in ["guides.json", "other.json"] {
            let path = root.join(name);
            write_atomic(&path, "old").unwrap();
            write_atomic(&path, "new").unwrap();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
        }
        assert_eq!(names(), ["guides.json", "other.json"], "不留临时文件");

        // 写不成（目录不存在）：报错，原有文件不动，也不留临时文件
        assert!(write_atomic(&root.join("missing/guides.json"), "x").is_err());
        assert_eq!(names(), ["guides.json", "other.json"]);
        assert_eq!(std::fs::read_to_string(root.join("guides.json")).unwrap(), "new");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unknown_or_missing_unit_keeps_guides() {
        let unknown = parse(&format!(r#"{{"version":1,"guides":[{GUIDE}],"unit":"furlong"}}"#)).unwrap();
        assert_eq!((unknown.guides.len(), unknown.settings.unit), (1, Unit::Pt));
        let old = parse(&format!(r#"{{"version":1,"guides":[{GUIDE}]}}"#)).unwrap();
        assert_eq!((old.guides.len(), old.settings.unit), (1, Unit::Pt));
    }

    #[test]
    fn v3_top_level_unit_moves_into_settings() {
        let v3 = parse(r#"{"version":1,"guides":[],"unit":"mm"}"#).unwrap();
        assert_eq!(v3.settings.unit, Unit::Mm);
    }

    #[test]
    fn broken_settings_fall_back_without_losing_guides() {
        let text = format!(r#"{{"version":1,"guides":[{GUIDE}],"settings":{{"loupe_zoom":"big"}},"boxes":7}}"#);
        let saved = parse(&text).unwrap();
        assert_eq!(saved.guides.len(), 1);
        assert_eq!(saved.settings, Settings::default());
        assert!(saved.boxes.is_empty());
    }

    #[test]
    fn one_bad_guide_only_drops_itself() {
        let text = format!(r#"{{"version":1,"guides":[{GUIDE},{{"display":"d1","axis":"z","pos":1}}]}}"#);
        assert_eq!(parse(&text).unwrap().guides.len(), 1);
    }

    #[test]
    fn bad_grid_only_drops_grid() {
        let text =
            r#"{"version":1,"guides":[],"settings":{"toolbar_vertical":true,"grid":{"kind":"square","spacing":"8"}}}"#;
        let saved = parse(text).unwrap();
        assert!(saved.settings.toolbar_vertical, "网格写错不能连累其他设置");
        assert_eq!(saved.settings.grid, Grid::Off);
    }

    #[test]
    fn length_scale_is_lenient_and_isolated() {
        let ok = parse(r#"{"version":1,"guides":[],"settings":{"length_scale":" 75 % "}}"#).unwrap();
        assert_eq!(ok.settings.length_scale, LengthScale::Percent(75.0));
        let bad =
            parse(r#"{"version":1,"guides":[],"settings":{"toolbar_vertical":true,"length_scale":0.75}}"#).unwrap();
        assert!(bad.settings.toolbar_vertical, "缩放写错不能连累其他设置");
        assert_eq!(bad.settings.length_scale, LengthScale::default());
        let old = parse(r#"{"version":1,"guides":[],"settings":{"unit":"px"}}"#).unwrap();
        assert_eq!(old.settings.length_scale, LengthScale::default(), "旧存档没有这项：不缩放");
    }

    #[test]
    fn guide_color_and_option_switch_round_trip_and_old_files_keep_the_defaults() {
        let settings = Settings { guide_color: 2, option_guides: false, ..Settings::default() };
        let text = serde_json::json!({ "version": 1, "settings": settings }).to_string();
        assert_eq!(parse(&text).unwrap().settings, settings);
        let old = parse(r#"{"version":1,"settings":{"snap":false}}"#).unwrap().settings;
        assert_eq!((old.guide_color, old.option_guides), (0, true));
        let bad = parse(r#"{"version":1,"settings":{"guide_color":99}}"#).unwrap().settings;
        assert_eq!(bad.guide_color, 0, "越界的回到默认，画线时才不会崩");
    }

    #[test]
    fn settings_window_size_round_trips_and_bad_value_only_drops_itself() {
        let settings = Settings { settings_size: Some((900.0, 700.5)), snap: false, ..Settings::default() };
        let text = serde_json::json!({ "version": 1, "settings": settings }).to_string();
        assert_eq!(parse(&text).unwrap().settings, settings);
        let bad = parse(r#"{"version":1,"settings":{"snap":false,"settings_size":"big"}}"#).unwrap().settings;
        assert_eq!((bad.snap, bad.settings_size), (false, None));
    }

    #[test]
    fn clothesline_position_round_trips_and_bad_value_only_drops_itself() {
        let at = LineAt { display: "A".into(), x: 300.5, y: 420.0 };
        let settings = Settings { clothesline_at: Some(at), clothesline_hidden: true, ..Settings::default() };
        let text = serde_json::json!({ "version": 1, "settings": settings }).to_string();
        assert_eq!(parse(&text).unwrap().settings, settings);
        let bad = r#"{"version":1,"settings":{"clothesline_hidden":true,"clothesline_at":{"x":1}}}"#;
        let settings = parse(bad).unwrap().settings;
        assert_eq!((settings.clothesline_hidden, settings.clothesline_at), (true, None));
    }

    #[test]
    fn color_format_round_trips_and_bad_value_only_drops_itself() {
        let saved = parse(r#"{"version":1,"settings":{"color_format":"swiftui"}}"#).unwrap();
        assert_eq!(saved.settings.color_format, ColorFormat::SwiftUi);
        let bad = parse(r#"{"version":1,"settings":{"toolbar_vertical":true,"color_format":"cmyk"}}"#).unwrap();
        assert!(bad.settings.toolbar_vertical, "格式写错不能连累其他设置");
        assert_eq!(bad.settings.color_format, ColorFormat::Hex);
        let text =
            serde_json::to_string(&Settings { color_format: ColorFormat::Compose, ..Settings::default() }).unwrap();
        assert!(text.contains(r#""color_format":"compose""#), "{text}");
    }

    #[test]
    fn schemes_are_optional_and_one_bad_scheme_only_drops_itself() {
        let old = parse(&format!(r#"{{"version":1,"guides":[{GUIDE}]}}"#)).unwrap();
        assert!(old.schemes.is_empty(), "旧存档没有方案");
        let text = format!(
            r#"{{"version":1,"guides":[],"schemes":[{{"name":"a","guides":[{GUIDE},{{"axis":"q"}}]}},{{"name":3}},{{"name":"b"}}]}}"#
        );
        let saved = parse(&text).unwrap();
        let names: Vec<_> = saved.schemes.iter().map(|s| (s.name.as_str(), s.guides.len())).collect();
        assert_eq!(names, vec![("a", 1), ("b", 0)]);
        let broken = parse(&format!(r#"{{"version":1,"guides":[{GUIDE}],"schemes":"x"}}"#)).unwrap();
        assert_eq!((broken.guides.len(), broken.schemes.len()), (1, 0), "方案字段整个写坏也不连累参考线");
    }

    #[test]
    fn bad_export_target_only_drops_itself() {
        let text = r#"{"version":1,"guides":[],"settings":{"snap":false,"export":{"kind":"folder"}}}"#;
        let saved = parse(text).unwrap();
        assert!(!saved.settings.snap, "截图位置写错不能连累其他设置");
        assert_eq!(saved.settings.export, ExportTarget::Desktop);
    }

    #[test]
    fn one_bad_setting_only_drops_itself() {
        let text = r#"{"version":1,"settings":{"unit":"cm","snap":"yes","toolbar_vertical":true,"loupe":"docked",
            "hotkeys":{"capture":"ctrl+alt+KeyX","toggle":3}}}"#;
        let saved = parse(text).unwrap();
        assert_eq!(saved.settings.unit, Unit::Pt, "写错的字段回默认");
        assert!(saved.settings.snap, "写错的布尔值回到设置的默认值，不是 false");
        assert!(saved.settings.toolbar_vertical, "其他字段保留");
        assert_eq!(saved.settings.loupe, LoupeMode::Docked);
        let keys: Vec<_> = saved.settings.hotkeys.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_eq!(keys, [("capture", "ctrl+alt+KeyX")], "改过的快捷键只丢写坏的那一条");
    }

    #[test]
    fn one_bad_box_or_pin_only_drops_itself() {
        let text = r#"{"version":1,
            "boxes":[{"display":"d","x":1,"y":2,"w":3,"h":4},{"display":"d","x":"bad"}],
            "pins":[{"display":"d","at":[1,2],"h":[0,5],"v":[0,6]},{"display":"d"}]}"#;
        let saved = parse(text).unwrap();
        assert_eq!((saved.boxes.len(), saved.pins.len()), (1, 1));
        // 整个字段写成对象：只丢这一项，参考线照常读出
        let text = format!(r#"{{"version":1,"guides":[{GUIDE}],"boxes":{{"a":1}},"schemes":{{"b":2}}}}"#);
        let saved = parse(&text).unwrap();
        assert_eq!((saved.guides.len(), saved.boxes.len(), saved.schemes.len()), (1, 0, 0));
    }

    #[test]
    fn partial_settings_keep_other_defaults() {
        let saved =
            parse(r#"{"version":1,"guides":[],"settings":{"loupe":"docked","toolbar_vertical":true}}"#).unwrap();
        assert_eq!(saved.settings.loupe, LoupeMode::Docked);
        assert!(saved.settings.toolbar_vertical);
        assert!(saved.settings.snap, "没写的字段取默认值");
        assert_eq!(saved.settings.loupe_zoom, 16);
    }
}
