# MusicDesk 的 GPUI 本地补丁

工作区根目录的 [Cargo.toml](../Cargo.toml) 用 `[patch.crates-io]` 选择 GPUI 0.3.0、gpui-component 1.0.0、两个宏包、Windows 平台包和 D3D11 渲染器。版本与依赖由 [Cargo.lock](../Cargo.lock) 固定。原始许可证保留在各包目录内。

- `gpui_platform_windows` 在帧请求到来时唤醒渲染线程，活跃期跟随垂直同步。空闲期约每 250 ms 检查显示状态和设备。保留自定义标题栏的 DPI 尺寸、最大化工作区与销毁前释放 AccessKit 的修复。
- `gpui-component` 保留 MusicDesk 的多行输入绑定、滚轮边界冒泡、菜单与滚动兼容接口。同步模板时不要整目录替换。兼容入口 `src/popup_menu.rs` 将焦点交给内层菜单，用弱引用订阅 `DismissEvent`，选完后同步关闭外层弹窗并清除本次菜单缓存。

在仓库根目录执行 `cargo tree --locked --offline -i gpui@0.3.0` 可检查来源。Windows 编译着色器需设置 `GPUI_FXC_PATH`。原生窗控回归使用 `cargo test -p musicdesk --locked live_gpui_maximize_button_uses_work_area -- --ignored --nocapture`，会临时打开独立窗口。
