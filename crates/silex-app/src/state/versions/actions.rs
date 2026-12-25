//! 实例管理页异步动作：单版本覆写持久化、目录切换、内容与世界扫描及安全删除。

use std::fs;
use std::path::{Component, Path, PathBuf};

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_core::config::{ConfigStore, InstanceIsolationOverride};
use silex_core::instance::InstanceConfig;

use crate::runtime::TokioRuntime;
use crate::state::versions::{InstanceContentFilter, InstanceContentItem, WorldEntry};
use crate::state::{AppState, ToastKind};

/// 表单原始字段解析为合法的 [`InstanceConfig`]。
///
/// 空白字符串代表“未覆写（跟随全局或默认）”；非空数字字段须为正整数且满足 `min <= max`。
pub(crate) fn parse_instance_config_form(
    isolation: InstanceIsolationOverride,
    java_path: Option<PathBuf>,
    min_mem_raw: &str,
    max_mem_raw: &str,
    win_w_raw: &str,
    win_h_raw: &str,
    jvm_args_raw: &str,
) -> Result<InstanceConfig, String> {
    let parse_opt_u32 = |raw: &str| -> Result<Option<u32>, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let val = trimmed
            .parse::<u32>()
            .map_err(|_| t!("versions.invalid_number").to_string())?;
        if val == 0 {
            return Err(t!("versions.invalid_number").to_string());
        }
        Ok(Some(val))
    };

    let min_memory_mb = parse_opt_u32(min_mem_raw)?;
    let max_memory_mb = parse_opt_u32(max_mem_raw)?;
    let window_width = parse_opt_u32(win_w_raw)?;
    let window_height = parse_opt_u32(win_h_raw)?;
    let custom_jvm_args = jvm_args_raw.split_whitespace().map(str::to_owned).collect();

    let cfg = InstanceConfig {
        isolation,
        java_path: java_path.filter(|p| !p.as_os_str().is_empty()),
        min_memory_mb,
        max_memory_mb,
        window_width,
        window_height,
        custom_jvm_args,
    };
    cfg.validate().map_err(|err| err.to_string())?;
    Ok(cfg)
}

/// 扫描指定游戏目录下的模组、资源包与光影包文件列表。
pub(crate) fn scan_instance_contents(game_dir: &Path) -> Vec<InstanceContentItem> {
    let buckets = [
        ("mods", InstanceContentFilter::Mod),
        ("resourcepacks", InstanceContentFilter::ResourcePack),
        ("shaderpacks", InstanceContentFilter::ShaderPack),
    ];
    let mut items = Vec::new();
    for (dir_name, kind) in buckets {
        let dir = game_dir.join(dir_name);
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if file_name.starts_with('.') {
                continue;
            }
            let (display_name, enabled) = match file_name.strip_suffix(".disabled") {
                Some(stripped) => (stripped.to_owned(), false),
                None => (file_name.clone(), true),
            };
            items.push(InstanceContentItem {
                kind,
                display_name,
                file_name,
                path,
                enabled,
            });
        }
    }
    items.sort_by_key(|item| item.display_name.to_ascii_lowercase());
    items
}

/// 扫描指定游戏目录 `saves/` 下的单人世界存档列表。
pub(crate) fn scan_instance_worlds(game_dir: &Path) -> Vec<WorldEntry> {
    let saves_dir = game_dir.join("saves");
    let Ok(entries) = fs::read_dir(&saves_dir) else {
        return Vec::new();
    };
    let mut worlds: Vec<WorldEntry> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_dir() {
                return None;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            Some(WorldEntry { name, path })
        })
        .collect();
    worlds.sort_by_key(|w| w.name.to_ascii_lowercase());
    worlds
}

/// 打开实例详情并异步扫描其内容与世界列表。
pub(crate) fn open_instance_detail(cx: &mut App, version_id: String) {
    let versions = cx.global::<AppState>().versions.clone();
    let game_dir = versions
        .read(cx)
        .instances
        .iter()
        .find(|i| i.id == version_id)
        .map(|i| i.game_dir.clone());

    versions.update(cx, |state, cx| {
        state.open_detail(version_id, cx);
    });

    if let Some(dir) = game_dir {
        refresh_detail_assets(cx, dir);
    }
}

/// 异步扫描指定游戏目录的内容与世界存档并写回状态。
pub(crate) fn refresh_detail_assets(cx: &mut App, game_dir: PathBuf) {
    let versions = cx.global::<AppState>().versions.clone();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || {
            let contents = scan_instance_contents(&game_dir);
            let worlds = scan_instance_worlds(&game_dir);
            (contents, worlds)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        if let Ok(Ok((contents, worlds))) = task.await {
            versions.update(cx, |state, cx| {
                state.detail_contents = contents;
                state.detail_worlds = worlds;
                cx.notify();
            });
        }
    })
    .detach();
}

