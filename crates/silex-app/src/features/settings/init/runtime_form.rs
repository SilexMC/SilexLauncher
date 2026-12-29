//! 全局设置页运行期表单结构体、内存滑块与窗口尺寸控件初始化辅助。

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::SelectEvent;
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{AppContext, Context, Entity, Subscription, Window};
use rust_i18n::t;
use silex_core::config::{GlobalLaunchConfig, WindowSizePreset};

use crate::features::settings::SettingsPage;
use crate::features::settings::init::{StringSelect, new_select, new_slider, slider_value};
use crate::features::settings::store::update_and_persist_config;

pub(super) struct RuntimeControls {
    pub(super) language_select: StringSelect,
    pub(super) game_language_sync_select: StringSelect,
    pub(super) java_mode_select: StringSelect,
    pub(super) java_source_select: StringSelect,
    pub(super) xmx_slider: Entity<SliderState>,
    pub(super) xms_slider: Entity<SliderState>,
    pub(super) window_size_select: StringSelect,
    pub(super) window_size_custom: bool,
    pub(super) window_width_input: Entity<InputState>,
    pub(super) window_height_input: Entity<InputState>,
    pub(super) launcher_visibility_select: StringSelect,
    pub(super) custom_info_input: Entity<InputState>,
    pub(super) jvm_args_input: Entity<InputState>,
    pub(super) game_args_input: Entity<InputState>,
    pub(super) pre_launch_cmd_input: Entity<InputState>,
}

pub(super) fn new_text_input(
    placeholder: impl Into<gpui_kit::SharedString>,
    initial: String,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> Entity<InputState> {
    cx.new(|cx| {
        let mut s = InputState::new(window, cx).placeholder(placeholder.into());
        s.set_value(initial, window, cx);
        s
    })
}

/// 解析自定义窗口宽高输入框并持久化到全局启动配置。
fn persist_custom_window_size(page: &SettingsPage, cx: &mut Context<SettingsPage>) {
    let w = page
        .launch
        .window_width_input
        .read(cx)
        .value()
        .trim()
        .parse::<u32>()
        .unwrap_or(854)
        .max(320);
    let h = page
        .launch
        .window_height_input
        .read(cx)
        .value()
        .trim()
        .parse::<u32>()
        .unwrap_or(480)
        .max(240);
    update_and_persist_config(
        cx,
        move |cfg| {
            cfg.launch.window_size = WindowSizePreset::Custom {
                width: w,
                height: h,
            }
        },
        None,
    );
}

/// 订阅失焦或回车提交的启动参数文本输入框。
pub(super) fn subscribe_launch_text_input(
    input: &Entity<InputState>,
    setter: fn(&mut GlobalLaunchConfig, String),
    cx: &mut Context<SettingsPage>,
) -> Subscription {
    cx.subscribe(input, move |_, input, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
            let val = input.read(cx).value().trim().to_owned();
            update_and_persist_config(cx, move |cfg| setter(&mut cfg.launch, val), None);
        }
    })
}

pub(super) fn init_memory_sliders(
    launch: &GlobalLaunchConfig,
    cx: &mut Context<SettingsPage>,
) -> (Entity<SliderState>, Entity<SliderState>, Vec<Subscription>) {
    let sys_memory = silex_core::sys::memory::probe_system_memory();
    let slider_max_gb = sys_memory
        .as_ref()
        .map(|m| {
            ((m.total_mb as f32 / 1024.0) - 1.0)
                .floor()
                .clamp(4.0, 64.0)
        })
        .unwrap_or(12.0);
    let xms_slider_max_gb = slider_max_gb.clamp(2.0, 16.0);
    let xmx_gb = (launch.memory_max_mb as f32 / 1024.0).clamp(1.0, slider_max_gb);
    let xms_gb = (launch.memory_min_mb as f32 / 1024.0).clamp(0.25, xms_slider_max_gb);
    let xmx_slider = new_slider(1.0, slider_max_gb, xmx_gb, cx);
    let xms_slider = new_slider(0.25, xms_slider_max_gb, xms_gb, cx);

    let xmx_sub = cx.subscribe(&xmx_slider, |this, _, event: &SliderEvent, cx| {
        let mb = (slider_value(event) * 1024.0).round().max(1024.0) as u32;
        this.launch.memory_max_mb = mb;
        if this.launch.memory_min_mb > mb {
            this.launch.memory_min_mb = mb;
        }
        let min_mb = this.launch.memory_min_mb;
        if matches!(event, SliderEvent::Release(_)) {
            update_and_persist_config(
                cx,
                move |cfg| {
                    cfg.launch.memory_max_mb = mb;
                    cfg.launch.memory_min_mb = min_mb;
                },
                None,
            );
        }
        cx.notify();
    });
    let xms_sub = cx.subscribe(&xms_slider, |this, _, event: &SliderEvent, cx| {
        let mb = (slider_value(event) * 1024.0).round().max(256.0) as u32;
        this.launch.memory_min_mb = mb.min(this.launch.memory_max_mb);
        let min_mb = this.launch.memory_min_mb;
        if matches!(event, SliderEvent::Release(_)) {
            update_and_persist_config(
                cx,
                move |cfg| {
                    cfg.launch.memory_min_mb = min_mb;
                },
                None,
            );
        }
        cx.notify();
    });

    (xmx_slider, xms_slider, vec![xmx_sub, xms_sub])
}

