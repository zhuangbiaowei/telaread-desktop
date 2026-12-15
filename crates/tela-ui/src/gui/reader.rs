//! 阅读面板（S3）：把 [`ReaderSession`] 接到 GPUI，负责异步取数、三视图、连续滚动与重试。
//!
//! 关键边界：
//! - 正文取数在后台执行器里跑，**不阻塞渲染线程**；
//! - 语义仍由 [`ReaderSession`] 决定（段落对齐、三视图、阅读位置），GUI 只画渲染缓存里的行；
//! - 正文一次渲染整篇、不做段落分页：PageUp/PageDown 与 ↑/↓ 只滚动视口，
//!   用户一路按下去就能读完，顶部不显示页码；
//! - 每次加载带 generation，切文章时旧请求的结果会被丢弃，避免“慢请求覆盖新文章”；
//! - 图片通过 `ContentApi::load_image` 带认证下载，解码后走 `ImageSource::Image`，
//!   不把远程 URL 直接交给 GPUI（否则会绕过认证与缓存）；
//! - 没有译本时自动向服务端 `POST /v1/translations` 请求，并在后台轮询；
//!   译文始终由服务端生成，本地不伪造翻译。

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tela_content::api::{ChapterRequest, ContentApi};
use tela_content::model::TranslationAnswerStatus;

use crate::gui::theme::{ActiveTelaTheme as _, hsla, icon_element};
use crate::i18n::{current, t};
use crate::reader::ViewMode;
use crate::reader::document::{ReaderDocument, TranslationStatus, preformatted_text};
use crate::reader::session::{ReaderSession, ReaderState};
use crate::shell::{RecommendationItem, RecommendationService, ShellData};
use crate::theme::TelaTheme;

use gpui_kit::base::input::{InputEditorStyle, TextareaState};
use gpui_kit::base::text::{TextView, TextViewStyle};
use gpui_kit::base::{
    Dialog, DialogBackdrop, DialogDescription, DialogPopup, DialogTitle, InputBase, Textarea,
    h_flex, v_flex,
};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// 阅读正文的最大行宽（常态三栏、单栏时居中）。
const READING_MAX_WIDTH: f32 = 760.0;

/// 阅读模式（`Ctrl+R`）下正文列占窗口宽度的比例。
///
/// 需求见 issue #10：收拢左右列表后，正文宽度为全屏宽度的 70%。
const READING_MODE_WIDTH_RATIO: f32 = 0.70;

/// 翻译轮询间隔与最多轮数（约一分钟）。
const TRANSLATION_POLL_INTERVAL: Duration = Duration::from_millis(1600);
const TRANSLATION_POLL_ATTEMPTS: usize = 36;
/// 离线时的探活间隔：完全离线时不发译文状态请求，只隔一段时间确认网络是否恢复。
const OFFLINE_PROBE_INTERVAL: Duration = Duration::from_secs(10);

/// 阅读面板向上层发出的通知。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReaderEvent {
    /// 当前文章的推荐状态已在本地改变（推荐、改推荐语或取消）。
    RecommendationChanged {
        /// 变化的文章 id。
        article_id: i64,
    },
    /// 用户按了 `Shift+R`：请求上层从来源（网页或同步）重新拉取当前内容。
    RefreshRequested,
}

/// 推荐弹窗的临时状态：说明文字输入框与打开时是否已推荐。
struct RecommendDialog {
    /// 推荐语输入框；打开时创建，关闭时释放。
    note: Entity<TextareaState>,
    /// 打开弹窗时这篇文章是否已推荐（决定标题与按钮）。
    editing: bool,
}

/// 一段正文的渲染缓存。
///
/// 把原文/译文的 HTML 预先转成 `SharedString` 缓存下来：滚动时不用每帧
/// 从段落数据重新分配整篇正文的字符串，`TextView` 也能复用同一个分配，
/// 快速判断“文本没变”而跳过重复设置。
struct RenderedRow {
    /// 块索引（作为稳定的元素 id 后缀）。
    index: usize,
    /// 语义标签（代码块判断用）。
    tag: String,
    /// 原文 HTML。
    original_html: SharedString,
    /// 译文 HTML；缺译文时复用原文（与阅读规则一致）。
    translation_html: SharedString,
}

/// 阅读面板视图。
pub struct ReaderView {
    data: Arc<dyn ShellData>,
    content: Arc<dyn ContentApi>,
    session: ReaderSession,
    article_id: Option<i64>,
    /// 当前阅读的本地网页收藏 id（与 `article_id` 互斥）。
    bookmark_id: Option<i64>,
    /// 打开收藏之前的视图模式：收藏固定用原文视图，回到文章时恢复用户原来的选择。
    mode_before_bookmark: Option<ViewMode>,
    title: Option<String>,
    /// 原文地址；用于标题旁的“打开原文”，为空时不显示入口。
    article_url: Option<String>,
    generation: u64,
    focus: FocusHandle,
    focused: bool,
    task: Option<Task<()>>,
    translation_task: Option<Task<()>>,
    /// 已经请求过的 `(contentKey, lang)`，避免每帧重复 POST。
    requested_translations: HashSet<String>,
    translation_notice: Option<String>,
    /// 打开原文失败等与链接有关的提示。
    link_notice: Option<String>,
    /// 已解码的图片（src → 内存图），供 `TextView` 的 image_source 解析。
    image_cache: Arc<Mutex<HashMap<String, Arc<Image>>>>,
    /// 正在下载的图片，避免重复请求。
    image_pending: Arc<Mutex<HashSet<String>>>,
    image_tasks: Vec<Task<()>>,
    /// 正文滚动容器；PageUp/PageDown 按视口高度滚动，Up/Down 按行滚动。
    scroll_handle: ScrollHandle,
    /// 当前窗口正文的行高，渲染时更新；Up/Down 每次滚一行。
    line_height: Pixels,
    /// 当前文章 + 视图下的渲染缓存；文章/视图/译文变化时重建。
    rendered_rows: Vec<RenderedRow>,
    /// 推荐写能力；为空时不显示推荐按钮。
    recommendations: Option<Arc<dyn RecommendationService>>,
    /// 当前文章的推荐（未推荐时为 `None`）。
    recommendation: Option<RecommendationItem>,
    /// 推荐弹窗；`None` 表示关闭。
    recommend_dialog: Option<RecommendDialog>,
    /// 推荐弹窗里的错误（保留弹窗，方便修改后重试）。
    recommend_error: Option<String>,
    /// 推荐操作的一句提示（阅读面板顶部）。
    recommend_notice: Option<String>,
    /// 窗口级模态（主题选择器）打开时锁住阅读快捷键，避免 `t`/`j` 在遮罩后面生效。
    input_locked: bool,
    /// 是否处于 `Ctrl+R` 阅读模式：正文列按窗口宽度收窄，外壳隐藏两侧列表。
    reading_mode: bool,
}

impl ReaderView {
    /// 新建阅读面板；初始没有文章，显示“选择文章”空态。
    pub fn new(
        data: Arc<dyn ShellData>,
        content: Arc<dyn ContentApi>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_with_recommendations(data, content, None, cx)
    }

    /// 带推荐写能力的新建；`recommendations` 为空时推荐按钮不显示。
    pub fn new_with_recommendations(
        data: Arc<dyn ShellData>,
        content: Arc<dyn ContentApi>,
        recommendations: Option<Arc<dyn RecommendationService>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let session = ReaderSession::new(
            Arc::clone(&content),
            ChapterRequest::new(String::new(), "zh-Hans"),
        );
        Self {
            data,
            content,
            session,
            article_id: None,
            bookmark_id: None,
            mode_before_bookmark: None,
            title: None,
            article_url: None,
            generation: 0,
            focus: cx.focus_handle(),
            focused: false,
            task: None,
            translation_task: None,
            requested_translations: HashSet::new(),
            translation_notice: None,
            link_notice: None,
            image_cache: Arc::new(Mutex::new(HashMap::new())),
            image_pending: Arc::new(Mutex::new(HashSet::new())),
            image_tasks: Vec::new(),
            scroll_handle: ScrollHandle::new(),
            line_height: px(24.),
            rendered_rows: Vec::new(),
            recommendations,
            recommendation: None,
            recommend_dialog: None,
            recommend_error: None,
            recommend_notice: None,
            input_locked: false,
            reading_mode: false,
        }
    }

    /// 当前阅读会话（测试与状态栏用）。
    pub fn session(&self) -> &ReaderSession {
        &self.session
    }

    /// 当前文章 id。
    pub fn article_id(&self) -> Option<i64> {
        self.article_id
    }

