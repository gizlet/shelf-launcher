//! Bilingual localization (English & Simplified Chinese) plus upstream ZyperOS
//! attribution and legal notice copy.
//!
//! SPDX-License-Identifier: GPL-3.0-only

use crate::config::{LanguageChoice, SortMode};
use crate::design::{
    Accent, Appearance, Corners, DarkTone, HighlightStyle, HomeLayout, LightTone, ShelfView,
    SoundVoice,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Zh,
}

impl Lang {
    pub fn resolve(choice: LanguageChoice, profile_lang: &str) -> Self {
        match choice {
            LanguageChoice::En => Self::En,
            LanguageChoice::ZhCn => Self::Zh,
            LanguageChoice::Auto => {
                if profile_lang.to_ascii_lowercase().starts_with("zh") {
                    Self::Zh
                } else {
                    Self::En
                }
            }
        }
    }

    pub fn is_zh(self) -> bool {
        self == Self::Zh
    }
}

/// Complete set of Simplified Chinese & fullwidth punctuation characters used across the UI,
/// pre-seeded once at startup so no screen, modal, or toast ever renders `?` or triggers a
/// mid-session glyph atlas rebuild (`kb/gizlet/raylib-perf.html` §04.6).
pub const ZH_UI_SEED: &str = "©·–—•…›←↑→↓■▶★♥♪、。「」『』【】一三上下不与且世个中为主义乐也书予于互交亮介从仓他代以件任企休会住体何作你使保信停像儿光入全公关其具典内冷出分切列刚别到前加务动包协单即原发取口只可台号吃合吉名后向含启呈品商器回因图圆在块型域基堂墨士声备复外夜天始子字存孤安完官定实容宿导封射小尚局屏展属山岛工已布幕并序库应底店度廊建开式引弹强当录往循微快性恢情戏成我或战所打扳择按换捷授掌排接提播操收放效数整文新方无日时明星映昨是昼显普景晴暂暖暮曲更最月有服期木未本朱机权材束条来极构架柠查标样格框案档检棋植模樱橙次欢款正此步气法泡浅测浮海消深游源演灯灰炭点烧焦版物独玩现玻玉理璃生用电画界留疾白的目直看眠码硬确碧示祥秒称移空立站童第简粉系素紫红级纸绍经结统绿网置署翠翻聚背脊自致色节苍菜蓝蔚藏行衍表袋装要观视览角言计认议设识试详语请读调谢谷质起超跃跟跳转软载输过迎运近返进连退选通遵部配里量钟银长闭间限除随零需青静面音页顶项预领题馆首驰验骑骤高鹅黄黑默！（），：；？";

pub fn pick<'a>(lang: Lang, en: &'a str, zh: &'a str) -> &'a str {
    if lang.is_zh() { zh } else { en }
}

pub fn item_count(lang: Lang, n: usize, is_apps_shelf: bool) -> String {
    if lang.is_zh() {
        if is_apps_shelf {
            format!("{n} 个应用")
        } else {
            format!("{n} 款作品")
        }
    } else if is_apps_shelf {
        if n == 1 {
            "1 app".into()
        } else {
            format!("{n} apps")
        }
    } else if n == 1 {
        "1 game".into()
    } else {
        format!("{n} games")
    }
}

pub fn relative_time(lang: Lang, timestamp: Option<u64>, now: u64) -> String {
    let Some(ts) = timestamp else {
        return pick(lang, "Never played", "尚未游玩").into();
    };
    let diff = now.saturating_sub(ts);
    if diff < 120 {
        pick(lang, "Played just now", "刚刚玩过").into()
    } else if diff < 3600 {
        let mins = diff / 60;
        if lang.is_zh() {
            format!("{mins} 分钟前")
        } else {
            format!("{mins}m ago")
        }
    } else if diff < 86_400 {
        let hrs = diff / 3600;
        if lang.is_zh() {
            format!("{hrs} 小时前")
        } else {
            format!("{hrs}h ago")
        }
    } else if diff < 172_800 {
        pick(lang, "Yesterday", "昨天").into()
    } else {
        let days = diff / 86_400;
        if lang.is_zh() {
            format!("{days} 天前")
        } else {
            format!("{days}d ago")
        }
    }
}

