//! 参考线方案：把当前参考线按名字存下来，之后切换、覆盖、删除。只存参考线（含窗口绑定），
//! 不存测量框和固定标注——方案是可复用的「骨架」，测量结果跟具体界面走。
//! 切换会整体替换当前参考线（⌘Z 可撤销）；方案里的显示器现在没接上时，那些线放到光标所在的屏上。

use super::Ruler;
use super::guide_ops::{Ask, guides_word};
use crate::i18n::T;
use crate::model::guides::{Guides, SavedGuide};
use crate::model::store::SavedScheme;

/// 方案里的线所在的显示器现在不在（换了显示器、拔掉了外接屏）时，改放到 `fallback` 上。
pub fn remap(guides: Vec<SavedGuide>, present: &[&str], fallback: &str) -> Vec<SavedGuide> {
    guides
        .into_iter()
        .map(
            |g| {
                if present.contains(&g.display.as_str()) { g } else { SavedGuide { display: fallback.to_owned(), ..g } }
            },
        )
        .collect()
}

/// 线放到别的屏上后可能落在屏外（2500pt 的线放进 1512pt 宽的屏）：夹回屏内（离边 1pt，正好在边上画不出来），
/// 免得看不见也选不中。
pub fn clamp_into(guides: Vec<SavedGuide>, sizes: &[(&str, (f32, f32))]) -> Vec<SavedGuide> {
    guides
        .into_iter()
        .map(|g| {
            let Some(&(_, (w, h))) = sizes.iter().find(|(key, _)| *key == g.display) else { return g };
            let limit = if g.axis == crate::model::guides::Axis::Vertical { w } else { h };
            SavedGuide { pos: g.pos.clamp(0.0, (limit - 1.0).max(0.0)), ..g }
        })
        .collect()
}