    /// 当前阅读的收藏 id（读本地网页时非空）。
    pub fn bookmark_id(&self) -> Option<i64> {
        self.bookmark_id
    }

    /// 是否处于 `Ctrl+R` 阅读模式（外壳据此收拢两侧列表）。
    pub fn reading_mode(&self) -> bool {
        self.reading_mode
    }

    /// 由外壳在 `Ctrl+R` 时切换阅读模式；正文列宽随窗口宽度重算。
    pub fn set_reading_mode(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.reading_mode == enabled {
            return;
        }
        self.reading_mode = enabled;
        cx.notify();
    }

    /// 阅读模式下的正文列宽：窗口全宽的 70%（需求见 issue #10）。
    fn content_width(&self, viewport_width: Pixels) -> Option<Pixels> {
        self.reading_mode
            .then(|| reading_mode_content_width(viewport_width))
    }

    /// 当前是否有正文可选择（文章与本地收藏共用阅读面板）。
    ///
    /// 外壳在进入 `Ctrl+R` 阅读模式前用它判断：没有正文时切过去只剩空态。
    pub fn has_selection(&self) -> bool {
        self.article_id.is_some() || self.bookmark_id.is_some()
    }

    /// 当前文章的原文地址（测试/诊断用）。
    pub fn original_url(&self) -> Option<&str> {
        self.article_url.as_deref()
    }

    /// 当前文章的推荐；未推荐时为 `None`。
    pub fn recommendation(&self) -> Option<&RecommendationItem> {
        self.recommendation.as_ref()
    }

    /// 窗口里有其他模态（主题选择器）时锁住阅读快捷键。
    pub fn set_input_locked(&mut self, locked: bool) {
        self.input_locked = locked;
    }

    /// 推荐弹窗是否打开（测试/诊断用）。
    pub fn recommend_dialog_open(&self) -> bool {
        self.recommend_dialog.is_some()
    }

    /// 推荐弹窗里的错误提示（测试/诊断用）。
    pub fn recommend_error(&self) -> Option<&str> {
        self.recommend_error.as_deref()
    }

    /// 推荐操作的一句提示（测试/诊断用）。
    pub fn recommend_notice(&self) -> Option<&str> {
        self.recommend_notice.as_deref()
    }

    /// 当前翻译提示（请求中 / 失败 / 不提供）。
    pub fn translation_notice(&self) -> Option<&str> {
        self.translation_notice.as_deref()
    }

    /// 打开原文失败等链接提示。
    pub fn link_notice(&self) -> Option<&str> {
        self.link_notice.as_deref()
    }

    /// 正文滚动偏移（测试/诊断用；向下滚动时 y 为负）。
    pub fn scroll_offset(&self) -> Point<Pixels> {
        self.scroll_handle.offset()
    }

    /// 当前行高（Up/Down 的滚动步长，测试/诊断用）。
    pub fn line_height(&self) -> Pixels {
        self.line_height
    }

    /// 选中文章：换正文请求、进入加载态，并在后台取数。
    ///
    /// 重复选中同一篇不做任何事（避免每次点击都重新请求）；
    /// 失败后重试走 [`Self::reload`]。
    pub fn select(
        &mut self,
        article_id: i64,
        title: String,
        url: Option<String>,
        cx: &mut Context<Self>,
    ) {
        // 同一篇且当前不是失败态：不重复请求。失败态下再点一次等于重试。
        if self.article_id == Some(article_id)
            && self.bookmark_id.is_none()
            && !self.session.state().is_failed()
        {
            self.title = Some(title);
            self.article_url = url;
            return;
        }
        self.begin_select(Some(article_id), None, title, url, cx);
    }

    /// 选中一条本地网页收藏（正文在本地库，没有远端译文）。
    pub fn select_bookmark(
        &mut self,
        bookmark_id: i64,
        title: String,
        url: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.bookmark_id == Some(bookmark_id)
            && self.article_id.is_none()
            && !self.session.state().is_failed()
        {
            self.title = Some(title);
            self.article_url = url;
            return;
        }
        self.begin_select(None, Some(bookmark_id), title, url, cx);
    }

    /// 换一篇正文（文章或收藏），重置提示、滚动位置与推荐状态，然后后台取数。
    fn begin_select(
        &mut self,
        article_id: Option<i64>,
        bookmark_id: Option<i64>,
        title: String,
        url: Option<String>,
        cx: &mut Context<Self>,
    ) {
        // 收藏没有译文，固定原文视图；回到文章时恢复进入收藏前的视图模式。
        if article_id.is_some()
            && self.bookmark_id.is_some()
            && let Some(mode) = self.mode_before_bookmark.take()
        {
            self.session.set_mode(mode);
        }
        if bookmark_id.is_some() && self.bookmark_id.is_none() {
            self.mode_before_bookmark = Some(self.session.mode());
            self.session.set_mode(ViewMode::Original);
        }
        self.article_id = article_id;
        self.bookmark_id = bookmark_id;
        self.title = Some(title);
        self.article_url = url;
        self.translation_notice = None;
        self.link_notice = None;
        self.recommend_dialog = None;
        self.recommend_error = None;
        self.recommend_notice = None;
        self.translation_task = None;
        self.scroll_handle.set_offset(Point {
            x: px(0.),
            y: px(0.),
        });
        if article_id.is_some() {
            self.reload_recommendation();
        } else {
            self.recommendation = None;
        }
        let request = match bookmark_id {
            Some(bookmark_id) => self.data.bookmark_request(bookmark_id),
            None => match article_id {
                Some(article_id) => self.data.chapter_request(article_id),
                None => return,
            },
        };
        match request {
            Ok(request) => {
                self.session.reset_to(request);
                self.rebuild_rendered_rows();
                self.spawn_load(cx);
            }
            Err(error) => {
                // 本地没有正文对象：直接进入失败态，错误页里的“重试”仍有意义。
                self.session.apply_load_result(Err(error));
                self.rebuild_rendered_rows();
                cx.notify();
            }
        }
    }

