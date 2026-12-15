# gpui_platform_linux 0.3.0（本地补丁）

这是 crates.io 上 `gpui_platform_linux` 0.3.0 的本地副本，通过根 `Cargo.toml`
的 `[patch.crates-io]` 接入。上游修复后可以删除本目录和 patch 条目。

改动（`src/linux/x11/`）：

- `window.rs`：没有合成管理器时使用不透明的 24 位 visual，只有检测到合成器时
  才用 32 位透明 visual。原先无条件选透明 visual，在没有 compositor 的 X11 会话
  （Xvfb、未开合成的 Xfce / i3 / openbox 等）里窗口会整块显示成黑色。
- `client.rs`：不再把 `_NET_SUPPORTING_WM_CHECK` 当作「有合成器」的证据；
  它只说明有窗口管理器。合成器只看 `_NET_WM_CM_Sn` 的 selection owner 和
  `_NET_WM_CM_OWNER`。另外 `_NET_WM_CM_Sn` 的 `n` 是屏幕序号，不是 root 窗口
  id；原代码用了 root id，导致这条检测永远不成立。

上游源码：<https://crates.io/crates/gpui_platform_linux/0.3.0>，许可 Apache-2.0
（见本目录的 `LICENSE-APACHE`）。
