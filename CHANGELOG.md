# 更新日志

本项目的版本发布见 [GitHub Releases](https://github.com/zhuangbiaowei/telaread-desktop/releases)。
下面按版本记录桌面端的主要变化；更细的提交历史见 `git log`。

## v0.5.0 — 2026-12-15

**界面跟随系统语言（中文 / 英文）**：非中文环境下默认英文，中文环境保持中文。

- GUI 的全部界面文案（外壳、阅读面板、推荐与收藏弹窗、空态/错误态、主题选择器、
  账号状态与操作提示）现在都有英文版本。语言在启动时根据
  `LC_ALL` → `LC_MESSAGES` → `LANG` → `LANGUAGE` 自动选择：`zh*` 用中文，
  其他语言、`C` / `POSIX` 或未设置时回退英文。`TELA_UI_LANG` 可以显式覆盖
  （`en` / `zh` / `zh-Hans` / `zh_CN` …；`auto` 恢复自动选择）。
- GUI 的默认译文语言也跟随区域设置：中文环境 `zh-Hans`（繁体区域 `zh-Hant`），
  其他环境 `en`；显式 `TELA_LANG` 仍然优先。CLI 的 `--lang` 默认值不变。
- `tela-gui` 的 `--help`、启动与 `--check` 提示，以及 AppImage 的 `AppRun` 启动警告
  同步支持中英两套；`tela-app` 终端 CLI 的交互输出暂时仍为中文。
- 主题名 `Paper 纸页` 简化为 `Paper`，英文界面不再混入中文。
- 新增 `tela_ui::i18n`：区域设置解析、覆盖优先级、译文默认语言与文案选择的单元测试。

## v0.4.10 — 2026-12-15

**修复无合成器 X11 桌面上的黑屏**：窗口不再在没有 compositor 的 X11 会话里选 32 位 ARGB visual。

- gpui 0.3.0 的 X11 后端原先无条件优先选 depth-32 的透明 visual。X11 没有合成
  管理器时，这样的窗口会整块显示为黑色（Xvfb、未开合成的 Xfce / i3 / openbox
  等都会遇到）。现在只有检测到合成器（`_NET_WM_CM_Sn` 的 selection owner）时才用
  透明 visual，否则使用不透明的 24 位 visual。
- 顺带修正合成器检测：`_NET_SUPPORTING_WM_CHECK` 只说明有窗口管理器，不能说明
  在合成；原先把它算作合成器会误判。`_NET_WM_CM_Sn` 的 `n` 应为屏幕序号，而
  原代码填的是 root 窗口 id，这条检测实际上从未生效。
- 补丁是 `vendor/gpui_platform_linux` 里的本地副本，通过 `[patch.crates-io]` 接入；
  上游发布修复后可删除。已在 Ubuntu 22.04 的 Xvfb + icewm 下验证窗口能正常绘制。

## v0.4.9 — 2026-12-15

**AppImage 能在 Ubuntu 22.04 上启动了**：Linux 构建改用 Ubuntu 22.04，并把 X11 键盘库打进 AppImage。

- Linux 构建 runner 从 `ubuntu-24.04` 换成 `ubuntu-22.04`：产物只引用 glibc 2.35 及以下的
  符号。之前是在 24.04 上构建的，引用了 `GLIBC_2.38/2.39`（`__isoc23_sscanf`、`__isoc23_strtol`），
  而 appimage.github.io 的测试机（以及不少用户的系统）只有 glibc 2.35，加载不了。
- AppImage 内置 `libxkbcommon-x11.so.0`、`libxkbcommon.so.0`、`libxcb-xkb.so.1`，
  由 `AppRun` 加入 `LD_LIBRARY_PATH`。目录测试机没有 `libxkbcommon-x11-0`，之前
  `tela-gui` 一启动就报错退出。glibc、`libgcc_s`、`libxcb` 仍在 AppImage 的 excludelist
  里，继续使用宿主提供的版本。

## v0.4.8 — 2026-12-15

**通过 AppImage 官方目录的校验**：`.desktop` 文件的 `Version` 从 1.5 降到 1.4。

- `appimage.github.io` 的自动测试跑在 Ubuntu 22.04 上，其 `desktop-file-validate`
  （desktop-file-utils 0.26）只识别到 Desktop Entry 规范 1.4；`Version=1.5` 被判为
  「not a known version」，导致目录收录 PR（AppImage/appimage.github.io#11601）的
  自动测试以 `FATAL: desktop-file-validate did not exit cleanly` 中断。
- desktop 文件没有使用规范 1.5 才引入的键（如 `SingleMainWindow`），因此声明 `Version=1.4`
  是准确的，也让 0.26 与更新版本的校验器都能通过。

## v0.4.7 — 2026-12-14

**修复启动闪退**：正文里含数学公式图片的引用块会让阅读面板直接崩溃（gpui-kit 1.0 已修复）。

- 根因在 GPUI 0.8：HTML 模式没有源码偏移，同一个 `TextView` 里每个「带内联图片的段落」
  都拿到同一个 element id（`"p"`），它们的 `InlineFlow` 布局缓存互相串用。段落 item 数
  不同时 `gpui-base` 在 `InlineFlow::prepaint`（`text/inline_flow.rs:481`）索引越界 panic，
  进程退出；item 数相同时不报错但会画错文字。含 `<em><img></em>` 的数学段落是典型触发形状。
- gpui-kit 1.0 的 gpui-base 改为按段落的渲染状态生成唯一 element id，因此删除了之前
  「一段一个 `TextView`」的规避实现，恢复整块渲染。
- 回归测试：`gui_reader::multi_paragraph_block_renders_without_inline_flow_panic`
  用真实文章里的两段形状画一帧，守住这个 bug 不再回归。

**依赖升级**：`gpui-kit` 从 0.8.0 升级到 1.0.0，默认后端由 `gpui-pre` 快照切换为官方 GPUI `0.3.0`。

- `gpui_kit::open_window` 自 0.13 起异步返回 `Task`，启动入口改为 `.detach_and_log_err(cx)`；
  GUI 测试改用同步的 `TestAppContext::open_window`，并在内容外挂载同一个 `base::Root`。
- 测试直接依赖从 `gpui-pre = 0.3.9` 换成官方 `gpui = 0.3.0`（与 Kit 共用同一运行时），
  `Cargo.lock` 同步更新。
- 最低 Rust 版本从 1.92 提到 **1.100**：gpui-kit 1.0 的 `gpui-macros` 用到
  `str::trim_prefix`（Rust 1.100 才稳定），更旧的工具链会报 `E0658`。升级前先
  `rustup update stable`。
- 核对了 0.8 → 1.0 的其余破坏性变更（`Theme` 结构体与 `IconName` 的 `#[non_exhaustive]`、
  `Colorize::mix` 权重、`Sheet::title` 的 `'static`、对话框返回 `DialogId` 等）：本项目未使用，
  或代码已兼容。

## v0.4.6 — 2026-11-04

**网页更新跟随**：网页端改了文章，本地缓存不再永远是旧的那一版。

- 选中一条收藏时先显示本地 Markdown，同时在后台重新抓取网页；同一篇 60 秒内不重复检查。
  正文/标题/摘要变了就覆盖 `documents` 与 `bookmarks` 并刷新阅读面板，没变则不动缓存。
  离线或抓取失败保留旧正文，仍可离线阅读。
- 新增 `Shift+R` 从来源刷新当前内容：收藏重新抓取网页，文章先同步一轮
  （服务端重新抽取会换 `contentKey`）；「我的收藏」行内也加了「刷新」按钮。
- 文章正文的 `contentKey` 在同步后变化时，正在读的这篇会自动换上新的正文，
  不需要重启或重新选中。
- 再次收藏同一个网址时，如果正在读它，阅读面板也会立即换上刷新后的正文。
- 主题新增可选图标 `icons.refresh`（默认 `refresh-cw`）。

## v0.4.5 — 2026-11-03

**主题**：图标、字体与颜色、边框修饰，一组就是一个主题。

- 侧栏底部新增「主题 · 当前主题名」入口；主题选择器列出内置 **Catppuccin Mocha**
  （深色，默认）、**Catppuccin Latte**（浅色）与 **Paper 纸页**（暖色 + 衬线正文 + 书页图标）。
- 主题分成三组配置：`[icons]`（博客、收藏、文章、推荐、按钮、打开原文、缓存、新增、
  移除、主题入口）、`[typography]` + `[colors]`（界面/正文/标题/代码字体，字号、行高、
  段落间距，以及标题/链接/代码/引用/选区等颜色）、`[borders]`（描边、分隔线、焦点）。
- 本机主题：`<数据目录>/themes/<id>.toml`，文件名即 id；与内置主题同 id 时覆盖内置主题。
  选择器里的「重新扫描」支持边改边看；坏文件只会在选择器底部报错，不会阻止启动。
- 选择立即生效并写入 `<数据目录>/ui.toml`，开窗前解析，首帧就是上次的主题；
  主题不参与账号同步。`TELA_THEME` / `TELA_THEMES_DIR` 可用于临时切换主题与主题目录。
- 阅读正文的字体、字号、行高、段落间距、标题层级与链接/代码/引用/选区颜色全部来自主题；
  侧栏、列表、阅读面板与两个弹窗的边框/底色/文字色也不再写死。
- 完整格式见 [docs/themes.md](./docs/themes.md)。

**发布打包**：macOS 改成 `Tela.app`，Linux 增加 AppImage。

- macOS 包从「tar.gz 里两个裸可执行文件」改成 zip 里的 `Tela.app`
  （`packaging/macos/Info.plist` + 图标），并做 ad-hoc 签名（`codesign -s -`）：
  有 Dock 图标和菜单栏，双击才是正常应用。首次打开仍要在「系统设置 → 隐私与安全性」
  点「仍要打开」，因为 ad-hoc 签名满足不了 Gatekeeper（macOS 15 起也没有
  「右键 → 打开」这条绕过了）。彻底免掉这一步需要 Developer ID 签名 + 公证，本轮不做。
- Linux 新增 AppImage（`packaging/linux/` 的 `AppRun` + `.desktop` + 图标），
  与 tar.gz 并存；`release.yml` 打完包会用 `--check --demo` 冒烟验证产物。
- Windows 包不变。

**本地安装**：release 构建可以直接装成桌面入口。

- 新增 `packaging/linux/install-desktop-entry.sh`：构建 `--release --features gui`，
  并把启动脚本、`.desktop`、图标装到 `~/.local/{bin,share}`，装完在 Omarchy 里
  `SUPER + SPACE` → `tela` 即可启动（`--no-build` / `--uninstall` 只重装或移除入口）。
- 启动逻辑从用户目录搬进仓库（`packaging/linux/tela-desktop-launcher.sh` 模板）：
  探测本地代理、读 `tmp/tela.env`、日志写 `~/.local/state/tela-desktop.log`、
  缺二进制时自动构建；仓库路径在安装时写入，也可用 `TELA_PROJECT_ROOT` 覆盖。

## v0.4.4 — 2026-11-02

**代理支持**：HTTP 客户端读取环境变量里的代理设置。

- 启用 reqwest 的 `system-proxy`（此前为了只用 rustls 关掉了默认特性，
  连带关掉了环境代理）：`http_proxy` / `https_proxy` / `all_proxy` / `no_proxy`
  （大小写均可）对真实 API 的登录、同步与网页收藏抓取同时生效，
  不需要改代码或重编。`Cargo.lock` 相应引入 `system-configuration 0.7.0`（macOS 分支）。
- README 补充代理变量说明、本地代理用法示例，以及启动脚本的探测规则
  （`TELA_PROXY` / `TELA_PROXY_CANDIDATES`；`TELA_PROXY=off` 强制直连）。

## v0.4.3 — 2026-11-02

**网页收藏（`Shift+B`）**：把任意网址保存为本地可离线阅读的文章。

- 任意界面按 `Shift+B` 打开「收藏网页」弹窗：单行网址输入（剪贴板里是网址时自动预填）、
  `Esc` 取消、`Enter`/按钮提交；下载在后台线程执行，不阻塞界面。
- 正文以 **Markdown** 为规范格式：
  `dom_smoothie`（Readability.js 移植）抽取正文/标题/站点/语言 → 本地清洗
  （隐藏节点、懒加载图片、白名单标签、绝对地址）→ `htmd`（turndown.js 移植）转 Markdown；
  阅读时用 `pulldown-cmark` 把 Markdown 渲染回块 HTML。
- 图片按原始绝对地址下载进 `cached_images`，Markdown 里保留链接；离线浏览时从本地缓存读取。
- 本地库 schema v6：新增 `documents`（Markdown 正文 + 语言）；`bookmarks` 继续保存
  URL、标题、站点、摘要与图片数。旧版本写入 `bodies` 的块正文仍可回退读取。
- 站点适配：
  - 微信公众平台用微信内 UA + `#js_content`，避免被重定向到「环境异常」验证页；
  - X（Twitter）从 SSR 数据取长推文全文与引用帖，标题取正文第一行；
  - X 长文章（`/<user>/article/<id>`，以及同一篇的 `/<user>/status/<id>`）按
    `article_results.content_state` 还原文章标题、段落/小标题/列表/链接/图片；
    `t.co` 文章短链对匿名客户端会落到登录页，返回可操作的 `TelaError::Blocked`；
  - 图片识别 `data-src` / `data-original` / `data-lazy-src` 等懒加载属性；
  - `display:none` / `hidden` 节点整棵跳过（微信小标题的 `unset` 标记不再出现）；
  - 验证页/登录墙会返回 `TelaError::Blocked`，不再把验证页存成文章。
- 侧栏「我的推荐」下方新增「我的收藏」（显示条数），中间栏列出标题/站点/日期/图片数/网址，
  行内「移除」删除收藏；列表右上角有「＋ 收藏」入口。
- 文档与验收：S8 截图、`webpage`/`markdown`/`store_v2`/`services_v2`/`gui_shell` 测试、
  README（中/英）与 `docs/gui_acceptance.md` 同步更新。

## v0.4.2 — 2026-11-01

- 阅读面板改为整篇连续滚动，不再按段落分页；`PgDn`/`↓` 一路读到底，文末有「全文完」标记。
- 新增英文 README。

## v0.4.1 — 2026-10-31

- 推荐与「我的推荐」：阅读面板「推荐」弹窗（推荐语 ≤500 字，可编辑/撤回），
  推荐先写本地库并入离线队列，侧栏「我的推荐」按时间倒序展示。
- 只读（`read` scope）或 demo 装配下写操作返回明确错误，不伪装成功。

## v0.4.0 — 2026-10-30

- 本地优先内容层：正文/译文/图片首次取回后写 SQLite，之后离线阅读；
  博客名旁的「缓存」按钮按订阅批量预取，断网自动暂停译文轮询并低频探活。

## v0.3.3 — 2026-10-29

- 文章列表显示发布日期；阅读区标题旁 `↗` 用系统浏览器打开原文。
- release 工作流增加 macOS（Apple Silicon / Intel）原生包。