    /// 清空当前阅读（例如正在读的收藏被移除）。
    ///
    /// 只清选中项与渲染缓存，并递增 generation 让在途请求的结果失效；
    /// 阅读面板随即回到“选择一篇文章开始阅读”的空态。
    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        self.article_id = None;
        self.bookmark_id = None;
        self.mode_before_bookmark = None;
        self.title = None;
        self.article_url = None;
        self.recommendation = None;
        self.recommend_dialog = None;
        self.recommend_error = None;
        self.recommend_notice = None;
        self.translation_notice = None;
        self.link_notice = None;
        self.translation_task = None;
        self.task = None;
        self.rendered_rows.clear();
        let lang = self.session.request().lang.clone();
        self.session
            .reset_to(ChapterRequest::new(String::new(), lang));
        cx.notify();
    }

    /// 重试当前文章（后台取数）。
    ///
    /// 每次都会重新从数据源取一次正文请求：文章可能因为服务端重新抽取而换了
    /// `contentKey`，收藏的网页也可能刚刚被刷新（本地正文已更新）。
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(bookmark_id) = self.bookmark_id {
            match self.data.bookmark_request(bookmark_id) {
                Ok(request) => {
                    if request.content_key != self.session.request().content_key {
                        // 正文 key 变了：换请求并回到开头；同一 key 则保留阅读位置。
                        self.session.reset_to(request);
                    }
                }
                Err(error) => {
                    self.session.mark_retry();
                    self.session.apply_load_result(Err(error));
                    self.rebuild_rendered_rows();
                    cx.notify();
                    return;
                }
            }
            self.session.mark_retry();
            self.session.begin_load();
            self.rebuild_rendered_rows();
            self.spawn_load(cx);
            cx.notify();
            return;
        }
        let Some(article_id) = self.article_id else {
            return;
        };
        if let Ok(request) = self.data.chapter_request(article_id)
            && request.content_key != self.session.request().content_key
        {
            self.session.reset_to(request);
        }
        if self.session.request().content_key.is_empty() {
            match self.data.chapter_request(article_id) {
                Ok(request) => self.session.reset_to(request),
                Err(error) => {
                    self.session.mark_retry();
                    self.session.apply_load_result(Err(error));
                    self.rebuild_rendered_rows();
                    cx.notify();
                    return;
                }
            }
        }
        // 手动重试允许重新请求一次翻译。
        self.forget_translation_request();
        self.translation_notice = None;
        self.translation_task = None;
        self.session.mark_retry();
        self.session.begin_load();
        self.rebuild_rendered_rows();
        self.spawn_load(cx);
        cx.notify();
    }

    /// 同步拉到了新的文章行时：正文 key 变了就重新取一次正文。
    ///
    /// 网页端更新文章后，Tela 会重新抽取正文并下发新的 `contentKey`；
    /// 当前正打开这篇文章时不能继续显示旧缓存，必须无感地换成新正文。
    pub fn reload_if_content_changed(&mut self, cx: &mut Context<Self>) {
        let Some(article_id) = self.article_id else {
            return;
        };
        let Ok(request) = self.data.chapter_request(article_id) else {
            return;
        };
        if request.content_key == self.session.request().content_key {
            return;
        }
        self.forget_translation_request();
        self.translation_notice = None;
        self.translation_task = None;
        self.session.reset_to(request);
        self.session.mark_retry();
        self.session.begin_load();
        self.rebuild_rendered_rows();
        self.spawn_load(cx);
        cx.notify();
    }

    /// 切换视图；返回是否变化。
    pub fn set_mode(&mut self, mode: ViewMode) -> bool {
        if self.session.mode() == mode {
            return false;
        }
        self.session.set_mode(mode);
        self.rebuild_rendered_rows();
        true
    }

    /// 重建正文渲染缓存（文章 / 视图 / 译文变化后调用）。
    ///
    /// 缓存的是 `SharedString` 而不是 `String`：滚动时同一段 HTML 的分配不变，
    /// 不必每帧重新拷贝整篇正文，`TextView` 也能快速识别文本未变化。
    fn rebuild_rendered_rows(&mut self) {
        self.rendered_rows = self
            .session
            .all_rows()
            .into_iter()
            .map(|row| {
                let original_html = SharedString::from(row.original_html);
                // 缺译文时回退原文；直接复用同一个 SharedString，省一份拷贝。
                let translation_html = match row.translation_html {
                    Some(html) => SharedString::from(html),
                    None => original_html.clone(),
                };
                RenderedRow {
                    index: row.index,
                    tag: row.tag,
                    original_html,
                    translation_html,
                }
            })
            .collect();
    }

    /// PageDown：按视口高度向下连续滚动；已经在文末返回 `false`。
    pub fn page_down(&mut self) -> bool {
        self.scroll_by_page(-1.)
    }

    /// PageUp：按视口高度向上连续滚动；已经在文首返回 `false`。
    pub fn page_up(&mut self) -> bool {
        self.scroll_by_page(1.)
    }

    /// 按视口高度滚动一屏（`-1` 向下、`1` 向上），并夹在正文范围内。
    ///
    /// 桌面阅读面板一次渲染整篇，没有段落分页；PageUp/PageDown 只做纯滚动，
    /// 因此可以一路按到底读完，不会在“页边界”处跳一下或重置阅读位置。
    fn scroll_by_page(&mut self, direction: f32) -> bool {
        let offset = self.scroll_handle.offset();
        let max = self.scroll_handle.max_offset().y.max(px(0.));
        let step = page_step(self.scroll_handle.bounds().size.height) * direction;
        let target_y = (offset.y + step).clamp(-max, px(0.));
        if target_y == offset.y {
            return false;
        }
        self.scroll_handle.set_offset(Point {
            x: offset.x,
            y: target_y,
        });
        true
    }

    /// ↑：向上滚动一行（不跳页）。
    pub fn line_up(&mut self) -> bool {
        self.scroll_lines(1.)
    }

    /// ↓：向下滚动一行（不跳页）。
    pub fn line_down(&mut self) -> bool {
        self.scroll_lines(-1.)
    }

    /// 按当前行高滚动 `lines` 行；方向与 `ScrollHandle` 一致（向下为负）。
    fn scroll_lines(&mut self, lines: f32) -> bool {
        let offset = self.scroll_handle.offset();
        let max = self.scroll_handle.max_offset().y.max(px(0.));
        let delta = self.line_height * lines;
        let target_y = (offset.y + delta).clamp(-max, px(0.));
        if target_y == offset.y {
            return false;
        }
        self.scroll_handle.set_offset(Point {
            x: offset.x,
            y: target_y,
        });
        true
    }

    /// 用系统浏览器打开当前文章的原文；失败时在标题下方提示。
    pub fn open_original(&mut self, cx: &mut Context<Self>) {
        let Some(url) = self.article_url.clone() else {
            return;
        };
        match tela_net::browser::open(&url) {
            Ok(()) => self.link_notice = None,
            Err(error) => {
                self.link_notice = Some(format!(
                    "{}: {error}",
                    t("打开原文失败", "Failed to open the original article")
                ))
            }
        }
        cx.notify();
    }

    /// 重新读一次当前文章的推荐状态（取消推荐后由外壳调用）。
    pub fn refresh_recommendation(&mut self, cx: &mut Context<Self>) {
        self.reload_recommendation();
        cx.notify();
    }

    /// 打开推荐弹窗：已推荐时预填推荐语，按钮变为“保存/取消推荐”。
    pub fn open_recommend_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.recommendations.is_none() || self.article_id.is_none() {
            return;
        }
        let initial = self
            .recommendation
            .as_ref()
            .and_then(|item| item.note.clone())
            .unwrap_or_default();
        let theme = cx.tela_theme();
        let note = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx);
            state.set_editor_style(InputEditorStyle {
                foreground: hsla(theme.colors.text),
                background: hsla(theme.colors.background),
                selection: hsla(theme.colors.selection),
                caret: hsla(theme.colors.text),
                ..InputEditorStyle::default()
            });
            state.default_value(initial)
        });
        note.update(cx, |state, cx| state.focus(window, cx));
        self.recommend_dialog = Some(RecommendDialog {
            note,
            editing: self.recommendation.is_some(),
        });
        self.recommend_error = None;
        self.recommend_notice = None;
        cx.notify();
    }

    /// 关闭推荐弹窗（取消、Esc、点遮罩都走这里）。
    pub fn close_recommend_dialog(&mut self) {
        self.recommend_dialog = None;
        self.recommend_error = None;
    }

    /// 提交推荐：读取输入框、校验长度、写本地库并入队，然后通知外壳刷新。
    pub fn submit_recommendation(&mut self, cx: &mut Context<Self>) {
        let Some(article_id) = self.article_id else {
            return;
        };
        let Some(dialog) = &self.recommend_dialog else {
            return;
        };
        let text = dialog.note.read(cx).value().trim().to_string();
        if text.chars().count() > tela_proto::MAX_RECOMMENDATION_NOTE {
            self.recommend_error = Some(if current().is_en() {
                format!(
                    "Recommendation notes can be up to {} characters (currently {}).",
                    tela_proto::MAX_RECOMMENDATION_NOTE,
                    text.chars().count()
                )
            } else {
                format!(
                    "推荐语最多 {} 字（当前 {} 字）",
                    tela_proto::MAX_RECOMMENDATION_NOTE,
                    text.chars().count()
                )
            });
            cx.notify();
            return;
        }
        let Some(service) = self.recommendations.clone() else {
            self.recommend_error = Some(
                t(
                    "当前装配不支持推荐",
                    "Recommendations are not available in this build",
                )
                .to_string(),
            );
            cx.notify();
            return;
        };
        let note = if text.is_empty() { None } else { Some(text) };
        match service.recommend(article_id, note) {
            Ok(()) => {
                self.close_recommend_dialog();
                self.reload_recommendation();
                self.recommend_notice = Some(t("已推荐。", "Recommended.").to_string());
                cx.emit(ReaderEvent::RecommendationChanged { article_id });
            }
            Err(error) => {
                self.recommend_error = Some(format!(
                    "{}: {error}",
                    t("推荐失败", "Recommendation failed")
                ));
            }
        }
        cx.notify();
    }

    /// 在“编辑推荐”弹窗里撤回这条推荐。
    pub fn confirm_unrecommend(&mut self, cx: &mut Context<Self>) {
        let Some(article_id) = self.article_id else {
            return;
        };
        let Some(service) = self.recommendations.clone() else {
            self.recommend_error = Some(
                t(
                    "当前装配不支持推荐",
                    "Recommendations are not available in this build",
                )
                .to_string(),
            );
            cx.notify();
            return;
        };
        match service.unrecommend(article_id) {
            Ok(()) => {
                self.close_recommend_dialog();
                self.reload_recommendation();
                self.recommend_notice =
                    Some(t("已取消推荐。", "Recommendation withdrawn.").to_string());
                cx.emit(ReaderEvent::RecommendationChanged { article_id });
            }
            Err(error) => {
                self.recommend_error = Some(format!(
                    "{}: {error}",
                    t("取消推荐失败", "Failed to withdraw recommendation")
                ));
            }
        }
        cx.notify();
    }

    /// 从数据源重新读取当前文章的推荐行。
    fn reload_recommendation(&mut self) {
        let Some(article_id) = self.article_id else {
            self.recommendation = None;
            return;
        };
        if self.recommendations.is_none() {
            self.recommendation = None;
            return;
        }
        self.recommendation = self.data.recommendation(article_id).ok().flatten();
    }

    /// 键盘快捷键：`o` 原文 / `c` 对照 / `t` 译文 /
    /// `PageUp`/`PageDown` 按视口滚动 / `↑`/`↓` 逐行滚动 / `r` 重试。
    ///
    /// 正文一次渲染整篇，没有段落分页，所以不再有 `n`/`p` 翻页键；
    /// 一直按 `PageDown` 或 `↓` 就能从开头读到结尾。
    ///
    /// 返回是否发生变化；调用方负责 `cx.notify()`。
    pub fn handle_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        // 推荐弹窗/主题选择器打开时，按键不能被当成视图/翻页快捷键。
        if self.input_locked || self.recommend_dialog.is_some() {
            return false;
        }
        match key {
            "o" => self.set_mode(ViewMode::Original),
            "c" => self.set_mode(ViewMode::Compare),
            "t" => self.set_mode(ViewMode::Translation),
            "up" => self.line_up(),
            "down" => self.line_down(),
            "pagedown" => self.page_down(),
            "pageup" => self.page_up(),
            "r" => {
                self.reload(cx);
                true
            }
            _ => false,
        }
    }

    fn spawn_load(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let request = self.session.request().clone();
        let api = Arc::clone(&self.content);
        let task = cx.spawn(async move |this, cx: &mut AsyncApp| {
            let result = cx
                .background_executor()
                .spawn(async move { api.load_chapter(&request) })
                .await;
            let _ = this.update(cx, |reader, cx| {
                // 文章的快速切换会让旧请求晚到；generation 不匹配就丢弃。
                if reader.generation == generation {
                    reader.session.apply_load_result(result);
                    reader.rebuild_rendered_rows();
                    reader.after_load(cx);
                    cx.notify();
                }
            });
        });
        self.task = Some(task);
    }

    /// 正文就绪后的副作用：下载图片、必要时请求/轮询译文。
    fn after_load(&mut self, cx: &mut Context<Self>) {
        self.start_image_loads(cx);
        self.maybe_translate(cx);
    }

    /// 把当前译文请求从“已请求”集合里移除（手动重试用）。
    fn forget_translation_request(&mut self) {
        if let Some(doc) = self.session.state().document() {
            let key = translation_key(&doc.content_key, &doc.lang);
            self.requested_translations.remove(&key);
        }
    }

    /// 没有译文时自动请求服务端翻译；正在翻译时只轮询，不重复 POST。
    fn maybe_translate(&mut self, cx: &mut Context<Self>) {
        let Some(article_id) = self.article_id else {
            return;
        };
        let Some(doc) = self.session.state().document() else {
            return;
        };
        let status = doc.translation_status;
        if matches!(
            status,
            TranslationStatus::Complete | TranslationStatus::Partial
        ) {
            return;
        }
        if same_language(&doc.source_lang, &doc.lang) {
            return;
        }

        let key = translation_key(&doc.content_key, &doc.lang);
        if !self.requested_translations.insert(key.clone()) {
            return;
        }

        let request = self.session.request().clone();
        let send_request = status == TranslationStatus::Missing;
        self.translation_notice = Some(if send_request {
            t(
                "正在向服务端请求译文，完成前先显示原文…",
                "Requesting a translation from the server; showing the original until it is ready…",
            )
            .to_string()
        } else {
            t(
                "服务端正在翻译，先显示原文…",
                "The server is translating; showing the original for now…",
            )
            .to_string()
        });
        self.spawn_translation(article_id, request, key, send_request, cx);
        cx.notify();
    }

    /// 后台请求翻译并按需轮询；切文章后旧任务的结果会被 generation 丢弃。
    fn spawn_translation(
        &mut self,
        article_id: i64,
        request: ChapterRequest,
        key: String,
        send_request: bool,
        cx: &mut Context<Self>,
    ) {
        let generation = self.generation;
        let api = Arc::clone(&self.content);
        let task = cx.spawn(async move |this, cx: &mut AsyncApp| {
            let mut should_poll = true;
            let mut request_sent = !send_request;
            let mut attempts_used = 0usize;
            let mut offline_notified = false;

            loop {
                // 完全离线：不发 POST，也不查译文状态；只做轻量探活。
                if api.is_offline() {
                    let _ = api.probe_network();
                    let still_current = this
                        .update(cx, |reader, _| {
                            reader.generation == generation && reader.article_id == Some(article_id)
                        })
                        .unwrap_or(false);
                    if !still_current {
                        return;
                    }
                    if api.is_offline() {
                        if !offline_notified {
                            set_translation_notice(
                                &this,
                                cx,
                                generation,
                                article_id,
                                t(
                                    "网络已断开，暂停检查译文；恢复后会自动继续。",
                                    "The network is offline; translation checks are paused and will resume automatically.",
                                ),
                            );
                            offline_notified = true;
                        }
                        cx.background_executor().timer(OFFLINE_PROBE_INTERVAL).await;
                        continue;
                    }
                    offline_notified = false;
                }

                if !request_sent {
                    request_sent = true;
                    let request_api = Arc::clone(&api);
                    let lang = request.lang.clone();
                    let answer = cx
                        .background_executor()
                        .spawn(async move { request_api.request_translation(article_id, &lang) })
                        .await;
                    match answer {
                        Ok(answer) => match answer.status {
                            // 服务端说已经就绪：立即取一次译本对象。
                            TranslationAnswerStatus::Ready => should_poll = false,
                            TranslationAnswerStatus::Running | TranslationAnswerStatus::Waiting => {
                            }
                            TranslationAnswerStatus::Refused => {
                                let notice = t(
                                    "今日翻译额度已用完，译文明天恢复；现在可以读原文。",
                                    "Today's translation quota is used up; translations resume tomorrow. You can read the original now.",
                                );
                                set_translation_notice(&this, cx, generation, article_id, notice);
                                return;
                            }
                            TranslationAnswerStatus::Unavailable
                            | TranslationAnswerStatus::Unknown => {
                                let notice = t(
                                    "服务端没有提供这篇的翻译（作者关闭翻译或正文为空）。",
                                    "The server has no translation for this article (the author disabled translation or the body is empty).",
                                );
                                set_translation_notice(&this, cx, generation, article_id, notice);
                                return;
                            }
                        },
                        Err(error) => {
                            // 网络断了：保留任务，恢复后重新 POST 一次。
                            if api.is_offline() {
                                request_sent = false;
                                continue;
                            }
                            let notice = format!(
                                "{}: {error}",
                                t("翻译请求失败", "Translation request failed")
                            );
                            set_translation_notice(&this, cx, generation, article_id, &notice);
                            return;
                        }
                    }
                }

                let attempts = if should_poll {
                    TRANSLATION_POLL_ATTEMPTS
                } else {
                    1
                };
                if attempts_used >= attempts {
                    break;
                }
                let delay = if attempts_used == 0 {
                    Duration::from_millis(600)
                } else {
                    TRANSLATION_POLL_INTERVAL
                };
                cx.background_executor().timer(delay).await;
                // 等待期间断网：这次不消耗轮询次数，回到顶部进入离线等待。
                if api.is_offline() {
                    continue;
                }
                attempts_used += 1;

                let request_api = Arc::clone(&api);
                let next_request = request.clone();
                // 轮询译文必须绕过本地缓存，否则 pending 快照永远不变；
                // `refresh_chapter` 只查译文状态，不重复下载不可变正文。
                let result = cx
                    .background_executor()
                    .spawn(async move { request_api.refresh_chapter(&next_request) })
                    .await;
                let Ok(chapter) = result else {
                    continue;
                };

                let document = ReaderDocument::from_chapter(&request, &chapter);
                let status = document.translation_status;
                let done = matches!(
                    status,
                    TranslationStatus::Complete | TranslationStatus::Partial
                );
                let missing = matches!(status, TranslationStatus::Missing);
                let key = key.clone();
                let update = this.update(cx, |reader, cx| {
                    if reader.generation != generation || reader.article_id != Some(article_id) {
                        return;
                    }
                    reader.session.apply_load_result(Ok(chapter));
                    reader.rebuild_rendered_rows();
                    reader.translation_notice = Some(translation_notice_for(status));
                    if done {
                        reader.requested_translations.remove(&key);
                    }
                    reader.start_image_loads(cx);
                    cx.notify();
                });
                if update.is_err() {
                    return;
                }
                if done {
                    return;
                }
                // `Ready` 但加载后仍没有译本对象：不再空转轮询，交给用户按 r 重试。
                if !should_poll && missing {
                    let notice = t(
                        "译文请求已提交，服务端生成后可重新打开或按 r 重试。",
                        "Translation requested. Once the server finishes, reopen the article or press r to retry.",
                    );
                    set_translation_notice(&this, cx, generation, article_id, notice);
                    return;
                }
            }

            if should_poll {
                let notice = t(
                    "译文仍在生成中，可稍后按 r 重试。",
                    "The translation is still being generated; press r to retry later.",
                );
                set_translation_notice(&this, cx, generation, article_id, notice);
            }
        });
        self.translation_task = Some(task);
    }

    /// 收集当前文档里的图片，逐个在后台带认证下载。
    fn start_image_loads(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.session.state().document() else {
            return;
        };
        let sources: Vec<String> = doc.image_sources.clone();
        if sources.is_empty() {
            return;
        }

        for src in sources {
            let cached = self
                .image_cache
                .lock()
                .map(|cache| cache.contains_key(&src))
                .unwrap_or(false);
            if cached {
                continue;
            }
            let already_loading = self
                .image_pending
                .lock()
                .map(|mut pending| !pending.insert(src.clone()))
                .unwrap_or(false);
            if already_loading {
                continue;
            }

            let api = Arc::clone(&self.content);
            let cache = Arc::clone(&self.image_cache);
            let pending = Arc::clone(&self.image_pending);
            let load_src = src.clone();
            let task = cx.spawn(async move |this, cx: &mut AsyncApp| {
                let result = cx
                    .background_executor()
                    .spawn(async move { api.load_image(&load_src) })
                    .await;
                if let Ok(bytes) = result
                    && let Some(image) = decode_image(&bytes)
                    && let Ok(mut cache) = cache.lock()
                {
                    cache.insert(src.clone(), image);
                }
                if let Ok(mut pending) = pending.lock() {
                    pending.remove(&src);
                }
                let _ = this.update(cx, |_, cx| cx.notify());
            });
            self.image_tasks.push(task);
        }

        // 任务句柄只为保活；长期阅读不需要无限增长。
        if self.image_tasks.len() > 128 {
            self.image_tasks.drain(0..64);
        }
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.tela_theme();
        let colors = &theme.colors;
        if !self.has_selection() {
            return v_flex()
                .w_full()
                .gap_1()
                .p_4()
                .bg(hsla(colors.surface))
                .border_b_1()
                .border_color(hsla(theme.borders.divider))
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t("阅读", "Read")),
                )
                .child(div().text_xs().text_color(hsla(colors.muted)).child(t(
                    "从中间列表选择一篇文章开始阅读",
                    "Choose an article from the list to start reading",
                )));
        }

        let title = self
            .title
            .clone()
            .unwrap_or_else(|| t("阅读", "Reader").to_string());
        let total_paragraphs = self.session.total_paragraphs();
        // 正文一次渲染整篇，顶部不再出现页码：只留译文状态与段落总数。
        // 收藏的网页没有译文（本地抽取的正文就是原文），改为展示“收藏的网页”。
        let status_line = if self.bookmark_id.is_some() {
            let state = self.session.state().status_label();
            if total_paragraphs > 0 && self.session.state().is_ready() {
                if current().is_en() {
                    format!("Bookmarked page · {total_paragraphs} paragraphs")
                } else {
                    format!("收藏的网页 · 共 {total_paragraphs} 段")
                }
            } else {
                state
            }
        } else {
            let status = self.session.state().status_label();
            if total_paragraphs > 0 {
                if current().is_en() {
                    format!("{status} · {total_paragraphs} paragraphs")
                } else {
                    format!("{status} · 共 {total_paragraphs} 段")
                }
            } else {
                status
            }
        };
        let mode = self.session.mode();
        let is_bookmark = self.bookmark_id.is_some();

        let mut modes = Vec::new();
        for option in ViewMode::ALL {
            let active = mode == option;
            modes.push(
                div()
                    .id(format!("reader-mode-{}", option.as_str()))
                    .role(Role::Button)
                    .aria_label(option.label())
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .when(active, |element| {
                        element
                            .bg(hsla(colors.accent))
                            .text_color(hsla(colors.on_accent))
                    })
                    .when(!active, |element| {
                        element.hover(|style| style.bg(hsla(colors.selected)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.set_mode(option) {
                            cx.notify();
                        }
                    }))
                    .child(option.label()),
            );
        }

        let notice = self.translation_notice.clone();
        let link_notice = self.link_notice.clone();
        let recommend_notice = self.recommend_notice.clone();
        let can_open_original = self.article_url.is_some();
        let show_recommend = self.recommendations.is_some() && self.article_id.is_some();

        v_flex()
            .w_full()
            .gap_2()
            .p_4()
            .bg(hsla(colors.surface))
            .border_b_1()
            .border_color(hsla(theme.borders.divider))
            .child(
                h_flex()
                    .items_start()
                    .justify_between()
                    .gap_4()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_lg()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .truncate()
                                            .child(title),
                                    )
                                    .when(can_open_original, |row| {
                                        row.child(
                                            h_flex()
                                                .id("reader-open-original")
                                                .role(Role::Button)
                                                .aria_label(t("打开原文", "Open original"))
                                                .px_2()
                                                .py_1()
                                                .gap_1()
                                                .items_center()
                                                .rounded_md()
                                                .border_1()
                                                .border_color(hsla(theme.borders.border))
                                                .text_sm()
                                                .text_color(hsla(colors.subtle))
                                                .cursor_pointer()
                                                .hover(|style| {
                                                    style
                                                        .bg(hsla(colors.selected))
                                                        .text_color(hsla(colors.accent))
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.open_original(cx);
                                                }))
                                                .child(icon_element(
                                                    &theme.icons.external,
                                                    hsla(colors.subtle),
                                                    px(14.),
                                                )),
                                        )
                                    })
                                    .when(show_recommend, |row| {
                                        row.child(self.recommend_button(&theme, cx))
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(hsla(colors.subtle))
                                    .child(status_line),
                            )
                            .when_some(notice, |element, notice| {
                                element.child(
                                    div()
                                        .text_xs()
                                        .text_color(hsla(colors.warning))
                                        .child(notice),
                                )
                            })
                            .when_some(recommend_notice, |element, notice| {
                                element.child(
                                    div()
                                        .text_xs()
                                        .text_color(hsla(colors.accent))
                                        .child(notice),
                                )
                            })
                            .when_some(link_notice, |element, notice| {
                                element.child(
                                    div()
                                        .text_xs()
                                        .text_color(hsla(colors.danger))
                                        .child(notice),
                                )
                            }),
                    )
                    // 收藏的网页没有译文：不显示 o/c/t 视图切换，避免出现两列相同内容。
                    .child(h_flex().items_center().gap_1().children(if is_bookmark {
                        Vec::new()
                    } else {
                        modes
                    })),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(hsla(colors.muted))
                    .child(if self.reading_mode {
                        t(
                            "Ctrl+R 退出阅读模式 · o/c/t 视图 · ↑/↓ 逐行 · PgUp/PgDn 滚动",
                            "Ctrl+R exit reading mode · o/c/t view · ↑/↓ line · PgUp/PgDn scroll",
                        )
                    } else if is_bookmark {
                        t(
                            "Ctrl+R 阅读模式 · Shift+R 检查更新 · Shift+B 继续收藏 · j/k 文章 · ↑/↓ 逐行 · PgUp/PgDn 滚动",
                            "Ctrl+R reading mode · Shift+R check for updates · Shift+B bookmark · j/k article · ↑/↓ line · PgUp/PgDn scroll",
                        )
                    } else {
                        t(
                            "Ctrl+R 阅读模式 · o/c/t 视图 · j/k 文章 · Shift+j/k 博客 · Shift+B 收藏网址 · Shift+R 刷新 · ↑/↓ 逐行 · PgUp/PgDn 滚动",
                            "Ctrl+R reading mode · o/c/t view · j/k article · Shift+j/k subscription · Shift+B bookmark URL · Shift+R refresh · ↑/↓ line · PgUp/PgDn scroll",
                        )
                    }),
            )
    }

    /// 标题旁的“推荐/已推荐”按钮：点击打开填写推荐理由的弹窗。
    fn recommend_button(&self, theme: &TelaTheme, cx: &mut Context<Self>) -> AnyElement {
        let colors = &theme.colors;
        let recommended = self.recommendation.is_some();
        let label = if recommended {
            t("已推荐", "Recommended")
        } else {
            t("推荐", "Recommend")
        };
        h_flex()
            .id("reader-recommend")
            .role(Role::Button)
            .aria_label(if recommended {
                t("修改或取消推荐", "Edit or withdraw recommendation")
            } else {
                t("推荐这篇文章", "Recommend this article")
            })
            .px_3()
            .py_1()
            .gap_1()
            .items_center()
            .rounded_full()
            .border_1()
            .border_color(hsla(if recommended {
                colors.accent
            } else {
                theme.borders.border
            }))
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .when(recommended, |element| {
                element
                    .bg(hsla(colors.accent))
                    .text_color(hsla(colors.on_accent))
            })
            .when(!recommended, |element| {
                element.text_color(hsla(colors.subtle)).hover(|style| {
                    style
                        .bg(hsla(colors.selected))
                        .text_color(hsla(colors.accent))
                })
            })
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_recommend_dialog(window, cx);
            }))
            .child(icon_element(
                &theme.icons.recommendation,
                hsla(if recommended {
                    colors.on_accent
                } else {
                    colors.subtle
                }),
                px(14.),
            ))
            .child(label)
            .into_any_element()
    }

    fn body(&self, viewport_width: Pixels, cx: &mut Context<Self>) -> Div {
        let theme = cx.tela_theme();
        if !self.has_selection() {
            return self.centered_note(
                t("选择一篇文章开始阅读", "Choose an article to start reading"),
                t(
                    "左侧选订阅，中间选文章。",
                    "Pick a subscription on the left, then an article in the middle.",
                ),
                &theme,
            );
        }
        match self.session.state() {
            ReaderState::Loading => self.centered_note(
                t("加载中…", "Loading…"),
                t("正在取回正文与译文。", "Fetching the text and translation."),
                &theme,
            ),
            ReaderState::Empty => self.centered_note(
                t("本章没有正文", "This chapter has no content"),
                t(
                    "服务端返回了空章节，这不是错误；可以换一篇文章。",
                    "The server returned an empty chapter. This is not an error; try another article.",
                ),
                &theme,
            ),
            ReaderState::Failed { message, retries } => {
                let detail = if current().is_en() {
                    format!("{message} (retried {retries} times)")
                } else {
                    format!("{message}（已重试 {retries} 次）")
                };
                self.error_body(&detail, &theme, cx)
            }
            ReaderState::Ready(_) => self.ready_body(viewport_width, &theme),
        }
    }

    fn ready_body(&self, viewport_width: Pixels, theme: &TelaTheme) -> Div {
        let mode = self.session.mode();
        // 整篇一次渲染：不分页、不切页，一直按 PgDn / ↓ 就能读到结尾。
        // 行文本用缓存好的 SharedString，滚动时不会重新解析 HTML。
        let rows = &self.rendered_rows;
        let list = v_flex()
            .id("reader-scroll")
            .flex_1()
            .min_h_0()
            .items_center()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_handle)
            .px_6()
            .py_4();

        // 正文列宽：常态保持原来的 760px 单栏行宽 / 对照视图满宽；
        // `Ctrl+R` 阅读模式下整列按窗口全宽的 70% 居中，两侧列表已由外壳收拢。
        let mut column = if let Some(width) = self.content_width(viewport_width) {
            v_flex().w(width).items_center()
        } else {
            v_flex().w_full().items_center()
        };

        if rows.is_empty() {
            column = column.child(
                div()
                    .text_sm()
                    .text_color(hsla(theme.colors.muted))
                    .child(t(
                        "这篇文章没有可显示的段落。",
                        "This article has no paragraphs to display.",
                    )),
            );
        } else {
            column = column.child(self.column_header(mode, theme));
            for row in rows {
                column = column.child(self.row_block(row, mode, theme));
            }
            // 结尾标记：给读者一个明确的“读完了”信号，避免以为还有内容没加载。
            column = column.child(
                div()
                    .w_full()
                    .when(!self.reading_mode, |element| {
                        element.max_w(px(READING_MAX_WIDTH))
                    })
                    .pt_8()
                    .pb_4()
                    .text_xs()
                    .text_center()
                    .text_color(hsla(theme.colors.muted))
                    .child(t("— 全文完 —", "— End of article —")),
            );
        }
        v_flex().flex_1().min_h_0().child(list.child(column))
    }

    /// 顶部只出现一次的列标题（原文 / 译文）。
    fn column_header(&self, mode: ViewMode, theme: &TelaTheme) -> Div {
        let Some(doc) = self.session.state().document() else {
            return div().w_full();
        };
        // 本地收藏的网页可能没有声明语言：只显示「原文」，不留一个空的「· 」。
        let original = if doc.source_lang.trim().is_empty() {
            t("原文", "Original").to_string()
        } else {
            format!(
                "{} · {}",
                t("原文", "Original"),
                language_label(&doc.source_lang)
            )
        };
        let translated = if doc.lang.trim().is_empty() {
            t("译文", "Translation").to_string()
        } else {
            format!(
                "{} · {}",
                t("译文", "Translation"),
                language_label(&doc.lang)
            )
        };

        let label = |text: String| {
            div()
                .text_xs()
                .text_color(hsla(theme.colors.muted))
                .child(text)
        };
        let divider = hsla(theme.borders.divider);

        match mode {
            ViewMode::Compare => h_flex()
                .w_full()
                .items_center()
                .pb_2()
                .border_b_1()
                .border_color(divider)
                .child(div().flex_1().min_w_0().pr_6().child(label(original)))
                .child(div().w(px(1.)).h(px(12.)).bg(divider))
                .child(div().flex_1().min_w_0().pl_6().child(label(translated))),
            ViewMode::Original => v_flex()
                .w_full()
                .when(!self.reading_mode, |element| {
                    element.max_w(px(READING_MAX_WIDTH))
                })
                .pb_2()
                .border_b_1()
                .border_color(divider)
                .child(label(original)),
            ViewMode::Translation => v_flex()
                .w_full()
                .when(!self.reading_mode, |element| {
                    element.max_w(px(READING_MAX_WIDTH))
                })
                .pb_2()
                .border_b_1()
                .border_color(divider)
                .child(label(translated)),
        }
    }

    fn row_block(&self, row: &RenderedRow, mode: ViewMode, theme: &TelaTheme) -> Div {
        let original = self.block_view(
            format!("reader-original-{}", row.index),
            row.original_html.clone(),
            &row.tag,
            theme,
        );

        // 缺译文时回退原文（代码/图片/超额段落仍然可读）；顶部状态条会说明
        // 整篇存在未翻译段落，不在每段中间插占位句。
        let translation = self.block_view(
            format!("reader-translation-{}", row.index),
            row.translation_html.clone(),
            &row.tag,
            theme,
        );

        match mode {
            ViewMode::Original => v_flex()
                .w_full()
                .when(!self.reading_mode, |element| {
                    element.max_w(px(READING_MAX_WIDTH))
                })
                .py_3()
                .child(original),
            ViewMode::Translation => v_flex()
                .w_full()
                .when(!self.reading_mode, |element| {
                    element.max_w(px(READING_MAX_WIDTH))
                })
                .py_3()
                .child(translation),
            // 对照：块级对齐 + 原文/译文之间一道竖线；不再给每段加标签或横线。
            // 纵向留白放在两列内部，竖线才能跨行连续，不被段间距切断。
            ViewMode::Compare => h_flex()
                .w_full()
                .items_stretch()
                .child(v_flex().flex_1().min_w_0().py_3().pr_6().child(original))
                .child(div().w(px(1.)).bg(hsla(theme.borders.divider)))
                .child(v_flex().flex_1().min_w_0().py_3().pl_6().child(translation)),
        }
    }

    /// 一个块 → 富文本元素；代码块单独渲染，其余按 HTML（标题/引用/链接/表格/图片）。
    fn block_view(
        &self,
        id: String,
        html: SharedString,
        tag: &str,
        theme: &TelaTheme,
    ) -> AnyElement {
        let is_code = tag == "pre" || html.trim_start().to_ascii_lowercase().starts_with("<pre");
        if is_code {
            return self.code_block(id, preformatted_text(&html), theme);
        }
        self.rich_text(id, html, theme).into_any_element()
    }

    /// 等宽代码块；避免 GPUI 把 `<pre><code>` 当成行内代码画出浅色圆角条。
    fn code_block(&self, id: String, code: String, theme: &TelaTheme) -> AnyElement {
        let typography = &theme.typography;
        let code_size = (typography.body_size * 0.88).clamp(11.0, 20.0);
        v_flex()
            .id(id)
            .w_full()
            .min_w_0()
            .rounded_md()
            .bg(hsla(theme.colors.code_background))
            .border_1()
            .border_color(hsla(theme.borders.border))
            .p_3()
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .when_some(typography.mono_font.clone(), |element, font| {
                        element.font_family(font)
                    })
                    .text_size(px(code_size))
                    .line_height(relative(1.6))
                    .text_color(hsla(theme.colors.code_text))
                    .child(code)
                    .overflow_x_scrollbar(),
            )
            .into_any_element()
    }

    /// 一个块 → 富文本元素；标题、引用、链接、表格和图片按原 HTML 渲染。
    fn rich_text(&self, id: String, html: SharedString, theme: &TelaTheme) -> impl IntoElement {
        let cache = Arc::clone(&self.image_cache);
        let typography = &theme.typography;
        TextView::html(ElementId::Name(id.into()), html)
            .style(text_style(theme))
            .selectable(true)
            .w_full()
            .text_size(px(typography.body_size))
            .line_height(relative(typography.line_height))
            .when_some(typography.body_font.clone(), |element, font| {
                element.font_family(font)
            })
            .image_source(move |uri| {
                let src = uri.as_ref();
                // 内联 data: 图由 GPUI 自己处理。
                if src.starts_with("data:") {
                    return ImageSource::from(src.to_string());
                }
                match cache.lock().ok().and_then(|cache| cache.get(src).cloned()) {
                    Some(image) => ImageSource::Image(image),
                    // 还没下载完：先不占位，下载完成后 notify 重绘。
                    None => ImageSource::Custom(Arc::new(
                        |_: &mut Window, _: &mut App| -> Option<
                            Result<Arc<RenderImage>, ImageCacheError>,
                        > { None },
                    )),
                }
            })
    }

    /// 推荐弹窗（窗口级模态）：标题、推荐语输入框、提示与按钮。
    fn recommend_dialog_layer(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(dialog) = &self.recommend_dialog else {
            return div().into_any_element();
        };
        let theme = cx.tela_theme();
        let colors = &theme.colors;
        let editing = dialog.editing;
        let note = dialog.note.clone();
        let focus_note = note.clone();
        let error = self.recommend_error.clone();

        let textarea = InputBase::new("reader-recommend-note")
            .w_full()
            .h(px(132.))
            .px_3()
            .py_2()
            .rounded_md()
            .border_1()
            .border_color(hsla(theme.borders.border))
            .bg(hsla(colors.background))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                focus_note.update(cx, |state, cx| state.focus(window, cx));
            })
            .child(div().size_full().child(Textarea::new(&note)));

        let cancel = div()
            .id("reader-recommend-cancel")
            .role(Role::Button)
            .aria_label(t("取消", "Cancel"))
            .px_3()
            .py_2()
            .rounded_full()
            .border_1()
            .border_color(hsla(theme.borders.border))
            .text_sm()
            .text_color(hsla(colors.subtle))
            .cursor_pointer()
            .hover(|style| {
                style
                    .bg(hsla(colors.selected))
                    .text_color(hsla(colors.text))
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_recommend_dialog();
                cx.notify();
            }))
            .child(t("取消", "Cancel"));

        let submit = h_flex()
            .id("reader-recommend-submit")
            .role(Role::Button)
            .aria_label(if editing {
                t("保存推荐", "Save recommendation")
            } else {
                t("推荐", "Recommend")
            })
            .px_4()
            .py_2()
            .gap_1()
            .items_center()
            .rounded_full()
            .bg(hsla(colors.accent))
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(hsla(colors.on_accent))
            .cursor_pointer()
            .hover(|style| style.opacity(0.85))
            .on_click(cx.listener(|this, _, _, cx| this.submit_recommendation(cx)))
            .child(icon_element(
                &theme.icons.button,
                hsla(colors.on_accent),
                px(12.),
            ))
            .child(if editing {
                t("保存", "Save")
            } else {
                t("推荐", "Recommend")
            });

        let unrecommend = h_flex()
            .id("reader-recommend-unrecommend")
            .role(Role::Button)
            .aria_label(t("取消推荐", "Withdraw recommendation"))
            .px_3()
            .py_2()
            .gap_1()
            .items_center()
            .rounded_full()
            .text_sm()
            .text_color(hsla(colors.danger))
            .cursor_pointer()
            .hover(|style| {
                style
                    .bg(hsla(colors.danger))
                    .text_color(hsla(colors.background))
            })
            .on_click(cx.listener(|this, _, _, cx| this.confirm_unrecommend(cx)))
            .child(icon_element(
                &theme.icons.remove,
                hsla(colors.danger),
                px(12.),
            ))
            .child(t("取消推荐", "Withdraw recommendation"));

        let close_this = cx.entity().downgrade();
        let submit_this = cx.entity().downgrade();
        let popup = DialogPopup::new()
            .w(px(540.))
            .p_5()
            .gap_3()
            .flex()
            .flex_col()
            .items_stretch()
            .rounded_lg()
            .border_1()
            .border_color(hsla(theme.borders.border))
            .bg(hsla(colors.surface))
            .text_color(hsla(colors.text))
            .when_some(theme.typography.ui_font.clone(), |element, font| {
                element.font_family(font)
            })
            .child(
                DialogTitle::new()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if editing {
                        t("编辑推荐", "Edit recommendation")
                    } else {
                        t("推荐给你的读者", "Recommend to your readers")
                    }),
            )
            .child(
                DialogDescription::new()
                    .mt_1()
                    .text_xs()
                    .text_color(hsla(colors.muted))
                    .child(t(
                        "推荐语会显示在你的个人页，作者也能看到；可以留空。",
                        "The note appears on your profile and the author can see it. It can be left empty.",
                    )),
            )
            .child(div().mt_3().child(textarea))
            .when_some(error, |element, error| {
                element.child(
                    div()
                        .mt_2()
                        .text_xs()
                        .text_color(hsla(colors.danger))
                        .child(error),
                )
            })
            .child(
                div()
                    .mt_2()
                    .text_xs()
                    .text_color(hsla(colors.muted))
                    .child(if current().is_en() {
                        format!(
                            "Up to {} characters",
                            tela_proto::MAX_RECOMMENDATION_NOTE
                        )
                    } else {
                        format!("最多 {} 字", tela_proto::MAX_RECOMMENDATION_NOTE)
                    }),
            )
            .child(
                h_flex()
                    .mt_4()
                    .items_center()
                    .justify_between()
                    .child(if editing {
                        unrecommend.into_any_element()
                    } else {
                        div().into_any_element()
                    })
                    .child(h_flex().gap_2().child(cancel).child(submit)),
            );

        Dialog::new(cx)
            .open(true)
            // 焦点在输入框时 Enter 由 Textarea 自己处理（换行）；焦点在按钮上时
            // Enter 等同提交。提交失败要保留弹窗，所以这里不让 Dialog 自行关闭。
            .on_ok(move |_, _, cx| {
                let _ = submit_this.update(cx, |reader, cx| reader.submit_recommendation(cx));
                false
            })
            .on_open_change(move |open, _, _, cx| {
                if open {
                    return;
                }
                let _ = close_this.update(cx, |reader, cx| {
                    reader.close_recommend_dialog();
                    cx.notify();
                });
            })
            .backdrop(
                DialogBackdrop::new()
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x000000aa)),
            )
            .popup(popup)
            .into_any_element()
    }

    fn centered_note(&self, title: &str, detail: &str, theme: &TelaTheme) -> Div {
        v_flex()
            .flex_1()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .p_8()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.to_string()),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(hsla(theme.colors.muted))
                    .child(detail.to_string()),
            )
    }

    fn error_body(&self, detail: &str, theme: &TelaTheme, cx: &mut Context<Self>) -> Div {
        v_flex()
            .flex_1()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .p_8()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(hsla(theme.colors.danger))
                    .child(t("正文加载失败", "Failed to load the article")),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(hsla(theme.colors.subtle))
                    .child(detail.to_string()),
            )
            .child(
                h_flex()
                    .id("reader-retry")
                    .role(Role::Button)
                    .aria_label(t("重试", "Retry"))
                    .px_3()
                    .py_2()
                    .gap_1()
                    .items_center()
                    .rounded_md()
                    .bg(hsla(theme.colors.accent))
                    .text_color(hsla(theme.colors.on_accent))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.reload(cx);
                    }))
                    .child(icon_element(
                        &theme.icons.button,
                        hsla(theme.colors.on_accent),
                        px(12.),
                    ))
                    .child(t("重试", "Retry")),
            )
    }
}

