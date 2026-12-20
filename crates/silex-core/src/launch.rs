//! 版本隔离路径解析、`authlib-injector` JVM 参数构造与启动契约。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::IsolationPolicy;

/// 单个版本/实例对全局版本隔离策略的覆写选项。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstanceIsolationOverride {
    /// 继承全局设置。
    #[default]
    Inherit,
    /// 强制隔离到该版本独立目录。
    ForceIsolated,
    /// 强制共享 `.minecraft` 根目录。
    ForceShared,
}

/// 按全局策略与单版本覆写解析最终传递给 `--gameDir` 的工作目录。
///
/// 公共大体积资产（`assets/`、`libraries/`）始终位于 `mc_root` 下全局共享，不受隔离影响。
pub fn resolve_game_dir(
    mc_root: &Path,
    version_id: &str,
    global_policy: IsolationPolicy,
    override_policy: InstanceIsolationOverride,
) -> PathBuf {
    let isolated = match override_policy {
        InstanceIsolationOverride::Inherit => matches!(global_policy, IsolationPolicy::Isolated),
        InstanceIsolationOverride::ForceIsolated => true,
        InstanceIsolationOverride::ForceShared => false,
    };

    if isolated {
        mc_root.join("versions").join(version_id)
    } else {
        mc_root.to_path_buf()
    }
}

/// `authlib-injector` 启动注入配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthlibInjectorSpec {
    /// 本地已校验的 `authlib-injector.jar` 路径。
    pub jar_path: PathBuf,
    /// 经 ALI 探测规范化后的 Yggdrasil API 根地址。
    pub api_root: String,
    /// `mc-authkit` 生成的原始元数据 Base64 字符串（用于跳过游戏启动期联网探测）。
    pub prefetched_base64: Option<String>,
}

impl AuthlibInjectorSpec {
    /// 生成需前置拼接到 JVM 参数列表中的注入参数。
    pub fn to_jvm_args(&self) -> Vec<String> {
        let mut args = vec![format!(
            "-javaagent:{}={}",
            self.jar_path.display(),
            self.api_root
        )];
        if let Some(prefetched) = &self.prefetched_base64
            && !prefetched.is_empty()
        {
            args.push(format!(
                "-Dauthlibinjector.yggdrasil.prefetched={prefetched}"
            ));
        }
        args
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_game_dir_with_global_and_override_policies() {
        let root = Path::new("mc_root");

        assert_eq!(
            resolve_game_dir(
                root,
                "1.21.4",
                IsolationPolicy::Isolated,
                InstanceIsolationOverride::Inherit
            ),
            PathBuf::from("mc_root").join("versions").join("1.21.4")
        );

        assert_eq!(
            resolve_game_dir(
                root,
                "1.21.4",
                IsolationPolicy::Isolated,
                InstanceIsolationOverride::ForceShared
            ),
            PathBuf::from("mc_root")
        );

        assert_eq!(
            resolve_game_dir(
                root,
                "1.21.4",
                IsolationPolicy::Shared,
                InstanceIsolationOverride::ForceIsolated
            ),
            PathBuf::from("mc_root").join("versions").join("1.21.4")
        );
    }

    #[test]
    fn builds_authlib_injector_jvm_args() {
        let spec = AuthlibInjectorSpec {
            jar_path: PathBuf::from("tools/authlib-injector.jar"),
            api_root: "https://littleskin.cn/api/yggdrasil/".to_owned(),
            prefetched_base64: Some("eyJtZXRhIjp7fX0=".to_owned()),
        };

        let args = spec.to_jvm_args();
        assert_eq!(args.len(), 2);
        assert!(args[0].starts_with("-javaagent:"));
        assert!(args[0].ends_with("=https://littleskin.cn/api/yggdrasil/"));
        assert_eq!(
            args[1],
            "-Dauthlibinjector.yggdrasil.prefetched=eyJtZXRhIjp7fX0="
        );
    }
}