pub fn appearance_name(lang: Lang, v: Appearance) -> &'static str {
    match v {
        Appearance::Light => pick(lang, "Light", "浅色"),
        Appearance::Dark => pick(lang, "Dark", "深色"),
        Appearance::Auto => pick(lang, "Auto", "自动昼夜"),
    }
}

pub fn accent_name(lang: Lang, v: Accent) -> &'static str {
    match v {
        Accent::Lime => pick(lang, "Lime", "青柠"),
        Accent::Green => pick(lang, "Green", "翠绿"),
        Accent::Teal => pick(lang, "Teal", "青碧"),
        Accent::Blue => pick(lang, "Blue", "晴蓝"),
        Accent::Purple => pick(lang, "Purple", "暮紫"),
        Accent::Pink => pick(lang, "Pink", "樱粉"),
        Accent::Red => pick(lang, "Red", "朱红"),
        Accent::Orange => pick(lang, "Orange", "暖橙"),
        Accent::Yellow => pick(lang, "Yellow", "明黄"),
        Accent::Silver => pick(lang, "Silver", "月银"),
    }
}

pub fn light_tone_name(lang: Lang, v: LightTone) -> &'static str {
    match v {
        LightTone::Warm => pick(lang, "Warm", "暖纸"),
        LightTone::Neutral => pick(lang, "Neutral", "中性"),
        LightTone::Cool => pick(lang, "Cool", "冷白"),
    }
}

pub fn dark_tone_name(lang: Lang, v: DarkTone) -> &'static str {
    match v {
        DarkTone::Black => pick(lang, "Black", "墨黑"),
        DarkTone::DeepBlue => pick(lang, "Deep Blue", "深蓝"),
        DarkTone::DarkGrey => pick(lang, "Dark Grey", "炭灰"),
    }
}

pub fn corners_name(lang: Lang, v: Corners) -> &'static str {
    match v {
        Corners::Rounded => pick(lang, "Rounded", "圆角"),
        Corners::Square => pick(lang, "Square", "直角"),
    }
}

pub fn highlight_name(lang: Lang, v: HighlightStyle) -> &'static str {
    match v {
        HighlightStyle::Bar => pick(lang, "Bar", "底条"),
        HighlightStyle::Border => pick(lang, "Border", "外框"),
        HighlightStyle::Lift => pick(lang, "Lift", "浮起"),
        HighlightStyle::None => pick(lang, "None", "极简"),
    }
}

pub fn home_layout_name(lang: Lang, v: HomeLayout) -> &'static str {
    match v {
        HomeLayout::Spotlight => pick(lang, "Spotlight", "聚光灯"),
        HomeLayout::Gallery => pick(lang, "Gallery", "画廊"),
        HomeLayout::Grid => pick(lang, "Grid", "网格"),
    }
}

pub fn shelf_view_name(lang: Lang, v: ShelfView) -> &'static str {
    match v {
        ShelfView::Covers => pick(lang, "Covers", "封面"),
        ShelfView::Grid => pick(lang, "Grid", "网格"),
        ShelfView::List => pick(lang, "List", "列表"),
    }
}

pub fn sort_mode_name(lang: Lang, v: SortMode) -> &'static str {
    match v {
        SortMode::Name => pick(lang, "Name (A–Z)", "名称排序"),
        SortMode::Recent => pick(lang, "Recently Played", "最近游玩"),
        SortMode::Installed => pick(lang, "Recently Installed", "最近安装"),
    }
}

pub fn sound_voice_name(lang: Lang, v: SoundVoice) -> &'static str {
    match v {
        SoundVoice::Wood => pick(lang, "Wood", "木质"),
        SoundVoice::Glass => pick(lang, "Glass", "玻璃"),
        SoundVoice::Bubble => pick(lang, "Bubble", "气泡"),
        SoundVoice::Off => pick(lang, "Off", "关闭"),
    }
}

