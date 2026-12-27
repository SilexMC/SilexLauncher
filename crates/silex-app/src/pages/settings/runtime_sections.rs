//! 设置页「语言」与「Java」运行时分区视图。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, IndexPath, Sizable as _};
use gpui_kit::{
    Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, SharedString, StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_core::java::{JavaInstallation, is_managed_runtime_path};

use crate::components::EmptyState;
use crate::pages::settings::SettingsPage;
use crate::pages::settings::general::{group_title, section_card_shell, section_heading};
use crate::pages::settings::java_download::{
    render_java_download_card, trigger_remove_managed_java,
};
use crate::state::settings::{import_custom_java, update_and_persist_config};
use crate::state::{AppState, ToastKind};
use crate::theme::{SilexTheme, ThemeTokens};

fn h_row(gap: f32) -> Div {
    div().flex().flex_row().items_center().gap(px(gap))
}

fn v_col(gap: f32) -> Div {
    div().flex().flex_col().gap(px(gap))
}

fn text_span(text: String, size: f32, weight: FontWeight, color: Hsla) -> Div {
    div()
        .text_size(px(size))
        .font_weight(weight)
        .text_color(color)
        .child(text)
}

fn mono_span(text: String, mono: SharedString, size: f32, weight: FontWeight, color: Hsla) -> Div {
    div()
        .font_family(mono)
        .text_size(px(size))
        .font_weight(weight)
        .text_color(color)
        .child(text)
}

/// 渲染「语言」设置区：严格对齐冻结原型图 9（启动器语言下拉 + 游戏语言开关）。
pub(crate) fn render_language_section(
    page: &SettingsPage,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let auto_game_lang = page.auto_game_language;

    v_col(14.0)
        .child(section_heading(
            t!("settings.cat_language").to_string(),
            tokens,
        ))
        .child(group_title(
            t!("settings.lang_launcher_group").to_string(),
            tokens,
        ))
        .child(
            section_card_shell(tokens).child(
                h_row(16.0)
                    .w_full()
                    .justify_between()
                    .child(text_span(
                        t!("settings.lang_launcher_group").to_string(),
                        13.5,
                        FontWeight::SEMIBOLD,
                        tokens.text_primary,
                    ))
                    .child(
                        div()
                            .w(px(210.0))
                            .flex_shrink_0()
                            .child(Select::new(&page.language_select).w_full()),
                    ),
            ),
        )
        .child(group_title(
            t!("settings.lang_game_group").to_string(),
            tokens,
        ))
        .child(
            section_card_shell(tokens).child(
                h_row(16.0)
                    .w_full()
                    .justify_between()
                    .child(text_span(
                        t!("settings.lang_auto_game").to_string(),
                        13.5,
                        FontWeight::SEMIBOLD,
                        tokens.text_primary,
                    ))
                    .child(
                        Switch::new("set-auto-game-lang-switch")
                            .checked(auto_game_lang)
                            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                let val = *checked;
                                this.auto_game_language = val;
                                update_and_persist_config(
                                    cx,
                                    move |cfg| cfg.auto_game_language = val,
                                    None,
                                );
                                cx.notify();
                            })),
                    ),
            ),
        )
}

/// 渲染「Java」设置区：Java 选择下拉 + 可展开托管 Java 下载面板 + Java 列表。
pub(crate) fn render_java_section(
    page: &SettingsPage,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();
    let (javas, runtimes_dir) = {
        let app = cx.global::<AppState>();
        (
            app.instances.read(cx).javas.clone(),
            app.config.storage_layout().shared_runtimes_dir(),
        )
    };
    let show_download = page.java_download_open
        || crate::pages::settings::java_download::has_active_java_download(cx);

    let mut root = v_col(14.0)
        .child(section_heading(t!("settings.cat_java").to_string(), tokens))
        .child(group_title(t!("settings.cat_java").to_string(), tokens));

    if show_download {
        root = root.child(render_java_download_card(page, &javas, &runtimes_dir, cx));
    }

    root.child(
        section_card_shell(tokens)
            .child(
                h_row(16.0)
                    .w_full()
                    .justify_between()
                    .child(text_span(
                        t!("settings.java_select_label").to_string(),
                        13.5,
                        FontWeight::SEMIBOLD,
                        tokens.text_primary,
                    ))
                    .child(
                        div()
                            .w(px(262.0))
                            .flex_shrink_0()
                            .child(Select::new(&page.java_mode_select).w_full()),
                    ),
            )
            .child(
                h_row(16.0)
                    .w_full()
                    .justify_between()
                    .child(text_span(
                        t!("settings.java_list_label").to_string(),
                        13.5,
                        FontWeight::SEMIBOLD,
                        tokens.text_primary,
                    ))
                    .child(render_java_header_actions(page, cx)),
            )
            .child(render_java_list(
                page,
                javas,
                &runtimes_dir,
                tokens,
                mono,
                cx,
            )),
    )
}

