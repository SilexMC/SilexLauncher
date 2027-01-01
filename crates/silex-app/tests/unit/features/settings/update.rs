//! 设置页「更新」分区状态机与任务流转白盒单元测试。

use std::path::PathBuf;

use gpui_kit::{App, TestAppContext};
use rust_i18n::t;
use silex_core::CoreError;
use silex_core::config::AppConfig;
use silex_core::updater::{ReleaseAsset, ReleaseInfo, SemVer, UpdateCheckResult};
use tokio_util::sync::CancellationToken;

use super::tasks::{CheckStartOutcome, apply_check_outcome, begin_check_update, cancel_download};
use super::{UpdaterUiState, format_bytes};
use crate::app::AppState;
use crate::features::settings::UpdaterSettingsState;
use crate::infra::i18n::AppLocale;

/// 构造测试用 GitHub Release 摘要。
fn sample_release(tag: &str) -> Option<ReleaseInfo> {
    let version = SemVer::parse(tag)?;
    Some(ReleaseInfo {
        tag_name: tag.to_owned(),
        version,
        name: format!("SilexLauncher {tag}"),
        body: "测试更新日志".to_owned(),
        html_url: format!("https://github.com/SilexMC/SilexLauncher/releases/tag/{tag}"),
        published_at: Some("2027-01-01T00:00:00Z".to_owned()),
        prerelease: false,
        asset: Some(ReleaseAsset {
            name: "silex-app-windows-x64.exe".to_owned(),
            download_url: "https://example.invalid/silex-app-windows-x64.exe".to_owned(),
            size: 4 * 1024 * 1024,
            sha256: None,
        }),
    })
}

/// 构造测试用更新分区状态容器。
fn make_updater_state(
    state: UpdaterUiState,
    cancel_token: Option<CancellationToken>,
) -> UpdaterSettingsState {
    UpdaterSettingsState {
        state,
        include_prerelease: false,
        cancel_token,
    }
}

/// 初始化最小全局 `AppState`（故意不注册 `TokioRuntime`）。
fn init_test_app_state(cx: &mut App) {
    let config = AppConfig::with_default_minecraft_dir(PathBuf::from(".minecraft"));
    let cache = AppState::init_with_config(cx, AppLocale::ZhCn, config, None);
    assert!(cache.is_none());
}

#[gpui_kit::test]
fn busy_states_skip_duplicate_check_idempotently(cx: &mut TestAppContext) {
    let Some(release) = sample_release("v0.2.0") else {
        unreachable!("固定测试版本号 v0.2.0 必须可解析");
    };

    cx.update(init_test_app_state);

    // Checking 忙态：重复触发检查更新应幂等跳过且保持 Checking
    let mut checking = make_updater_state(UpdaterUiState::Checking, None);
    let outcome = cx.read(|cx| begin_check_update(&mut checking, cx));
    assert!(matches!(outcome, CheckStartOutcome::SkippedBusy));
    assert!(matches!(checking.state, UpdaterUiState::Checking));

    // Downloading 忙态：重复触发检查更新应幂等跳过且保留下载进度与 ReleaseInfo
    let mut downloading = make_updater_state(
        UpdaterUiState::Downloading {
            release: Box::new(release.clone()),
            downloaded: 512,
            total: Some(2048),
        },
        None,
    );
    let outcome = cx.read(|cx| begin_check_update(&mut downloading, cx));
    assert!(matches!(outcome, CheckStartOutcome::SkippedBusy));
    assert!(matches!(
        &downloading.state,
        UpdaterUiState::Downloading {
            release: current,
            downloaded: 512,
            total: Some(2048),
        } if current.as_ref() == &release
    ));

    // Applying 忙态：重复触发检查更新应幂等跳过且保留 ReleaseInfo
    let mut applying = make_updater_state(
        UpdaterUiState::Applying {
            release: Box::new(release.clone()),
        },
        None,
    );
    let outcome = cx.read(|cx| begin_check_update(&mut applying, cx));
    assert!(matches!(outcome, CheckStartOutcome::SkippedBusy));
    assert!(matches!(
        &applying.state,
        UpdaterUiState::Applying { release: current } if current.as_ref() == &release
    ));
}