impl Render for ReaderView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focused {
            window.focus(&self.focus, cx);
            self.focused = true;
        }
        let theme = cx.tela_theme();
        // ↑/↓ 的滚动步长跟随正文字号与行高，换主题/放大字体时保持一致。
        self.line_height = px(theme.typography.body_size * theme.typography.line_height);
        let header = self.header(cx);
        let body = self.body(window.viewport_size().width, cx);
        let recommend_dialog = self.recommend_dialog_layer(cx);
        v_flex()
            .id("reader-root")
            .size_full()
            .bg(hsla(theme.colors.background))
            .text_color(hsla(theme.colors.text))
            .when_some(theme.typography.ui_font.clone(), |element, font| {
                element.font_family(font)
            })
            .track_focus(&self.focus)
            .focusable()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                // `Ctrl/Alt/Cmd` 组合交给外壳（例如 `Ctrl+R` 切换阅读模式）；
                // 阅读面板不能把 `Ctrl+R` 当成 `r` 重试，否则会与阅读模式打架。
                let modifiers = event.keystroke.modifiers;
                if modifiers.control || modifiers.alt || modifiers.platform {
                    return;
                }
                // `Shift+R` 交给上层从来源刷新（收藏网页重新抓取、文章重新同步）；
                // 单独的 `r` 仍然是本地缓存上的重试。
                if event.keystroke.key.eq_ignore_ascii_case("r") && modifiers.shift {
                    if !this.input_locked && this.recommend_dialog.is_none() {
                        cx.emit(ReaderEvent::RefreshRequested);
                    }
                    return;
                }
                if this.handle_key(&event.keystroke.key, cx) {
                    cx.notify();
                }
            }))
            .on_click(cx.listener(|this, _, window, cx| {
                window.focus(&this.focus, cx);
            }))
            .child(header)
            .child(body)
            .child(recommend_dialog)
    }
}