fn render_java_header_actions(
    page: &SettingsPage,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let dl_open = page.java_download_open
        || crate::pages::settings::java_download::has_active_java_download(cx);
    let mut dl_btn = Button::new("set-java-download-toggle")
        .label(t!("settings.java_download_btn").to_string())
        .on_click(cx.listener(|this, _, _, cx| {
            this.java_download_open = !this.java_download_open;
            if !this.java_download_open {
                this.java_highlighted_major = None;
            }
            cx.notify();
        }));
    if !dl_open {
        dl_btn = dl_btn.primary();
    }

    h_row(10.0)
        .child(dl_btn)
        .child(
            Button::new("set-java-rescan")
                .label(t!("settings.java_rescan").to_string())
                .on_click(|_, _, cx| {
                    let versions = cx.global::<AppState>().instances.clone();
                    versions.update(cx, |s, cx| s.refresh_javas(cx));
                    AppState::push_toast(
                        cx,
                        ToastKind::Info,
                        t!("settings.java_rescan_started").to_string(),
                    );
                }),
        )
        .child(
            Button::new("set-java-import")
                .label(t!("settings.java_import").to_string())
                .on_click(|_, _, cx| {
                    let receiver = cx.prompt_for_paths(PathPromptOptions {
                        files: true,
                        directories: false,
                        multiple: false,
                        prompt: None,
                    });
                    cx.spawn(async move |cx| {
                        if let Ok(Ok(Some(paths))) = receiver.await
                            && let Some(file) = paths.into_iter().next()
                        {
                            cx.update(|cx| import_custom_java(cx, file));
                        }
                    })
                    .detach();
                }),
        )
}

fn render_java_list(
    page: &SettingsPage,
    javas: Vec<JavaInstallation>,
    runtimes_dir: &std::path::Path,
    tokens: ThemeTokens,
    mono: SharedString,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    if javas.is_empty() {
        return EmptyState::new(IconName::Coffee, t!("settings.java_title").to_string())
            .description(t!("settings.java_empty").to_string())
            .into_any_element();
    }

    v_col(8.0)
        .children(javas.into_iter().enumerate().map(|(idx, java)| {
            let arch_label = format!("{:?}", java.arch).to_lowercase();
            let exec_path = java.executable.clone();
            let is_managed = is_managed_runtime_path(runtimes_dir, &java.executable);
            let major = java.major_version;
            let selected =
                !page.java_auto && page.selected_java_path.as_ref() == Some(&java.executable);

            let mut title_group = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(text_span(
                    format!("Java {major}"),
                    13.5,
                    FontWeight::BOLD,
                    tokens.text_strong,
                ))
                .child(mono_span(
                    java.raw_version,
                    mono.clone(),
                    12.5,
                    FontWeight::NORMAL,
                    tokens.text_secondary,
                ));

            if is_managed {
                title_group = title_group.child(
                    div()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(5.0))
                        .bg(tokens.accent_soft)
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.accent)
                        .child(t!("settings.java_badge_managed").to_string()),
                );
            }

            let mut right_group = h_row(8.0).child(mono_span(
                arch_label,
                mono.clone(),
                12.0,
                FontWeight::SEMIBOLD,
                tokens.text_secondary,
            ));

            if is_managed {
                let remove_path = exec_path.clone();
                right_group = right_group.child(
                    Button::new(("set-java-remove", idx))
                        .ghost()
                        .xsmall()
                        .label(t!("settings.java_action_remove").to_string())
                        .on_click(move |_, _, cx| {
                            trigger_remove_managed_java(remove_path.clone(), major, cx);
                        }),
                );
            }

            v_col(4.0)
                .id(("set-java-item", idx))
                .w_full()
                .px(px(14.0))
                .py(px(12.0))
                .rounded(px(10.0))
                .bg(if selected {
                    tokens.accent_soft
                } else {
                    tokens.surface_item
                })
                .border_1()
                .border_color(if selected {
                    tokens.accent
                } else {
                    tokens.border_subtle
                })
                .cursor_pointer()
                .hover(move |s| {
                    if selected {
                        s
                    } else {
                        s.bg(tokens.surface_item_hover)
                            .border_color(tokens.border_strong)
                    }
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.java_auto = false;
                    this.selected_java_path = Some(exec_path.clone());
                    this.java_mode_select.update(cx, |s, cx| {
                        s.set_selected_index(Some(IndexPath::new(1)), window, cx);
                    });
                    cx.notify();
                }))
                .child(
                    h_row(8.0)
                        .justify_between()
                        .child(title_group)
                        .child(right_group),
                )
                .child(mono_span(
                    java.executable.display().to_string(),
                    mono.clone(),
                    12.0,
                    FontWeight::NORMAL,
                    tokens.text_muted,
                ))
        }))
        .into_any_element()
}