#[test]
fn is_busy_distinguishes_busy_and_non_busy_states() {
    let Some(release) = sample_release("v0.2.0") else {
        unreachable!("固定测试版本号 v0.2.0 必须可解析");
    };

    assert!(UpdaterUiState::Checking.is_busy());
    assert!(
        UpdaterUiState::Downloading {
            release: Box::new(release.clone()),
            downloaded: 0,
            total: None,
        }
        .is_busy()
    );
    assert!(
        UpdaterUiState::Applying {
            release: Box::new(release.clone()),
        }
        .is_busy()
    );

    assert!(!UpdaterUiState::Idle.is_busy());
    assert!(
        !UpdaterUiState::UpToDate {
            latest_tag: "v0.1.0".to_owned(),
        }
        .is_busy()
    );
    assert!(!UpdaterUiState::NoReleases.is_busy());
    assert!(
        !UpdaterUiState::Available {
            release: Box::new(release.clone()),
        }
        .is_busy()
    );
    assert!(
        !UpdaterUiState::Error {
            message: "network error".to_owned(),
            release: Some(Box::new(release)),
        }
        .is_busy()
    );
}

#[test]
fn cancel_download_cancels_token_and_reverts_to_available() {
    let Some(release) = sample_release("v0.3.0") else {
        unreachable!("固定测试版本号 v0.3.0 必须可解析");
    };

    let token = CancellationToken::new();
    let mut updater = make_updater_state(
        UpdaterUiState::Downloading {
            release: Box::new(release.clone()),
            downloaded: 1024,
            total: Some(4096),
        },
        Some(token.clone()),
    );

    assert!(!token.is_cancelled());
    assert!(cancel_download(&mut updater));
    assert!(token.is_cancelled());
    assert!(updater.cancel_token.is_none());
    assert!(matches!(
        &updater.state,
        UpdaterUiState::Available { release: reverted } if reverted.as_ref() == &release
    ));

    // 再次取消（当前已为 Available）应保持幂等且不破坏 ReleaseInfo
    assert!(!cancel_download(&mut updater));
    assert!(updater.cancel_token.is_none());
    assert!(matches!(
        &updater.state,
        UpdaterUiState::Available { release: kept } if kept.as_ref() == &release
    ));
}

#[test]
fn cancel_download_is_noop_for_non_downloading_states() {
    let Some(release) = sample_release("v0.3.0") else {
        unreachable!("固定测试版本号 v0.3.0 必须可解析");
    };

    // 非 Downloading 状态即使残留 cancel_token 也会取消并清空，但原状态不受破坏
    let stray_token = CancellationToken::new();
    let mut applying = make_updater_state(
        UpdaterUiState::Applying {
            release: Box::new(release.clone()),
        },
        Some(stray_token.clone()),
    );
    assert!(!cancel_download(&mut applying));
    assert!(stray_token.is_cancelled());
    assert!(applying.cancel_token.is_none());
    assert!(matches!(
        &applying.state,
        UpdaterUiState::Applying { release: kept } if kept.as_ref() == &release
    ));

    let mut up_to_date = make_updater_state(
        UpdaterUiState::UpToDate {
            latest_tag: "v0.3.0".to_owned(),
        },
        None,
    );
    assert!(!cancel_download(&mut up_to_date));
    assert!(matches!(
        &up_to_date.state,
        UpdaterUiState::UpToDate { latest_tag } if latest_tag == "v0.3.0"
    ));

    let mut idle = make_updater_state(UpdaterUiState::Idle, None);
    assert!(!cancel_download(&mut idle));
    assert!(matches!(idle.state, UpdaterUiState::Idle));
}

#[test]
fn transition_to_error_preserves_or_clears_release_by_phase() {
    let release_opt = sample_release("v0.4.0");
    assert!(release_opt.is_some());
    let Some(release) = release_opt else {
        return;
    };

    // 应保留 ReleaseInfo 的阶段：Available / Downloading / Applying / Error(Some)
    let retain_cases = [
        UpdaterUiState::Available {
            release: Box::new(release.clone()),
        },
        UpdaterUiState::Downloading {
            release: Box::new(release.clone()),
            downloaded: 256,
            total: Some(1024),
        },
        UpdaterUiState::Applying {
            release: Box::new(release.clone()),
        },
        UpdaterUiState::Error {
            message: "旧错误".to_owned(),
            release: Some(Box::new(release.clone())),
        },
    ];
    for mut state in retain_cases {
        state.transition_to_error("新错误详情".to_owned());
        match state {
            UpdaterUiState::Error {
                message,
                release: kept,
            } => {
                assert_eq!(message, "新错误详情");
                assert_eq!(kept.as_deref(), Some(&release));
            }
            other => assert!(
                matches!(other, UpdaterUiState::Error { .. }),
                "预期进入 Error 状态，实际为 {other:?}"
            ),
        }
    }

    // 应清空 ReleaseInfo 为 None 的阶段：Idle / Checking / UpToDate / NoReleases / Error(None)
    let clear_cases = [
        UpdaterUiState::Idle,
        UpdaterUiState::Checking,
        UpdaterUiState::UpToDate {
            latest_tag: "v0.4.0".to_owned(),
        },
        UpdaterUiState::NoReleases,
        UpdaterUiState::Error {
            message: "旧错误".to_owned(),
            release: None,
        },
    ];
    for mut state in clear_cases {
        state.transition_to_error("检查失败".to_owned());
        match state {
            UpdaterUiState::Error {
                message,
                release: kept,
            } => {
                assert_eq!(message, "检查失败");
                assert!(kept.is_none());
            }
            other => assert!(
                matches!(other, UpdaterUiState::Error { .. }),
                "预期进入 Error 状态，实际为 {other:?}"
            ),
        }
    }
}