impl EventEmitter<ReaderEvent> for ReaderView {}

/// 阅读模式下的正文列宽：窗口全宽的 70%（需求见 issue #10）。
fn reading_mode_content_width(viewport_width: Pixels) -> Pixels {
    px(viewport_width.as_f32() * READING_MODE_WIDTH_RATIO)
}

/// 一次 PageUp/PageDown 的滚动距离：视口高度减去少量重叠，避免行被切断。
fn page_step(viewport: Pixels) -> Pixels {
    if viewport > px(96.) {
        viewport - px(48.)
    } else {
        px(80.)
    }
}

/// 正文富文本样式：颜色与字体全部来自主题。
///
/// `TextViewStyle` 没有单独的引用色，基类把引用块画成 `muted_foreground`，
/// 所以这里把主题的 `quote` 接到 muted 上；正文里其余弱化文字（h6）也跟着它，
/// 视觉上仍是一类「次要文字」。
fn text_style(theme: &TelaTheme) -> TextViewStyle {
    let colors = &theme.colors;
    let typography = &theme.typography;
    let inline_code = HighlightStyle {
        background_color: Some(hsla(colors.code_background)),
        color: Some(hsla(colors.code_text)),
        ..Default::default()
    };
    let heading_color = hsla(colors.heading);
    let heading_font = typography
        .heading_font
        .clone()
        .or_else(|| typography.body_font.clone());
    let body_size = typography.body_size;
    let heading_scale = typography.heading_scale;
    TextViewStyle::default()
        .with_foreground(hsla(colors.text))
        .with_muted_foreground(hsla(colors.quote))
        .with_link(hsla(colors.link))
        .with_selection(hsla(colors.selection))
        .with_code_background(hsla(colors.code_background))
        .with_border(hsla(theme.borders.border))
        .with_inline_code(inline_code)
        .with_paragraph_gap(rems(typography.paragraph_gap))
        .with_heading(move |level| {
            // 与 gpui-base 的默认层级保持同样的比例，只做整体缩放与换字体/颜色。
            let scale = match level {
                1 => 1.8,
                2 => 4. / 3.,
                3 => 17. / 15.,
                4 => 1.0,
                5 => 14. / 15.,
                _ => 13. / 15.,
            };
            let mut style = StyleRefinement::default()
                .text_size(px(body_size * scale * heading_scale))
                .text_color(heading_color);
            if let Some(font) = &heading_font {
                style = style.font_family(font.clone());
            }
            style
        })
        .with_dark(theme.is_dark())
}