pub(super) fn init_window_controls(
    launch: &GlobalLaunchConfig,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> (
    StringSelect,
    bool,
    Entity<InputState>,
    Entity<InputState>,
    Vec<Subscription>,
) {
    let (win_idx, win_custom, init_w, init_h) = match launch.window_size {
        WindowSizePreset::Default => (0, false, 854, 480),
        WindowSizePreset::Fullscreen => (1, false, 854, 480),
        WindowSizePreset::Custom {
            width: 1280,
            height: 720,
        } => (2, false, 1280, 720),
        WindowSizePreset::Custom {
            width: 1920,
            height: 1080,
        } => (3, false, 1920, 1080),
        WindowSizePreset::Custom { width, height } => (4, true, width, height),
    };
    let window_size_select = new_select(
        &[
            t!("settings.win_size_default").to_string(),
            t!("settings.win_size_fullscreen").to_string(),
            "1280×720".to_owned(),
            "1920×1080".to_owned(),
            t!("settings.win_size_custom").to_string(),
        ],
        win_idx,
        window,
        cx,
    );
    let window_width_input = new_text_input("854", init_w.to_string(), window, cx);
    let window_height_input = new_text_input("480", init_h.to_string(), window, cx);

    let win_size_sub = cx.subscribe(
        &window_size_select,
        |this, entity, event: &SelectEvent<_>, cx| {
            if matches!(event, SelectEvent::Confirm(_)) {
                let row = entity.read(cx).selected_index(cx).map(|ix| ix.row);
                this.launch.window_size_custom = row == Some(4);
                match row {
                    Some(1) => update_and_persist_config(
                        cx,
                        |cfg| cfg.launch.window_size = WindowSizePreset::Fullscreen,
                        None,
                    ),
                    Some(2) => update_and_persist_config(
                        cx,
                        |cfg| {
                            cfg.launch.window_size = WindowSizePreset::Custom {
                                width: 1280,
                                height: 720,
                            }
                        },
                        None,
                    ),
                    Some(3) => update_and_persist_config(
                        cx,
                        |cfg| {
                            cfg.launch.window_size = WindowSizePreset::Custom {
                                width: 1920,
                                height: 1080,
                            }
                        },
                        None,
                    ),
                    Some(4) => persist_custom_window_size(this, cx),
                    _ => update_and_persist_config(
                        cx,
                        |cfg| cfg.launch.window_size = WindowSizePreset::Default,
                        None,
                    ),
                }
                cx.notify();
            }
        },
    );
    let win_w_sub = cx.subscribe(&window_width_input, |this, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. })
            && this.launch.window_size_custom
        {
            persist_custom_window_size(this, cx);
        }
    });
    let win_h_sub = cx.subscribe(&window_height_input, |this, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. })
            && this.launch.window_size_custom
        {
            persist_custom_window_size(this, cx);
        }
    });

    (
        window_size_select,
        win_custom,
        window_width_input,
        window_height_input,
        vec![win_size_sub, win_w_sub, win_h_sub],
    )
}