pub fn lang_choice_name(lang: Lang, v: LanguageChoice) -> &'static str {
    match v {
        LanguageChoice::Auto => pick(lang, "System", "跟随系统"),
        LanguageChoice::En => "English",
        LanguageChoice::ZhCn => "简体中文",
    }
}

pub fn on_off(lang: Lang, b: bool) -> &'static str {
    if b {
        pick(lang, "On", "开")
    } else {
        pick(lang, "Off", "关")
    }
}

pub fn setup_guide_lines(lang: Lang, connect_error: Option<&str>) -> Vec<String> {
    let mut lines = if lang.is_zh() {
        vec![
            "书架启动器是一款自定义主屏启动器。首次安装后，质子 OS 默认不会自动授予主屏权限，因此直接点开时暂时无法读取已装应用。".into(),
            "按以下 3 步即可启用完整主屏体验：".into(),
            "1. 按 B 返回系统内置主屏。".into(),
            "2. 选中「书架启动器」，按 Y 打开应用详情。".into(),
            "3. 选择「试一试（只读试用）」或「设为主屏启动器」。".into(),
            "你也可以现在直接按 A 进入交互式演示模式，提前体验所有布局、书架视图、主题配色与音效。".into(),
        ]
    } else {
        vec![
            "Shelf Launcher is a custom home screen. Newly installed launchers start with no Gizlet OS host permissions until you enable them.".into(),
            "Enable it on Gizlet OS in 3 quick steps:".into(),
            "1. Press B to return to the built-in Launcher.".into(),
            "2. Highlight Shelf Launcher and press Y (Details).".into(),
            "3. Choose \"Try it\" (read-only) or \"Set as home launcher\".".into(),
            "Or press A right now to explore Interactive Demo Mode with sample shelves, themes, and sounds.".into(),
        ]
    };
    if let Some(err) = connect_error
        && !err.is_empty()
    {
        lines.push(if lang.is_zh() {
            format!("宿主连接详情：{err}")
        } else {
            format!("Host socket detail: {err}")
        });
    }
    lines
}

pub fn welcome_lines(lang: Lang) -> Vec<&'static str> {
    if lang.is_zh() {
        vec![
            "书架启动器是一款面向质子 OS 的独立开源主屏启动器，完整呈现像素主机书架体验。",
            "界面设计体系、动画主机像素图与合成界面音效源自开源项目 ZyperOS（Tarik Caramanico，GNU GPL-3.0-only），并遵循其商标声明移除官方标识与吉祥物。",
            "上游官网：https://zyperos.com",
            "上游源码：https://github.com/tarikbc/ZyperOS",
            "快捷操作：START 切换首页布局/书架视图 · SELECT 打开设置与主题预览 · Y 快捷收藏 · 开机按住 SELECT 1 秒可随时回到系统内置主屏。",
        ]
    } else {
        vec![
            "Shelf Launcher is an independent open-source home screen for Gizlet OS, bringing a calm pixel-art console shelf experience to your handheld.",
            "Its design system, animated console sprites, and UI sounds are derived from ZyperOS by Tarik Caramanico (GNU GPL-3.0-only), with all ZyperOS marks and mascot art removed per TRADEMARK.md.",
            "Upstream Website: https://zyperos.com",
            "Upstream Source:  https://github.com/tarikbc/ZyperOS",
            "Quick Tips: START cycles Home layouts & Shelf views · SELECT opens Theme, Sound & System menu · Y toggles Favorite · Hold SELECT 1s at boot to stay on System Home.",
        ]
    }
}