/// `(contentKey, lang)` → 去重键。
fn translation_key(content_key: &str, lang: &str) -> String {
    format!("{content_key}\u{1f}{lang}")
}

/// 源语言与目标语言是否相同（相同就不必请求翻译）。
fn same_language(source: &str, target: &str) -> bool {
    let source = source.trim().replace('_', "-").to_ascii_lowercase();
    let target = target.trim().replace('_', "-").to_ascii_lowercase();
    if source.is_empty() || target.is_empty() {
        return false;
    }
    if source == target {
        return true;
    }
    // `en` / `en-US` 这类同语种写法等价；中文必须区分简繁。
    if source.starts_with("zh") || target.starts_with("zh") {
        return false;
    }
    source.split('-').next() == target.split('-').next()
}

/// 译文状态 → 顶部提示。
fn translation_notice_for(status: TranslationStatus) -> String {
    match status {
        TranslationStatus::Complete => t("译文已就绪。", "Translation ready.").to_string(),
        TranslationStatus::Partial => t(
            "译文部分缺失；未翻译段落显示原文。",
            "Translation incomplete; untranslated paragraphs show the original.",
        )
        .to_string(),
        TranslationStatus::Pending => t(
            "服务端正在翻译，先显示原文…",
            "The server is translating; showing the original for now…",
        )
        .to_string(),
        TranslationStatus::Missing => t(
            "本章暂无译文，已显示原文。",
            "No translation for this chapter; showing the original.",
        )
        .to_string(),
    }
}

