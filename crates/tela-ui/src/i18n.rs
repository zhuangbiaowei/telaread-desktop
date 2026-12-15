//! 界面语言：中文 / 英文，按系统区域设置自动选择。
//!
//! 规则与调用约定：
//!
//! - 应用入口（`tela-gui` / [`crate::gui::run`]）在开窗前调用 [`init_from_env`]；
//!   之后界面文案通过 [`t`] 读取当前语言。
//! - 中文环境（`LANG` / `LC_*` 的语言是 `zh`）保持中文界面；其他语言、`C` / `POSIX`
//!   或变量未设置时回退英文。查找顺序是 `LC_ALL` → `LC_MESSAGES` → `LANG` → `LANGUAGE`。
//! - `TELA_UI_LANG` 可以显式覆盖界面语言（`en` / `zh` / `zh-Hans` / `zh_CN` …，
//!   或 `auto` 恢复自动选择），方便测试与个别用户强制切换。
//! - 没有调用 [`init_from_env`] 时（库测试、嵌入方）默认中文；[`set_current`] 可以在
//!   运行期显式切换。界面语言不写盘：它只跟随系统区域设置，与账号无关。
//! - 译文目标语言的默认值也遵循同一区域设置：中文环境是 `zh-Hans` / `zh-Hant`，
//!   其余环境回退 `en`。显式的 `TELA_LANG` 仍然优先。

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

/// 显式覆盖界面语言的环境变量。
pub const ENV_UI_LANG: &str = "TELA_UI_LANG";

/// 读取区域设置的环境变量；按优先级排列。
pub const LOCALE_ENV_VARS: [&str; 4] = ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"];

/// 界面语言。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum UiLang {
    /// 简体中文（中文环境默认）。
    ZhHans = 0,
    /// 英文（非中文环境默认）。
    En = 1,
}

impl UiLang {
    /// 稳定的语言代码。
    pub const fn code(self) -> &'static str {
        match self {
            Self::ZhHans => "zh-Hans",
            Self::En => "en",
        }
    }

    /// 是否英文界面。
    pub const fn is_en(self) -> bool {
        matches!(self, Self::En)
    }

    /// 取当前语言的文案：中文环境返回 `zh`，英文环境返回 `en`。
    pub const fn tr(self, zh: &'static str, en: &'static str) -> &'static str {
        match self {
            Self::ZhHans => zh,
            Self::En => en,
        }
    }

    /// 把区域设置（如 `zh_CN.UTF-8` / `en_US.UTF-8` / `C`）映射为界面语言。
    ///
    /// 只看语言主标签：`zh` 开头的区域是中文界面，其余（含 `C` / `POSIX`）都是英文。
    pub fn from_locale(locale: &str) -> Option<Self> {
        let language = language_code(locale)?;
        Some(if language == "zh" {
            Self::ZhHans
        } else {
            Self::En
        })
    }

    /// 从真实进程环境选择界面语言。
    pub fn detect_from_env() -> Self {
        Self::detect(|key| std::env::var(key).ok())
    }

    /// 用可注入的环境读取器选择界面语言（测试用，不依赖进程环境）。
    pub fn detect<F>(lookup: F) -> Self
    where
        F: Fn(&str) -> Option<String>,
    {
        // 显式覆盖优先；`auto` 让用户显式恢复自动选择。
        if let Some(raw) = lookup(ENV_UI_LANG) {
            let raw = raw.trim();
            if !raw.is_empty() && !raw.eq_ignore_ascii_case("auto") {
                // 不认识的强制值也安全地落到英文（应用只有中英两套文案）。
                return Self::from_locale(raw).unwrap_or(Self::En);
            }
        }

        for key in LOCALE_ENV_VARS {
            let Some(raw) = lookup(key) else {
                continue;
            };
            let raw = raw.trim();
            if raw.is_empty() {
                continue;
            }
            let locale = preferred_locale(raw, key);
            return Self::from_locale(locale).unwrap_or(Self::En);
        }
        // 没有任何区域设置：按“非中文环境”处理。
        Self::En
    }
}

