//! Modrinth 资源安装目标构造与加载器标识转换辅助函数。

use gpui_kit::App;
use rust_i18n::t;
use silex_content::modrinth::{InstallTarget, ProjectType};
use silex_content::store::ResourceKind;
use silex_core::instance::LoaderKind;

use crate::app::{AppState, ToastKind};

/// 将实例 [`LoaderKind`] 转换为 Modrinth 标准加载器标识（原版与独立 OptiFine 返回 `None`）。
pub(crate) const fn instance_loader_slug(kind: LoaderKind) -> Option<&'static str> {
    match kind {
        LoaderKind::Fabric => Some("fabric"),
        LoaderKind::NeoForge => Some("neoforge"),
        LoaderKind::Forge => Some("forge"),
        LoaderKind::Vanilla | LoaderKind::OptiFine => None,
    }
}

/// 根据项目类型与选定实例/存档构造 [`InstallTarget`]。
pub fn build_install_target(
    project_type: ProjectType,
    instance_id: &str,
    world_folder: Option<&str>,
) -> Option<InstallTarget> {
    let inst = instance_id.trim();
    if inst.is_empty() {
        return None;
    }
    match project_type {
        ProjectType::Mod => Some(InstallTarget::InstanceDir {
            instance_id: inst.to_owned(),
            kind: ResourceKind::Mod,
        }),
        ProjectType::ResourcePack => Some(InstallTarget::InstanceDir {
            instance_id: inst.to_owned(),
            kind: ResourceKind::ResourcePack,
        }),
        ProjectType::Shader => Some(InstallTarget::InstanceDir {
            instance_id: inst.to_owned(),
            kind: ResourceKind::ShaderPack,
        }),
        ProjectType::DataPack => {
            let world = world_folder.map(str::trim).filter(|w| !w.is_empty())?;
            Some(InstallTarget::WorldDataPack {
                instance_id: inst.to_owned(),
                world_folder: world.to_owned(),
            })
        }
        ProjectType::Modpack | ProjectType::Unknown => None,
    }
}

/// 从当前全局状态解析并校验 Modrinth 资源安装目标，缺失实例或存档时弹出提示。
pub(crate) fn resolve_install_target(
    project_type: ProjectType,
    cx: &mut App,
) -> Option<InstallTarget> {
    let (has_instance, target) = {
        let mr = crate::features::community::CommunityStoreGlobal::entity(cx).read(cx);
        let ver = crate::features::instances::InstanceStoreGlobal::entity(cx).read(cx);
        let inst_id = mr
            .install
            .target_instance_id
            .as_deref()
            .or_else(|| ver.active_instance().map(|i| i.manifest.id.as_str()));
        match inst_id {
            Some(id) => (
                true,
                build_install_target(project_type, id, mr.install.target_world_folder.as_deref()),
            ),
            None => (false, None),
        }
    };
    if !has_instance {
        AppState::push_toast(
            cx,
            ToastKind::Warning,
            t!("downloads.target_select_instance_first").to_string(),
        );
        return None;
    }
    if target.is_none() && project_type == ProjectType::DataPack {
        AppState::push_toast(
            cx,
            ToastKind::Warning,
            t!("downloads.target_select_world_first").to_string(),
        );
    }
    target
}
