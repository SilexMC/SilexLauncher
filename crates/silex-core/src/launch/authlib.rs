//! `authlib-injector` 外置登录 JVM 参数构造。

use std::path::PathBuf;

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