/// 下一个方案的序号：从当前方案的下一个开始，没有当前方案时从第一个开始。
pub fn next_index(names: &[&str], current: Option<&str>) -> Option<usize> {
    if names.is_empty() {
        return None;
    }
    let at = current.and_then(|c| names.iter().position(|n| *n == c));
    Some(at.map_or(0, |i| (i + 1) % names.len()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SchemeAction {
    Save,
    Switch,
    Delete,
    Cancel,
}

/// 方案框的按钮（文字、点了做什么）。按序号分派，不看文字：文字随界面语言变。
/// 还没有方案时只有「保存 / 取消」。第一个是默认、最后一个是取消（`Ask` 的约定）。
fn scheme_buttons(has_schemes: bool) -> Vec<(T, SchemeAction)> {
    let save = (T::new("保存", "Save"), SchemeAction::Save);
    let cancel = (T::new("取消", "Cancel"), SchemeAction::Cancel);
    if has_schemes {
        vec![
            save,
            (T::new("切换", "Switch"), SchemeAction::Switch),
            (T::new("删除", "Delete"), SchemeAction::Delete),
            cancel,
        ]
    } else {
        vec![save, cancel]
    }
}

impl Ruler {
    /// ⌃⌥N：方案框。输入名字保存当前参考线（同名覆盖），或选一个已有的切换 / 删除。
    pub(super) fn open_schemes(&mut self) {
        let schemes = &self.guide_ops.schemes;
        let names: Vec<String> = schemes.iter().map(|s| s.name.clone()).collect();
        let count = self.guides.all().count();
        let guides = guides_word(count);
        let info = if names.is_empty() {
            crate::trf!(
                "给当前 {count} 条{guides}起个名字保存，之后可以一键切换回来（只存参考线，不含测量框）。",
                "Name the current {count} {guides} to save as a guide set you can switch back to in one step \
                 (only guides are saved, not measurement boxes)."
            )
        } else {
            let list: Vec<String> =
                schemes.iter().map(|s| crate::trf!("{}（{} 条）", "{} ({})", s.name, s.guides.len())).collect();
            crate::trf!(
                "已有：{}\n输入名字点「保存」存下当前 {count} 条{guides}（同名覆盖）；从下拉里选一个可以切换或删除。⌃⌥⇧N 按顺序切换。",
                "Guide sets: {}\nEnter a name and click Save to store the current {count} {guides} (same name overwrites); \
                 pick one from the list to switch to it or delete it. ⌃⌥⇧N cycles through them.",
                list.join(crate::tr!("、", ", "))
            )
        };
        let buttons = scheme_buttons(!names.is_empty());
        let ask = Ask {
            field: crate::platform::mac::PromptField::Line,
            title: crate::tr!("参考线方案", "Guide Sets").into(),
            info,
            default: self.guide_ops.scheme.clone().unwrap_or_default(),
            choices: names,
            buttons: buttons.iter().map(|(label, _)| label.get()).collect(),
        };
        self.ask(ask, move |r, button, text| {
            let name = text.trim();
            if name.is_empty() {
                return r.toast(crate::tr!("方案名不能为空", "Enter a name for the guide set"));
            }
            match buttons[button].1 {
                SchemeAction::Save if r.overwrites_other_scheme(name) => r.confirm_overwrite_scheme(name.to_owned()),
                SchemeAction::Save => r.save_scheme(name),
                SchemeAction::Switch => r.switch_scheme(name),
                SchemeAction::Delete => r.delete_scheme(name),
                // 取消不会回调到这里（见 `Ruler::ask`）
                SchemeAction::Cancel => {}
            }
        });
    }

    /// 保存会覆盖另一个已有方案（不是正在用的这个）：多半是从下拉里选了想切换，却按了 Return。
    fn overwrites_other_scheme(&self, name: &str) -> bool {
        self.guide_ops.scheme.as_deref() != Some(name) && self.guide_ops.schemes.iter().any(|s| s.name == name)
    }

    /// 方案不进撤销历史，覆盖前确认；顺带给出切换，免得再开一次方案框。
    /// 默认按钮（Return）是切换：连按两次 Return 不能覆盖掉方案，切换错了还能 ⌘Z。
    fn confirm_overwrite_scheme(&mut self, name: String) {
        let ask = Ask {
            field: crate::platform::mac::PromptField::None,
            title: crate::trf!("覆盖方案「{}」？", "Replace the guide set \u{201c}{}\u{201d}?", name),
            info: crate::tr!(
                "点「覆盖」会用当前的参考线替换它，不能撤销；「切换到它」换成这个方案的参考线（可以 ⌘Z）。",
                "Replace swaps its guides for the current ones and can't be undone; \
                 Switch to It loads that set instead (⌘Z undoes)."
            )
            .into(),
            default: String::new(),
            choices: Vec::new(),
            buttons: vec![
                crate::tr!("切换到它", "Switch to It"),
                crate::tr!("覆盖", "Replace"),
                crate::tr!("取消", "Cancel"),
            ],
        };
        self.ask(ask, move |r, button, _| match button {
            0 => r.switch_scheme(&name),
            1 => r.save_scheme(&name),
            _ => {}
        });
    }

    fn save_scheme(&mut self, name: &str) {
        let guides = self.guides.to_saved();
        if guides.is_empty() {
            return self.toast(crate::tr!("现在没有参考线，没什么可保存", "There are no guides to save"));
        }
        let count = guides.len();
        let scheme = SavedScheme { name: name.to_owned(), guides };
        let schemes = &mut self.guide_ops.schemes;
        let replaced = match schemes.iter_mut().find(|s| s.name == name) {
            Some(old) => {
                *old = scheme;
                true
            }
            None => {
                schemes.push(scheme);
                false
            }
        };
        self.guide_ops.scheme = Some(name.to_owned());
        self.mark_dirty();
        log::info!("保存参考线方案「{name}」：{count} 条");
        let guides = guides_word(count);
        self.toast(if replaced {
            crate::trf!("已覆盖方案「{name}」（{count} 条{guides}）", "Replaced guide set “{name}” ({count} {guides})")
        } else {
            crate::trf!("已保存方案「{name}」（{count} 条{guides}）", "Saved guide set “{name}” ({count} {guides})")
        });
    }

    fn switch_scheme(&mut self, name: &str) {
        match self.guide_ops.schemes.iter().position(|s| s.name == name) {
            Some(i) => self.apply_scheme(i),
            None => self.toast(crate::trf!(
                "没有叫「{name}」的方案；要存下当前参考线请点「保存」",
                "No guide set named “{name}”. To store the current guides, click Save"
            )),
        }
    }

    fn delete_scheme(&mut self, name: &str) {
        let before = self.guide_ops.schemes.len();
        self.guide_ops.schemes.retain(|s| s.name != name);
        if self.guide_ops.schemes.len() == before {
            return self.toast(crate::trf!("没有叫「{name}」的方案", "No guide set named “{name}”"));
        }
        if self.guide_ops.scheme.as_deref() == Some(name) {
            self.guide_ops.scheme = None;
        }
        self.mark_dirty();
        self.toast(crate::trf!(
            "已删除方案「{name}」（当前的参考线不受影响）",
            "Deleted guide set “{name}” (current guides are unchanged)"
        ));
    }

    /// ⌃⌥⇧N：按顺序切到下一个方案。
    pub(super) fn next_scheme(&mut self) {
        let names: Vec<&str> = self.guide_ops.schemes.iter().map(|s| s.name.as_str()).collect();
        match next_index(&names, self.guide_ops.scheme.as_deref()) {
            Some(i) => self.apply_scheme(i),
            None => self.toast(crate::tr!(
                "还没有参考线方案：⌃⌥N 把当前参考线存成方案",
                "No guide sets yet. Press ⌃⌥N to save the current guides as one"
            )),
        }
    }

    fn apply_scheme(&mut self, index: usize) {
        // 锁定的意思是「线不被改动」：整体替换也不行
        if self.settings.guides_locked {
            self.toast(crate::tr!(
                "参考线已锁定，先在工具栏解锁再切换方案",
                "Guides are locked. Unlock them in the toolbar before switching guide sets"
            ));
            return;
        }
        let scheme = self.guide_ops.schemes[index].clone();
        let present: Vec<&str> = self.screens.iter().map(|s| s.key.as_str()).collect();
        let fallback = self.pointer.map_or(0, |p| p.screen);
        let Some(fallback) = self.screens.get(fallback).map(|s| s.key.clone()) else { return };
        let sizes: Vec<(&str, (f32, f32))> = self.screens.iter().map(|s| (s.key.as_str(), s.size())).collect();
        let guides = clamp_into(remap(scheme.guides, &present, &fallback), &sizes);
        self.end_drag();
        self.checkpoint();
        self.guides = Guides::from_saved(guides);
        self.selected = None;
        self.hover = None;
        self.analysis = None;
        self.guide_ops.scheme = Some(scheme.name.clone());
        self.guide_ops.restart_rematch();
        self.mark_dirty();
        self.touch();
        log::info!("切换到参考线方案「{}」：{} 条", scheme.name, self.guides.all().count());
        let count = self.guides.all().count();
        self.toast(crate::trf!(
            "方案「{}」：{count} 条{}（⌘Z 撤销）",
            "Guide set “{}”: {count} {} (⌘Z to undo)",
            scheme.name,
            guides_word(count)
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::guides::Axis;

    fn guide(display: &str, pos: f32) -> SavedGuide {
        SavedGuide { display: display.into(), axis: Axis::Vertical, pos, window: None, gap_at: None }
    }

    fn take_reply(r: &mut Ruler) -> crate::host::Reply {
        let mut asks = r.take_effects().into_iter().filter_map(|e| match e {
            crate::host::Effect::Ask { reply, .. } => Some(reply),
            _ => None,
        });
        asks.next().expect("弹了对话框")
    }

    #[test]
    fn saving_over_another_scheme_asks_first() {
        let setup = || {
            let saved = crate::model::store::Saved {
                schemes: vec![SavedScheme { name: "B".into(), guides: vec![guide("d", 5.0)] }],
                ..Default::default()
            };
            let mut r = Ruler::new(saved, None);
            let frame = crate::platform::mac::Rect { x: 0.0, y: 0.0, w: 1512.0, h: 982.0 };
            r.screens.push(crate::ruler::Screen::for_test("d", frame, 2.0));
            r.guides.add("d", Axis::Vertical, 100.0);
            r.open_schemes();
            let reply = take_reply(&mut r);
            r.dialog_answered(Some((0, "B".into())), reply); // 在方案框里按 Return（保存）
            r
        };
        let scheme_pos = |r: &Ruler| r.guide_ops.schemes[0].guides[0].pos;
        let current_pos = |r: &Ruler| r.guides.to_saved()[0].pos;

        let mut r = setup();
        assert_eq!(scheme_pos(&r), 5.0, "覆盖别的已有方案前先确认");
        let reply = take_reply(&mut r);
        r.dialog_answered(Some((0, String::new())), reply); // 再按一次 Return：默认是切换
        assert_eq!((scheme_pos(&r), current_pos(&r)), (5.0, 5.0), "连按 Return 只是切换，方案没被覆盖");

        let mut r = setup();
        let reply = take_reply(&mut r);
        r.dialog_answered(Some((1, String::new())), reply); // 点「覆盖」
        assert_eq!(scheme_pos(&r), 100.0);
    }

    #[test]
    fn missing_displays_fall_back_to_current_screen() {
        let out = remap(vec![guide("A", 1.0), guide("B", 2.0), guide("C", 3.0)], &["A", "D"], "D");
        let displays: Vec<_> = out.iter().map(|g| (g.display.as_str(), g.pos)).collect();
        assert_eq!(displays, vec![("A", 1.0), ("D", 2.0), ("D", 3.0)]);
    }

    #[test]
    fn next_index_cycles_from_current() {
        let names = ["a", "b", "c"];
        assert_eq!(next_index(&names, None), Some(0));
        assert_eq!(next_index(&names, Some("a")), Some(1));
        assert_eq!(next_index(&names, Some("c")), Some(0), "最后一个之后回到第一个");
        assert_eq!(next_index(&names, Some("gone")), Some(0), "当前方案被删了从头开始");
        assert_eq!(next_index(&[], Some("a")), None);
    }

    #[test]
    fn scheme_buttons_do_what_their_label_says_in_both_languages() {
        use crate::i18n::Lang;
        use SchemeAction::*;
        for lang in [Lang::Zh, Lang::En] {
            let shown = |has| -> Vec<(&str, SchemeAction)> {
                scheme_buttons(has).into_iter().map(|(label, action)| (label.in_lang(lang), action)).collect()
            };
            let expected_zh = vec![("保存", Save), ("切换", Switch), ("删除", Delete), ("取消", Cancel)];
            let expected_en = vec![("Save", Save), ("Switch", Switch), ("Delete", Delete), ("Cancel", Cancel)];
            let full = if lang == Lang::Zh { expected_zh } else { expected_en };
            assert_eq!(shown(true), full, "有方案：第 2 个按钮是切换，第 3 个是删除");
            assert_eq!(shown(false), vec![full[0], full[3]], "没有方案：只有保存和取消，第 2 个按钮是取消不是切换");
        }
    }

    #[test]
    fn guides_moved_to_a_smaller_screen_are_clamped() {
        let g = |axis, pos| SavedGuide { display: "a".into(), axis, pos, window: None, gap_at: None };
        let out = clamp_into(vec![g(Axis::Vertical, 2500.0), g(Axis::Horizontal, -3.0)], &[("a", (1512.0, 982.0))]);
        assert_eq!(out.iter().map(|g| g.pos).collect::<Vec<_>>(), vec![1511.0, 0.0]);
    }
}
