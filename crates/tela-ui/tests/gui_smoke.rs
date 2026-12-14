//! S0 GUI 冒烟：用 GPUI 的真实测试 harness 打开窗口、渲染一帧、断言视图状态。
//!
//! 为什么不用 `gpui-kit/test-support`：GPUI 1.0 默认后端是官方 `gpui 0.3.0`，
//! 它自带的 test-support 已足以提供 `#[gpui::test]` 与 `TestAppContext`；
//! Kit 的 `test-support` 还会额外打开 base / component 的测试辅助，这里用不到。
//! 元素级视觉断言由 S2/S3 的纯视图模型测试 + 真实窗口截图承担。
//!
//! 运行：`cargo test -p tela-ui --features gui-test --test gui_smoke`

use gpui::{AppContext, Entity, Render, Size, TestAppContext, Window, px, size};

fn open_window<V: Render>(
    cx: &mut TestAppContext,
    window_size: Option<Size<gpui::Pixels>>,
    build: impl FnOnce(&mut Window, &mut gpui::App) -> Entity<V>,
) -> (gpui::AnyWindowHandle, Entity<V>) {
    // `gpui_kit::open_window` is asynchronous since 1.0; tests use the
    // synchronous test windows and mount the same Base Root around the view.
    let mut content = None;
    let build = |window: &mut Window, cx: &mut gpui::Context<gpui_kit::base::Root>| {
        let view = build(window, cx);
        content = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    };
    let window = match window_size {
        Some(window_size) => cx.open_window(window_size, build),
        None => cx.add_window(build),
    };
    (window.into(), content.expect("the window ran its builder"))
}

#[gpui::test]
fn boots_and_renders_a_window(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);

    let (window, view) = open_window(cx, Some(size(px(1100.), px(720.))), |_, cx| {
        cx.new(|_| tela_ui::gui::BootView::new())
    });

    cx.update_window(window, |_, window, cx| {
        // 完成一帧：窗口、元素树与绘制资源都必须真实初始化。
        window.draw(cx).clear(cx);
        assert_eq!(
            view.read_with(cx, |view, _| view.title().to_string()),
            tela_ui::gui::WINDOW_TITLE
        );
        assert_eq!(cx.windows().len(), 1);
    })
    .unwrap();
}
