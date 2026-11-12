use gpui::{
    App, Application, Bounds, Context, IntoElement, Render, SharedString, Window, WindowBounds,
    WindowOptions, div, prelude::*, px, rgb, size,
};

struct MusicDesk {
    query: SharedString,
}

impl Render for MusicDesk {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let muted = rgb(0x9b9ba8);
        let ink = rgb(0xededf4);
        let panel = rgb(0x181820);
        let accent = rgb(0x8b9cff);

        div()
            .size_full()
            .flex()
            .bg(rgb(0x101015))
            .text_color(ink)
            .child(
                div()
                    .w(px(220.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .border_r_1()
                    .border_color(rgb(0x292932))
                    .bg(rgb(0x14141b))
                    .p_5()
                    .child(
                        div()
                            .mb_8()
                            .text_size(px(18.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child("MusicDesk"),
                    )
                    .child(nav_item("⌕", "音乐搜索", true))
                    .child(nav_item("⇩", "下载队列", false))
                    .child(nav_item("♫", "本地曲库", false))
                    .child(nav_item("⚙", "设置", false))
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(muted)
                            .child("Rust · GPUI"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .p_8()
                    .gap_6()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(25.))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .child("音乐搜索"),
                            )
                            .child(
                                div()
                                    .rounded_full()
                                    .bg(rgb(0x24242e))
                                    .px_3()
                                    .py_2()
                                    .text_size(px(12.))
                                    .text_color(muted)
                                    .child("来源  3 个已启用"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .rounded_lg()
                            .border_1()
                            .border_color(rgb(0x30303c))
                            .bg(panel)
                            .px_4()
                            .py_3()
                            .child(div().text_color(muted).child("⌕"))
                            .child(div().flex_1().text_color(muted).child(
                                if self.query.is_empty() {
                                    "搜索歌曲、歌手或专辑".to_owned()
                                } else {
                                    self.query.to_string()
                                },
                            ))
                            .child(
                                div()
                                    .rounded_md()
                                    .bg(accent)
                                    .px_4()
                                    .py_2()
                                    .text_color(rgb(0x11121a))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .child("搜索"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(filter_chip("全部来源", true))
                            .child(filter_chip("网易云音乐", false))
                            .child(filter_chip("QQ 音乐", false))
                            .child(filter_chip("酷狗音乐", false)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_lg()
                            .border_1()
                            .border_color(rgb(0x292932))
                            .bg(rgb(0x131319))
                            .text_color(muted)
                            .child("搜索结果将在这里显示"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .border_t_1()
                            .border_color(rgb(0x292932))
                            .pt_4()
                            .text_size(px(12.))
                            .text_color(muted)
                            .child("下载目录  ·  Music\\MusicDesk")
                            .child("音质  FLAC  ▾"),
                    ),
            )
    }
}

fn nav_item(icon: &'static str, label: &'static str, active: bool) -> impl IntoElement {
    let foreground = if active { rgb(0xb5c0ff) } else { rgb(0x9b9ba8) };
    let background = if active { rgb(0x252638) } else { rgb(0x14141b) };
    div()
        .flex()
        .items_center()
        .gap_3()
        .rounded_md()
        .bg(background)
        .px_3()
        .py_2()
        .text_color(foreground)
        .child(icon)
        .child(label)
}

fn filter_chip(label: &'static str, active: bool) -> impl IntoElement {
    let (background, foreground) = if active {
        (rgb(0x303249), rgb(0xc4cbff))
    } else {
        (rgb(0x1c1c24), rgb(0xaaaab5))
    };
    div()
        .rounded_full()
        .bg(background)
        .px_3()
        .py_2()
        .text_size(px(12.))
        .text_color(foreground)
        .child(label)
}

fn main() {
    Application::new().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1180.), px(760.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("MusicDesk".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |_, cx| cx.new(|_| MusicDesk { query: "".into() }),
        )
        .expect("MusicDesk window should open");
    });
}