/// 当前进程的界面语言。
pub fn current() -> UiLang {
    match CURRENT.load(Ordering::Relaxed) {
        0 => UiLang::ZhHans,
        _ => UiLang::En,
    }
}

/// 显式切换当前进程的界面语言（测试、嵌入方与运行期设置用）。
pub fn set_current(lang: UiLang) {
    CURRENT.store(lang as u8, Ordering::Relaxed);
    INITIALIZED.store(true, Ordering::Release);
}

/// 应用入口调用：按环境变量初始化一次界面语言；已初始化过则不动。
pub fn init_from_env() {
    if INITIALIZED.swap(true, Ordering::AcqRel) {
        return;
    }
    CURRENT.store(UiLang::detect_from_env() as u8, Ordering::Relaxed);
}

/// 当前语言对应的文案。
pub fn t(zh: &'static str, en: &'static str) -> &'static str {
    current().tr(zh, en)
}

/// 非中文环境下的默认译文语言：始终回退英文。
///
/// GUI 装配用它作为 `TELA_LANG` 未设置时的默认值；CLI 仍用自己的 `--lang` 默认值，
/// 显式 `TELA_LANG` 在两个入口都优先。
pub fn default_translation_lang() -> &'static str {
    default_translation_lang_with(|key| std::env::var(key).ok())
}

/// 用可注入的环境读取器推导默认译文语言（测试用）。
pub fn default_translation_lang_with<F>(lookup: F) -> &'static str
where
    F: Fn(&str) -> Option<String>,
{
    for key in LOCALE_ENV_VARS {
        let Some(raw) = lookup(key) else {
            continue;
        };
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        return translation_lang_for_locale(preferred_locale(raw, key));
    }
    "en"
}

/// 区域设置里的首选语言条目：`LANGUAGE` 是冒号分隔的偏好列表，只取第一项。
fn preferred_locale<'a>(raw: &'a str, key: &str) -> &'a str {
    if key == "LANGUAGE" {
        raw.split(':')
            .map(str::trim)
            .find(|part| !part.is_empty())
            .unwrap_or(raw)
    } else {
        raw
    }
}

/// 区域设置的语言主标签（小写）。没有可用语言时为 `None`。
fn language_code(locale: &str) -> Option<String> {
    let locale = locale.trim();
    if locale.is_empty() {
        return None;
    }
    // 去掉编码、修饰符，再取 `_` / `-` 之前的主标签。
    let head = locale.split(['.', '@']).next().unwrap_or(locale).trim();
    let language = head.split(['_', '-']).next().unwrap_or("").trim();
    if language.is_empty() {
        None
    } else {
        Some(language.to_ascii_lowercase())
    }
}

/// 中文环境下的默认译文语言：繁简按区域判断，其他语言回退英文。
fn translation_lang_for_locale(locale: &str) -> &'static str {
    if language_code(locale).as_deref() != Some("zh") {
        return "en";
    }
    if is_traditional_chinese(locale) {
        "zh-Hant"
    } else {
        "zh-Hans"
    }
}

/// `zh-TW` / `zh-HK` / `zh-Hant` 等繁体中文区域。
fn is_traditional_chinese(locale: &str) -> bool {
    let lower = locale.trim().to_ascii_lowercase();
    if lower.contains("hant") {
        return true;
    }
    let head = lower.split(['.', '@']).next().unwrap_or("");
    head.split(['_', '-'])
        .skip(1)
        .any(|part| matches!(part, "tw" | "hk" | "mo"))
}

/// 当前进程的界面语言；未初始化时是中文（库默认值）。
static CURRENT: AtomicU8 = AtomicU8::new(UiLang::ZhHans as u8);
/// 是否已经显式选择或按环境初始化过。
static INITIALIZED: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
mod tests {
    use super::*;