/// 在后台任务里设置提示（只有当前文章仍匹配时才写）。
fn set_translation_notice(
    this: &WeakEntity<ReaderView>,
    cx: &mut AsyncApp,
    generation: u64,
    article_id: i64,
    notice: &str,
) {
    let notice = notice.to_string();
    let _ = this.update(cx, |reader, cx| {
        if reader.generation == generation && reader.article_id == Some(article_id) {
            reader.translation_notice = Some(notice);
            cx.notify();
        }
    });
}

/// 按文件头识别图片格式（服务端图片是 `/img/…`，没有扩展名可用）。
fn decode_image(bytes: &[u8]) -> Option<Arc<Image>> {
    if bytes.is_empty() {
        return None;
    }
    let format = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        ImageFormat::Png
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        ImageFormat::Jpeg
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        ImageFormat::Gif
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        ImageFormat::Webp
    } else if bytes.starts_with(b"BM") {
        ImageFormat::Bmp
    } else if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        ImageFormat::Tiff
    } else if bytes.starts_with(b"\0\0\x01\0") {
        ImageFormat::Ico
    } else if looks_like_svg(bytes) {
        ImageFormat::Svg
    } else {
        return None;
    };
    Some(Arc::new(Image::from_bytes(format, bytes.to_vec())))
}