/// 切换单个内容条目的启用/禁用状态（追加或移除 `.disabled` 后缀）。
pub(crate) fn toggle_content_enabled(cx: &mut App, item_path: PathBuf, game_dir: PathBuf) {
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || {
            let name = item_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let target_name = match name.strip_suffix(".disabled") {
                Some(stripped) => stripped.to_owned(),
                None => format!("{name}.disabled"),
            };
            let target = item_path.with_file_name(target_name);
            fs::rename(&item_path, &target)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        if let Ok(Ok(Ok(()))) = task.await {
            cx.update(|cx| refresh_detail_assets(cx, game_dir));
        }
    })
    .detach();
}

/// 删除单个内容条目（文件或文件夹）并刷新列表。
pub(crate) fn remove_content_item(cx: &mut App, item_path: PathBuf, game_dir: PathBuf) {
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || {
            if item_path.is_dir() {
                fs::remove_dir_all(&item_path)
            } else {
                fs::remove_file(&item_path)
            }
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        if let Ok(Ok(Ok(()))) = task.await {
            cx.update(|cx| refresh_detail_assets(cx, game_dir));
        }
    })
    .detach();
}

/// 原子保存单版本覆写配置 `silex-instance.toml` 并刷新实例列表。
pub(crate) fn save_instance_config(cx: &mut App, version_dir: PathBuf, config: InstanceConfig) {
    let (mc_root, isolation) = {
        let app = cx.global::<AppState>();
        (
            app.config.minecraft_dir.clone(),
            silex_core::config::IsolationPolicy::Isolated,
        )
    };
    let versions = cx.global::<AppState>().versions.clone();

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || config.save_to_dir(&version_dir)).await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(_))) => {
                versions.update(cx, |s, cx| s.refresh_instances(mc_root, isolation, cx));
                AppState::push_toast(
                    cx,
                    ToastKind::Success,
                    t!("versions.settings_saved").to_string(),
                );
            }
            Ok(Ok(Err(err))) => {
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
            _ => {}
        });
    })
    .detach();
}

/// 切换全局 `.minecraft` 游戏根目录、持久化 `config.toml` 并重新扫描实例。
pub(crate) fn switch_minecraft_dir(cx: &mut App, new_dir: PathBuf) {
    let (config_snapshot, paths, isolation) = {
        let app = cx.global_mut::<AppState>();
        app.config.minecraft_dir = new_dir.clone();
        (
            app.config.clone(),
            app.paths.clone(),
            silex_core::config::IsolationPolicy::Isolated,
        )
    };
    let versions = cx.global::<AppState>().versions.clone();
    versions.update(cx, |s, cx| {
        s.close_detail(cx);
        s.refresh_instances(new_dir, isolation, cx);
    });

    if let Some(p) = paths {
        let config_file = p.config_file();
        let default_mc = p.default_minecraft_dir();
        if let Some(task) = TokioRuntime::spawn(cx, async move {
            tokio::task::spawn_blocking(move || {
                ConfigStore::new(config_file, default_mc).save(&config_snapshot)
            })
            .await
        }) {
            cx.spawn(async move |cx: &mut AsyncApp| {
                let _ = task.await;
                cx.update(|cx| {
                    AppState::push_toast(
                        cx,
                        ToastKind::Success,
                        t!("versions.dir_switched").to_string(),
                    );
                });
            })
            .detach();
        }
    }
}

/// 安全删除本地版本目录 `<mc_root>/versions/<version_id>`。
pub(crate) fn delete_instance(cx: &mut App, version_id: String) {
    let mut comps = Path::new(&version_id).components();
    let single_normal = matches!(
        (comps.next(), comps.next()),
        (Some(Component::Normal(_)), None)
    );
    if !single_normal {
        return;
    }

    let (mc_root, isolation) = {
        let app = cx.global::<AppState>();
        (
            app.config.minecraft_dir.clone(),
            silex_core::config::IsolationPolicy::Isolated,
        )
    };
    let target_dir = mc_root.join("versions").join(&version_id);
    let versions = cx.global::<AppState>().versions.clone();

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || fs::remove_dir_all(&target_dir)).await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(()))) => {
                versions.update(cx, |s, cx| {
                    s.close_detail(cx);
                    s.refresh_instances(mc_root, isolation, cx);
                });
                AppState::push_toast(
                    cx,
                    ToastKind::Warning,
                    format!("{}: {version_id}", t!("versions.deleted_toast")),
                );
            }
            Ok(Ok(Err(err))) => {
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
            _ => {}
        });
    })
    .detach();
}