pub fn license_pages(lang: Lang) -> Vec<(&'static str, Vec<&'static str>)> {
    if lang.is_zh() {
        vec![
            (
                "上游项目与致谢 · ZyperOS",
                vec![
                    "书架启动器（Shelf Launcher · io.gizlet.shelf-launcher）",
                    "独立第三方质子 OS 自定义启动器，与 ZyperOS 官方无从属或背书关系。",
                    "",
                    "上游项目：ZyperOS — https://zyperos.com",
                    "代码仓库：https://github.com/tarikbc/ZyperOS",
                    "上游版权：Copyright (C) 2026 Tarik Caramanico",
                    "本仓版权：Copyright (C) 2026 Gizlet Contributors（衍生日期：2026-12-20）",
                    "开源协议：GNU General Public License v3.0 only (GPL-3.0-only)",
                    "",
                    "本软件完整保留上游 LICENSE 与 NOTICE（含 GPL-3.0 第 7(b) 条署名与第 7(e) 条商标声明），且未包含任何 ZyperOS 商标、Logo 或吉祥物 Zyper 素材。",
                ],
            ),
            (
                "CC0 8-bit 菜单音乐与 OFL 字体",
                vec![
                    "内置 6 首 8-bit 菜单音乐源自 OpenGameArt（CC0 1.0 公有领域）：",
                    "• Bossa Nova — Joth",
                    "• The Arplands — LordZintick",
                    "• Truth — HydroGene",
                    "• Hush Hamlet — Zane Little Music",
                    "• Starfall Island — John Oestmann",
                    "• Napping on a Cloud — congusbongus",
                    "",
                    "内置字体（SIL Open Font License 1.1）：",
                    "• Lexend Regular / SemiBold — The Lexend Project Authors",
                    "• Noto Sans SC Regular / Bold — Adobe & Google",
                    "",
                    "输入映射库：gizlet/device-input（MIT License）",
                    "完整协议全文随安装包存放在 licenses/ 目录中。",
                ],
            ),
        ]
    } else {
        vec![
            (
                "Upstream Attribution · ZyperOS",
                vec![
                    "Shelf Launcher (io.gizlet.shelf-launcher)",
                    "An independent custom home launcher for Gizlet OS; not affiliated with or endorsed by ZyperOS.",
                    "",
                    "Upstream Website: https://zyperos.com",
                    "Upstream Source:  https://github.com/tarikbc/ZyperOS",
                    "Upstream Notice:  Copyright (C) 2026 Tarik Caramanico",
                    "Derived Notice:   Copyright (C) 2026 Gizlet Contributors (2026-12-20)",
                    "License:          GNU General Public License v3.0 only (GPL-3.0-only)",
                    "",
                    "Preserves upstream LICENSE and NOTICE (GPL-3.0 Section 7(b) attribution and Section 7(e) trademark terms). All ZyperOS trademarks, wordmarks, and Zyper mascot art are excluded.",
                ],
            ),
            (
                "CC0 Menu Music & SIL OFL Fonts",
                vec![
                    "Six 8-bit menu tracks from OpenGameArt (CC0 1.0 Public Domain):",
                    "• Bossa Nova — Joth",
                    "• The Arplands — LordZintick",
                    "• Truth — HydroGene",
                    "• Hush Hamlet — Zane Little Music",
                    "• Starfall Island — John Oestmann",
                    "• Napping on a Cloud — congusbongus",
                    "",
                    "Bundled Typefaces (SIL Open Font License 1.1):",
                    "• Lexend Regular / SemiBold — The Lexend Project Authors",
                    "• Noto Sans SC Regular / Bold — Adobe & Google",
                    "",
                    "Controller Mapping: gizlet/device-input (MIT License)",
                    "Full license texts are shipped in this package under licenses/.",
                ],
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zh_seed_covers_all_zh_copy() {
        let check = |s: &str| {
            for ch in s.chars() {
                if !ch.is_ascii() {
                    assert!(
                        ZH_UI_SEED.contains(ch),
                        "character '{ch}' missing from ZH_UI_SEED"
                    );
                }
            }
        };
        for line in welcome_lines(Lang::Zh) {
            check(line);
        }
        for line in setup_guide_lines(Lang::Zh, None) {
            check(&line);
        }
        for (title, body) in license_pages(Lang::Zh) {
            check(title);
            for line in body {
                check(line);
            }
        }
    }
}