/// SVG 可能是 `<svg`，也可能先出现 XML 声明或注释。
fn looks_like_svg(bytes: &[u8]) -> bool {
    let start = bytes
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .unwrap_or(0);
    let rest = &bytes[start..];
    rest.starts_with(b"<svg")
        || rest.starts_with(b"<?xml")
        || rest.starts_with(b"<!--")
        || rest.starts_with(b"<!DOCTYPE svg")
}

/// 语言码 → 人类可读名称。
fn language_label(code: &str) -> &str {
    match code {
        "zh-Hans" | "zh-hans" | "zh-CN" | "zh-cn" => "简体中文",
        "zh-Hant" | "zh-hant" | "zh-TW" | "zh-tw" | "zh-HK" | "zh-hk" => "繁體中文",
        "en" | "en-US" | "en-us" => "English",
        "fr" | "fr-FR" | "fr-fr" => "Français",
        "ja" | "ja-JP" | "ja-jp" => "日本語",
        other => other,
    }
}

#[cfg(test)]
mod reading_mode_width_tests {
    use gpui_kit::px;

    use super::reading_mode_content_width;

    #[test]
    fn reading_mode_content_width_is_seventy_percent_of_the_viewport() {
        assert_eq!(reading_mode_content_width(px(1280.)), px(896.));
        assert_eq!(reading_mode_content_width(px(1000.)), px(700.));
    }
}