#[gpui_kit::test]
fn check_update_without_tokio_runtime_transitions_to_error_without_panic(cx: &mut TestAppContext) {
    cx.update(init_test_app_state);

    let expected_msg = t!("settings.update_runtime_unavailable").to_string();
    assert!(!expected_msg.is_empty());

    let mut updater = make_updater_state(UpdaterUiState::Idle, None);
    let outcome = cx.read(|cx| begin_check_update(&mut updater, cx));
    assert!(matches!(outcome, CheckStartOutcome::RuntimeUnavailable));

    match updater.state {
        UpdaterUiState::Error { message, release } => {
            assert_eq!(message, expected_msg);
            assert!(release.is_none());
        }
        other => assert!(
            matches!(other, UpdaterUiState::Error { .. }),
            "无 TokioRuntime 时应优雅进入 Error 状态，实际为 {other:?}"
        ),
    }
}

#[test]
fn apply_check_outcome_maps_all_results_cleanly() {
    let release_opt = sample_release("v0.5.0");
    assert!(release_opt.is_some());
    let Some(release) = release_opt else {
        return;
    };

    let mut state = UpdaterUiState::Checking;
    apply_check_outcome(
        &mut state,
        Ok(Ok(UpdateCheckResult::UpdateAvailable(Box::new(
            release.clone(),
        )))),
    );
    match &state {
        UpdaterUiState::Available { release: found } => assert_eq!(found.as_ref(), &release),
        other => assert!(
            matches!(other, UpdaterUiState::Available { .. }),
            "预期进入 Available 状态，实际为 {other:?}"
        ),
    }

    apply_check_outcome(
        &mut state,
        Ok(Ok(UpdateCheckResult::UpToDate {
            latest_tag: "v0.5.0".to_owned(),
        })),
    );
    match &state {
        UpdaterUiState::UpToDate { latest_tag } => assert_eq!(latest_tag, "v0.5.0"),
        other => assert!(
            matches!(other, UpdaterUiState::UpToDate { .. }),
            "预期进入 UpToDate 状态，实际为 {other:?}"
        ),
    }

    apply_check_outcome(&mut state, Ok(Ok(UpdateCheckResult::NoReleases)));
    assert!(matches!(state, UpdaterUiState::NoReleases));

    apply_check_outcome(&mut state, Ok(Err(CoreError::Cancelled)));
    match state {
        UpdaterUiState::Error { message, release } => {
            assert!(!message.is_empty());
            assert!(release.is_none());
        }
        other => assert!(
            matches!(other, UpdaterUiState::Error { .. }),
            "预期进入 Error 状态，实际为 {other:?}"
        ),
    }
}

#[test]
fn format_bytes_covers_boundary_values() {
    assert_eq!(format_bytes(0), "0 B");
    assert_eq!(format_bytes(1), "1 B");
    assert_eq!(format_bytes(1023), "1023 B");
    assert_eq!(format_bytes(1024), "1.0 KB");
    assert_eq!(format_bytes(1536), "1.5 KB");
    assert_eq!(format_bytes(1024 * 1024 - 1), "1024.0 KB");
    assert_eq!(format_bytes(1024 * 1024), "1.0 MB");
    assert_eq!(format_bytes(5 * 1024 * 1024 + 512 * 1024), "5.5 MB");
    assert_eq!(format_bytes(1024 * 1024 * 1024), "1.00 GB");
    assert_eq!(
        format_bytes(2 * 1024 * 1024 * 1024 + 512 * 1024 * 1024),
        "2.50 GB"
    );
}
