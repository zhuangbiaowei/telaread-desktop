//! 界面语言：英文模式下的界面文案与切回中文后的默认行为。
//!
//! 区域设置解析的纯逻辑测试在 `tela-ui::i18n` 的单元测试里；这里只验证
//! 各个视图模型确实读到了当前语言，避免出现「界面框架改了、列表文案没改」。

use tela_ui::account::{AccountMode, AccountStatus};
use tela_ui::i18n::{UiLang, set_current};
use tela_ui::reader::ViewMode;
use tela_ui::reader::document::TranslationStatus;
use tela_ui::shell::{
    BookmarkItem, OfflineCacheProgress, OfflineCacheReport, ShellSection, ShellViewModel,
};
use tela_ui::theme::{Appearance, ThemeSource};

#[test]
fn view_model_strings_follow_the_selected_language() {
    set_current(UiLang::En);

    let mut model = ShellViewModel::new();
    assert_eq!(model.status_line(), "No subscriptions yet");
    model.section = ShellSection::Recommendations;
    assert_eq!(model.status_line(), "My Recommendations · 0");
    model.section = ShellSection::Bookmarks;
    assert_eq!(model.status_line(), "My Bookmarks · 0");
    model.section = ShellSection::Feed;
    model.feeds_error = Some("offline".to_string());
    assert_eq!(model.status_line(), "Failed to load subscriptions: offline");

    assert_eq!(ViewMode::Original.label(), "Original");
    assert_eq!(ViewMode::Compare.label(), "Compare");
    assert_eq!(ViewMode::Translation.label(), "Translation");
    assert_eq!(TranslationStatus::Complete.label(), "Translation ready");
    assert_eq!(
        TranslationStatus::Partial.label(),
        "Translation incomplete (untranslated paragraphs show the original)"
    );
    assert_eq!(Appearance::Dark.label(), "Dark");
    assert_eq!(Appearance::Light.label(), "Light");
    assert_eq!(ThemeSource::Builtin.label(), "Built-in");

    let mut progress = OfflineCacheProgress {
        total: 4,
        done: 1,
        ..OfflineCacheProgress::default()
    };
    assert_eq!(progress.button_label(), "1/4");
    progress.total = 0;
    assert_eq!(progress.button_label(), "Caching…");
    progress.finished = true;
    progress.pending = 2;
    assert_eq!(progress.button_label(), "Resume 2");
    progress.pending = 0;
    assert_eq!(progress.button_label(), "Cached");

    let report = OfflineCacheReport {
        total: 3,
        originals_cached: 3,
        translations_cached: 2,
        images_cached: 1,
        images_failed: 1,
        skipped: 1,
        failed: 1,
        pending: 1,
        errors: Vec::new(),
    };
    assert_eq!(
        report.summary(),
        "Articles: 3 · originals cached: 3 · translations cached: 2 · images cached: 1 · already cached: 1 · translations pending: 1 · failed: 1 · images failed: 1"
    );

    let account = AccountStatus {
        mode: AccountMode::Real,
        connected: false,
        ..AccountStatus::default()
    };
    assert_eq!(account.label(), "Not signed in");
    let account = AccountStatus {
        mode: AccountMode::Demo,
        ..AccountStatus::default()
    };
    assert_eq!(account.label(), "Demo mode · no sign-in needed");

    let bookmark = BookmarkItem {
        id: 1,
        url: "https://example.com/post".to_string(),
        title: "Example".to_string(),
        site: "example.com".to_string(),
        image_count: 2,
        created_at: 1_761_350_400_000,
    };
    assert_eq!(bookmark.meta_label(), "example.com · 2025-10-25 · 2 images");

    // 中文环境（默认）仍保持原来的中文文案。
    set_current(UiLang::ZhHans);
    let model = ShellViewModel::new();
    assert_eq!(model.status_line(), "还没有订阅");
    assert_eq!(ViewMode::Compare.label(), "对照");
    assert_eq!(Appearance::Dark.label(), "深色");
    assert_eq!(
        AccountStatus {
            mode: AccountMode::Real,
            connected: false,
            ..AccountStatus::default()
        }
        .label(),
        "未登录"
    );
}