    fn detect_with(entries: &[(&str, &str)]) -> UiLang {
        UiLang::detect(|key| {
            entries
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| (*value).to_string())
        })
    }

    fn translation_with(entries: &[(&str, &str)]) -> &'static str {
        default_translation_lang_with(|key| {
            entries
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| (*value).to_string())
        })
    }

    #[test]
    fn chinese_locales_select_chinese_and_others_english() {
        assert_eq!(UiLang::from_locale("zh_CN.UTF-8"), Some(UiLang::ZhHans));
        assert_eq!(UiLang::from_locale("zh_TW"), Some(UiLang::ZhHans));
        assert_eq!(UiLang::from_locale("zh"), Some(UiLang::ZhHans));
        assert_eq!(UiLang::from_locale("en_US.UTF-8"), Some(UiLang::En));
        assert_eq!(UiLang::from_locale("fr_FR.UTF-8"), Some(UiLang::En));
        assert_eq!(UiLang::from_locale("C"), Some(UiLang::En));
        assert_eq!(UiLang::from_locale("POSIX"), Some(UiLang::En));
        assert_eq!(UiLang::from_locale("   "), None);
    }

    #[test]
    fn locale_env_priority_and_fallback() {
        assert_eq!(detect_with(&[]), UiLang::En);
        assert_eq!(detect_with(&[("LANG", "zh_CN.UTF-8")]), UiLang::ZhHans);
        assert_eq!(detect_with(&[("LANG", "en_US.UTF-8")]), UiLang::En);
        // LC_ALL 优先于 LANG；空的 LC_ALL 不覆盖 LANG。
        assert_eq!(
            detect_with(&[("LC_ALL", "en_US.UTF-8"), ("LANG", "zh_CN.UTF-8")]),
            UiLang::En
        );
        assert_eq!(
            detect_with(&[("LC_ALL", ""), ("LANG", "zh_CN.UTF-8")]),
            UiLang::ZhHans
        );
        // LANGUAGE 是偏好列表，只看第一项。
        assert_eq!(detect_with(&[("LANGUAGE", "zh_CN:en_US")]), UiLang::ZhHans);
        assert_eq!(detect_with(&[("LANGUAGE", "en_US:zh_CN")]), UiLang::En);
    }

    #[test]
    fn explicit_override_wins_over_locale() {
        assert_eq!(
            detect_with(&[("TELA_UI_LANG", "en"), ("LANG", "zh_CN.UTF-8")]),
            UiLang::En
        );
        assert_eq!(
            detect_with(&[("TELA_UI_LANG", "zh-Hans"), ("LANG", "en_US.UTF-8")]),
            UiLang::ZhHans
        );
        assert_eq!(
            detect_with(&[("TELA_UI_LANG", "auto"), ("LANG", "zh_CN.UTF-8")]),
            UiLang::ZhHans
        );
    }

    #[test]
    fn default_translation_language_follows_locale() {
        assert_eq!(translation_with(&[]), "en");
        assert_eq!(translation_with(&[("LANG", "zh_CN.UTF-8")]), "zh-Hans");
        assert_eq!(translation_with(&[("LANG", "zh_TW.UTF-8")]), "zh-Hant");
        assert_eq!(translation_with(&[("LANG", "zh-Hant")]), "zh-Hant");
        assert_eq!(translation_with(&[("LANG", "fr_FR.UTF-8")]), "en");
        assert_eq!(translation_with(&[("LANG", "C")]), "en");
        assert_eq!(
            translation_with(&[("LC_ALL", "en_US.UTF-8"), ("LANG", "zh_CN.UTF-8")]),
            "en"
        );
    }

    #[test]
    fn tr_picks_the_right_side() {
        assert_eq!(UiLang::ZhHans.tr("取消", "Cancel"), "取消");
        assert_eq!(UiLang::En.tr("取消", "Cancel"), "Cancel");
    }
}
